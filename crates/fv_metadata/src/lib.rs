pub mod iptc;

use flate2::read::ZlibDecoder;
use fv_core::{Error, Result};
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub fields: Vec<Field>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub group: String,
    pub name: String,
    pub value: String,
}

pub fn read(path: &Path) -> Result<Metadata> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let mut metadata = Metadata::default();
    if bytes.starts_with(&[0xff, 0xd8])
        || bytes.starts_with(b"II*\0")
        || bytes.starts_with(b"MM\0*")
    {
        match exif::Reader::new().read_from_container(&mut Cursor::new(&bytes)) {
            Ok(exif) => {
                for field in exif.fields() {
                    metadata.fields.push(Field {
                        group: format!("EXIF {}", field.ifd_num),
                        name: field.tag.to_string(),
                        value: field.display_value().with_unit(&exif).to_string(),
                    });
                }
            }
            Err(exif::Error::NotFound(_)) => {}
            Err(error) => metadata.warnings.push(format!("EXIF: {error}")),
        }
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        read_jpeg_comments(&bytes, &mut metadata);
        read_iptc_fields(path, &mut metadata);
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        read_png_text(&bytes, &mut metadata);
    }
    Ok(metadata)
}

fn read_iptc_fields(path: &Path, metadata: &mut Metadata) {
    match iptc::read(path) {
        Ok(iptc) => {
            for (name, value) in [
                ("Caption", iptc.caption),
                ("Author", iptc.author),
                ("Copyright", iptc.copyright),
            ] {
                if !value.is_empty() {
                    metadata.fields.push(Field {
                        group: "IPTC".into(),
                        name: name.into(),
                        value,
                    });
                }
            }
            for keyword in iptc.keywords {
                metadata.fields.push(Field {
                    group: "IPTC".into(),
                    name: "Keyword".into(),
                    value: keyword,
                });
            }
        }
        Err(error) => metadata.warnings.push(format!("IPTC: {error}")),
    }
}

fn read_jpeg_comments(bytes: &[u8], metadata: &mut Metadata) {
    let mut offset = 2_usize;
    while offset + 4 <= bytes.len() {
        if bytes[offset] != 0xff {
            metadata
                .warnings
                .push("JPEG: invalid marker boundary".into());
            return;
        }
        let marker = bytes[offset + 1];
        if marker == 0xda || marker == 0xd9 {
            return;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            offset += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
        if length < 2 || offset + 2 + length > bytes.len() {
            metadata.warnings.push("JPEG: truncated marker".into());
            return;
        }
        if marker == 0xfe {
            metadata.fields.push(Field {
                group: "Comment".into(),
                name: "JPEG COM".into(),
                value: String::from_utf8_lossy(&bytes[offset + 4..offset + 2 + length])
                    .into_owned(),
            });
        }
        offset += 2 + length;
    }
}

fn read_png_text(bytes: &[u8], metadata: &mut Metadata) {
    let mut offset = 8_usize;
    while offset + 12 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[offset..offset + 4].try_into().expect("chunk length"))
            as usize;
        let Some(end) = offset
            .checked_add(12)
            .and_then(|value| value.checked_add(length))
        else {
            metadata.warnings.push("PNG: chunk size overflow".into());
            return;
        };
        if end > bytes.len() {
            metadata.warnings.push("PNG: truncated chunk".into());
            return;
        }
        let kind = &bytes[offset + 4..offset + 8];
        let data = &bytes[offset + 8..offset + 8 + length];
        match kind {
            b"tEXt" => {
                if let Some((keyword, value)) = split_nul(data) {
                    metadata.fields.push(Field {
                        group: "PNG tEXt".into(),
                        name: text(keyword),
                        value: text(value),
                    });
                } else {
                    metadata.warnings.push("PNG tEXt: missing separator".into());
                }
            }
            b"zTXt" => {
                if let Some((keyword, remainder)) = split_nul(data) {
                    if remainder.first() == Some(&0) {
                        match inflate(&remainder[1..]) {
                            Ok(value) => metadata.fields.push(Field {
                                group: "PNG zTXt".into(),
                                name: text(keyword),
                                value: text(&value),
                            }),
                            Err(error) => metadata.warnings.push(format!("PNG zTXt: {error}")),
                        }
                    } else {
                        metadata
                            .warnings
                            .push("PNG zTXt: unsupported compression".into());
                    }
                } else {
                    metadata.warnings.push("PNG zTXt: missing separator".into());
                }
            }
            b"iTXt" => {
                if let Some((keyword, remainder)) = split_nul(data) {
                    if remainder.len() >= 2 {
                        let compressed = remainder[0] == 1;
                        let after_flags = &remainder[2..];
                        if let Some(after_language) = skip_nul(after_flags).and_then(skip_nul) {
                            let value = if compressed {
                                inflate(after_language)
                            } else {
                                Ok(after_language.to_vec())
                            };
                            match value {
                                Ok(value) => metadata.fields.push(Field {
                                    group: "PNG iTXt".into(),
                                    name: text(keyword),
                                    value: String::from_utf8_lossy(&value).into_owned(),
                                }),
                                Err(error) => metadata.warnings.push(format!("PNG iTXt: {error}")),
                            }
                        } else {
                            metadata
                                .warnings
                                .push("PNG iTXt: missing language fields".into());
                        }
                    } else {
                        metadata.warnings.push("PNG iTXt: truncated flags".into());
                    }
                } else {
                    metadata.warnings.push("PNG iTXt: missing separator".into());
                }
            }
            b"IEND" => return,
            _ => {}
        }
        offset = end;
    }
}

fn split_nul(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let index = data.iter().position(|byte| *byte == 0)?;
    Some((&data[..index], &data[index + 1..]))
}

fn skip_nul(data: &[u8]) -> Option<&[u8]> {
    split_nul(data).map(|(_, remainder)| remainder)
}

fn inflate(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::new();
    ZlibDecoder::new(data).read_to_end(&mut output)?;
    Ok(output)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(extension: &str, bytes: &[u8]) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "iv-metadata-{}-{nonce}.{extension}",
            std::process::id()
        ));
        fs::write(&path, bytes).unwrap();
        path
    }

    fn png_chunk(kind: &[u8; 4], data: &[u8], output: &mut Vec<u8>) {
        output.extend_from_slice(&(data.len() as u32).to_be_bytes());
        output.extend_from_slice(kind);
        output.extend_from_slice(data);
        output.extend_from_slice(&[0, 0, 0, 0]);
    }

    #[test]
    fn jpeg_comment_is_recovered() {
        let path = temp_file(
            "jpg",
            &[
                0xff, 0xd8, 0xff, 0xfe, 0, 6, b't', b'e', b's', b't', 0xff, 0xd9,
            ],
        );
        let metadata = read(&path).unwrap();
        assert_eq!(metadata.fields[0].value, "test");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn png_plain_compressed_and_international_text_are_recovered() {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        png_chunk(b"tEXt", b"Title\0Example", &mut bytes);
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut encoder, b"compressed").unwrap();
        let compressed = encoder.finish().unwrap();
        let mut ztxt = b"Description\0\0".to_vec();
        ztxt.extend_from_slice(&compressed);
        png_chunk(b"zTXt", &ztxt, &mut bytes);
        png_chunk(b"iTXt", b"Comment\0\0\0en\0English\0utf8 text", &mut bytes);
        png_chunk(b"IEND", &[], &mut bytes);
        let path = temp_file("png", &bytes);
        let metadata = read(&path).unwrap();
        let values: Vec<_> = metadata
            .fields
            .iter()
            .map(|field| field.value.as_str())
            .collect();
        assert_eq!(values, ["Example", "compressed", "utf8 text"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn truncated_metadata_warns_without_panicking() {
        let path = temp_file("jpg", &[0xff, 0xd8, 0xff, 0xfe, 0, 20, b'x']);
        let metadata = read(&path).unwrap();
        assert!(!metadata.warnings.is_empty());
        fs::remove_file(path).unwrap();
    }
}

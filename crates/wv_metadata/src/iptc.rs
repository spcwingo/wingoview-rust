use encoding_rs::WINDOWS_1252;
use wv_core::{Error, Result};
use std::fs;
use std::path::Path;

const PHOTOSHOP_HEADER: &[u8] = b"Photoshop 3.0\0";
const IPTC_RESOURCE: u16 = 0x0404;
const CAPTION: (u8, u8) = (2, 120);
const BYLINE: (u8, u8) = (2, 80);
const COPYRIGHT: (u8, u8) = (2, 116);
const KEYWORDS: (u8, u8) = (2, 25);
const CODED_CHARACTER_SET: (u8, u8) = (1, 90);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IptcMetadata {
    pub caption: String,
    pub author: String,
    pub copyright: String,
    pub keywords: Vec<String>,
}

#[derive(Debug, Clone)]
struct Dataset {
    record: u8,
    dataset: u8,
    value: Vec<u8>,
}

#[derive(Debug, Clone)]
struct Irb {
    id: u16,
    name: Vec<u8>,
    data: Vec<u8>,
}

pub fn read(path: &Path) -> Result<IptcMetadata> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let Some(app13) = find_app13(&bytes)? else {
        return Ok(IptcMetadata::default());
    };
    let irbs = parse_irbs(app13)?;
    let utf8 = irbs.iter().any(|irb| {
        irb.id == IPTC_RESOURCE
            && parse_datasets(&irb.data).is_ok_and(|datasets| {
                datasets.iter().any(|dataset| {
                    (dataset.record, dataset.dataset) == CODED_CHARACTER_SET
                        && dataset.value == [0x1b, 0x25, 0x47]
                })
            })
    });
    let mut output = IptcMetadata::default();
    for irb in irbs.iter().filter(|irb| irb.id == IPTC_RESOURCE) {
        for dataset in parse_datasets(&irb.data)? {
            let value = decode_text(&dataset.value, utf8);
            match (dataset.record, dataset.dataset) {
                CAPTION => output.caption = value,
                BYLINE => output.author = value,
                COPYRIGHT => output.copyright = value,
                KEYWORDS => output.keywords.push(value),
                _ => {}
            }
        }
    }
    Ok(output)
}

pub fn write(path: &Path, metadata: &IptcMetadata) -> Result<()> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return Err(Error::Unsupported(
            "IPTC editing requires a JPEG file".into(),
        ));
    }
    validate_metadata(metadata)?;
    let updated = update_jpeg(&bytes, metadata)?;
    atomic_write(path, &updated)
}

fn validate_metadata(metadata: &IptcMetadata) -> Result<()> {
    for value in [&metadata.caption, &metadata.author, &metadata.copyright]
        .into_iter()
        .chain(metadata.keywords.iter())
    {
        if value.len() > u16::MAX as usize {
            return Err(Error::Invalid("IPTC value exceeds 65,535 bytes".into()));
        }
    }
    Ok(())
}

fn update_jpeg(bytes: &[u8], metadata: &IptcMetadata) -> Result<Vec<u8>> {
    let app13 = find_app13(bytes)?;
    let mut irbs = match app13 {
        Some(data) => parse_irbs(data)?,
        None => Vec::new(),
    };
    let mut retained = Vec::new();
    let mut metadata_written = false;
    for irb in &irbs {
        if irb.id == IPTC_RESOURCE {
            let mut datasets = parse_datasets(&irb.data)?
                .into_iter()
                .filter(|dataset| {
                    let id = (dataset.record, dataset.dataset);
                    id != CAPTION && id != BYLINE && id != COPYRIGHT && id != KEYWORDS
                })
                .collect::<Vec<_>>();
            if !metadata_written {
                append_metadata(&mut datasets, metadata);
                metadata_written = true;
            }
            retained.push(Irb {
                id: irb.id,
                name: irb.name.clone(),
                data: encode_datasets(&datasets),
            });
        } else {
            retained.push(irb.clone());
        }
    }
    if !irbs.iter().any(|irb| irb.id == IPTC_RESOURCE) {
        let mut datasets = Vec::new();
        append_metadata(&mut datasets, metadata);
        if !datasets.is_empty() {
            retained.push(Irb {
                id: IPTC_RESOURCE,
                name: vec![0, 0],
                data: encode_datasets(&datasets),
            });
        }
    }
    irbs = retained;
    irbs.retain(|irb| irb.id != IPTC_RESOURCE || !irb.data.is_empty());
    let data = encode_irbs(&irbs);
    if data.is_empty() && app13.is_none() {
        return Ok(bytes.to_vec());
    }
    replace_app13(bytes, &data)
}

fn append_metadata(datasets: &mut Vec<Dataset>, metadata: &IptcMetadata) {
    let has_values = !metadata.caption.is_empty()
        || !metadata.author.is_empty()
        || !metadata.copyright.is_empty()
        || metadata.keywords.iter().any(|keyword| !keyword.is_empty());
    if has_values
        && !datasets
            .iter()
            .any(|dataset| (dataset.record, dataset.dataset) == CODED_CHARACTER_SET)
    {
        datasets.insert(
            0,
            Dataset {
                record: CODED_CHARACTER_SET.0,
                dataset: CODED_CHARACTER_SET.1,
                value: vec![0x1b, 0x25, 0x47],
            },
        );
    }
    for (id, value) in [
        (CAPTION, &metadata.caption),
        (BYLINE, &metadata.author),
        (COPYRIGHT, &metadata.copyright),
    ] {
        if !value.is_empty() {
            datasets.push(Dataset {
                record: id.0,
                dataset: id.1,
                value: value.as_bytes().to_vec(),
            });
        }
    }
    for keyword in metadata
        .keywords
        .iter()
        .filter(|keyword| !keyword.is_empty())
    {
        datasets.push(Dataset {
            record: KEYWORDS.0,
            dataset: KEYWORDS.1,
            value: keyword.as_bytes().to_vec(),
        });
    }
}

fn find_app13(bytes: &[u8]) -> Result<Option<&[u8]>> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return Err(Error::Decode("IPTC input is not a JPEG file".into()));
    }
    let mut offset = 2_usize;
    while offset + 4 <= bytes.len() {
        if bytes[offset] != 0xff {
            return Err(Error::Decode("invalid JPEG marker boundary".into()));
        }
        let marker = bytes[offset + 1];
        if marker == 0xda || marker == 0xd9 {
            return Ok(None);
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            offset += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
        if length < 2 || offset + 2 + length > bytes.len() {
            return Err(Error::Decode("truncated JPEG marker".into()));
        }
        if marker == 0xed {
            let data = &bytes[offset + 4..offset + 2 + length];
            if data.starts_with(PHOTOSHOP_HEADER) {
                return Ok(Some(&data[PHOTOSHOP_HEADER.len()..]));
            }
        }
        offset += 2 + length;
    }
    Ok(None)
}

fn replace_app13(bytes: &[u8], irb_data: &[u8]) -> Result<Vec<u8>> {
    let payload_length = PHOTOSHOP_HEADER.len() + irb_data.len();
    if payload_length + 2 > u16::MAX as usize {
        return Err(Error::Invalid(
            "IPTC APP13 segment exceeds JPEG size limit".into(),
        ));
    }
    let mut segment = Vec::with_capacity(payload_length + 4);
    segment.extend_from_slice(&[0xff, 0xed]);
    segment.extend_from_slice(&((payload_length + 2) as u16).to_be_bytes());
    segment.extend_from_slice(PHOTOSHOP_HEADER);
    segment.extend_from_slice(irb_data);

    if irb_data.is_empty() {
        let mut output = Vec::with_capacity(bytes.len());
        output.extend_from_slice(&bytes[..2]);
        let mut offset = 2_usize;
        while offset + 4 <= bytes.len() {
            let marker = bytes[offset + 1];
            if marker == 0xda || marker == 0xd9 {
                output.extend_from_slice(&bytes[offset..]);
                return Ok(output);
            }
            if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
                output.extend_from_slice(&bytes[offset..offset + 2]);
                offset += 2;
                continue;
            }
            let length = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
            let data = &bytes[offset + 4..offset + 2 + length];
            let is_iptc = marker == 0xed && data.starts_with(PHOTOSHOP_HEADER);
            if !is_iptc {
                output.extend_from_slice(&bytes[offset..offset + 2 + length]);
            }
            offset += 2 + length;
        }
        return Ok(output);
    }

    let mut output = Vec::with_capacity(bytes.len() + segment.len());
    output.extend_from_slice(&bytes[..2]);
    let mut offset = 2_usize;
    let mut inserted = false;
    while offset + 4 <= bytes.len() {
        let marker = bytes[offset + 1];
        if marker == 0xda || marker == 0xd9 {
            if !inserted {
                output.extend_from_slice(&segment);
            }
            output.extend_from_slice(&bytes[offset..]);
            return Ok(output);
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            output.extend_from_slice(&bytes[offset..offset + 2]);
            offset += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
        let data = &bytes[offset + 4..offset + 2 + length];
        let is_iptc = marker == 0xed && data.starts_with(PHOTOSHOP_HEADER);
        if is_iptc {
            if !inserted {
                output.extend_from_slice(&segment);
                inserted = true;
            }
        } else {
            output.extend_from_slice(&bytes[offset..offset + 2 + length]);
        }
        offset += 2 + length;
    }
    if !inserted {
        output.extend_from_slice(&segment);
    }
    if offset < bytes.len() {
        output.extend_from_slice(&bytes[offset..]);
    }
    Ok(output)
}

fn parse_irbs(bytes: &[u8]) -> Result<Vec<Irb>> {
    let mut irbs = Vec::new();
    let mut offset = 0_usize;
    while offset < bytes.len() {
        if offset + 12 > bytes.len() || &bytes[offset..offset + 4] != b"8BIM" {
            return Err(Error::Decode("invalid Photoshop IRB header".into()));
        }
        let id = u16::from_be_bytes([bytes[offset + 4], bytes[offset + 5]]);
        let name_length = bytes[offset + 6] as usize;
        let name_total = 1 + name_length + name_length.is_multiple_of(2) as usize;
        let name_start = offset + 6;
        let name_end = name_start + name_total;
        if name_end + 4 > bytes.len() {
            return Err(Error::Decode("truncated Photoshop IRB name".into()));
        }
        let name = bytes[name_start..name_end].to_vec();
        let size = u32::from_be_bytes(bytes[name_end..name_end + 4].try_into().expect("IRB size"))
            as usize;
        let data_start = name_end + 4;
        let data_end = data_start
            .checked_add(size)
            .ok_or_else(|| Error::Decode("Photoshop IRB size overflow".into()))?;
        if data_end > bytes.len() {
            return Err(Error::Decode("truncated Photoshop IRB data".into()));
        }
        irbs.push(Irb {
            id,
            name,
            data: bytes[data_start..data_end].to_vec(),
        });
        offset = data_end + (size % 2);
    }
    Ok(irbs)
}

fn encode_irbs(irbs: &[Irb]) -> Vec<u8> {
    let mut output = Vec::new();
    for irb in irbs {
        output.extend_from_slice(b"8BIM");
        output.extend_from_slice(&irb.id.to_be_bytes());
        output.extend_from_slice(&irb.name);
        output.extend_from_slice(&(irb.data.len() as u32).to_be_bytes());
        output.extend_from_slice(&irb.data);
        if !irb.data.len().is_multiple_of(2) {
            output.push(0);
        }
    }
    output
}

fn parse_datasets(bytes: &[u8]) -> Result<Vec<Dataset>> {
    let mut datasets = Vec::new();
    let mut offset = 0_usize;
    while offset < bytes.len() {
        if offset + 5 > bytes.len() || bytes[offset] != 0x1c {
            return Err(Error::Decode("invalid IPTC dataset header".into()));
        }
        let record = bytes[offset + 1];
        let dataset = bytes[offset + 2];
        let length = u16::from_be_bytes([bytes[offset + 3], bytes[offset + 4]]) as usize;
        let end = offset + 5 + length;
        if end > bytes.len() {
            return Err(Error::Decode("truncated IPTC dataset".into()));
        }
        datasets.push(Dataset {
            record,
            dataset,
            value: bytes[offset + 5..end].to_vec(),
        });
        offset = end;
    }
    Ok(datasets)
}

fn encode_datasets(datasets: &[Dataset]) -> Vec<u8> {
    let mut output = Vec::new();
    for dataset in datasets {
        output.push(0x1c);
        output.push(dataset.record);
        output.push(dataset.dataset);
        output.extend_from_slice(&(dataset.value.len() as u16).to_be_bytes());
        output.extend_from_slice(&dataset.value);
    }
    output
}

fn decode_text(bytes: &[u8], utf8: bool) -> String {
    if utf8 {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        WINDOWS_1252.decode(bytes).0.into_owned()
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    let temporary = path.with_extension(format!("iptc-{}-{nonce}.tmp", std::process::id()));
    let backup = path.with_extension(format!("iptc-backup-{}-{nonce}.tmp", std::process::id()));
    fs::write(&temporary, bytes).map_err(|source| Error::Io {
        path: temporary.clone(),
        source,
    })?;
    let permissions = fs::metadata(path)
        .map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?
        .permissions();
    fs::set_permissions(&temporary, permissions).map_err(|source| Error::Io {
        path: temporary.clone(),
        source,
    })?;
    fs::rename(path, &backup).map_err(|source| Error::Io {
        path: backup.clone(),
        source,
    })?;
    match fs::rename(&temporary, path) {
        Ok(()) => fs::remove_file(backup).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        }),
        Err(error) => {
            let _ = fs::rename(&backup, path);
            let _ = fs::remove_file(&temporary);
            Err(Error::Io {
                path: path.to_owned(),
                source: error,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir() -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-iptc-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn metadata_round_trip_preserves_unknown_datasets_and_replaces_keywords() {
        let directory = temp_dir();
        let path = directory.join("image.jpg");
        wv_core::save(
            &path,
            &wv_core::Image::solid(1, 1, [10, 20, 30, 255]).unwrap(),
        )
        .unwrap();
        let source = fs::read(&path).unwrap();
        let original = vec![
            Dataset {
                record: 2,
                dataset: 50,
                value: b"preserve me".to_vec(),
            },
            Dataset {
                record: 2,
                dataset: 120,
                value: b"old caption".to_vec(),
            },
            Dataset {
                record: 2,
                dataset: 25,
                value: b"old keyword".to_vec(),
            },
        ];
        let irb = Irb {
            id: IPTC_RESOURCE,
            name: vec![0, 0],
            data: encode_datasets(&original),
        };
        let source = replace_app13(&source, &encode_irbs(&[irb])).unwrap();
        fs::write(&path, source).unwrap();
        let metadata = IptcMetadata {
            caption: "Caption ✓".into(),
            author: "Author".into(),
            copyright: "Copyright".into(),
            keywords: vec!["first".into(), "second".into()],
        };
        write(&path, &metadata).unwrap();
        assert_eq!(read(&path).unwrap(), metadata);
        let bytes = fs::read(&path).unwrap();
        let datasets =
            parse_datasets(&parse_irbs(find_app13(&bytes).unwrap().unwrap()).unwrap()[0].data)
                .unwrap();
        assert!(datasets.iter().any(|dataset| dataset.record == 2
            && dataset.dataset == 50
            && dataset.value == b"preserve me"));
        let second = IptcMetadata {
            keywords: vec!["replacement".into()],
            ..metadata.clone()
        };
        write(&path, &second).unwrap();
        assert_eq!(read(&path).unwrap(), second);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            find_app13(&bytes)
                .unwrap()
                .unwrap()
                .windows(4)
                .filter(|window| *window == b"8BIM")
                .count(),
            1
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn malformed_dataset_is_rejected() {
        assert!(parse_datasets(&[0x1c, 2, 120, 0, 10, 1]).is_err());
    }
}

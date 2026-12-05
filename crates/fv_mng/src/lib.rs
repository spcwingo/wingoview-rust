use crc32fast::Hasher;
use fv_core::{Error, Image, LoadOptions, Result};
use fv_plugin_api::{Codec, DecodeOptions, EncodeOptions};
use std::io::Cursor;
use std::time::Duration;

const MNG_SIGNATURE: &[u8; 8] = b"\x8aMNG\r\n\x1a\n";
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

pub struct MngCodec;

// MNG-LC 1.0 §4.3.2: https://libpng.org/pub/mng/spec/mng-lc.html#mng-FRAM
#[derive(Clone, Copy, Default)]
struct FramState {
    delay: u32,
    default_delay: u32,
}

impl FramState {
    fn apply(&mut self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let mode = data[0];
        if mode != 0 && mode != 1 {
            return Err(Error::Unsupported(format!(
                "MNG FRAM mode {mode} requires unsupported composition"
            )));
        }
        let Some(separator) = data[1..]
            .iter()
            .position(|byte| *byte == 0)
            .map(|position| position + 1)
        else {
            return Ok(());
        };
        let flags_start = separator + 1;
        let flags_end = flags_start + 4;
        if data.len() == flags_start {
            return Ok(());
        }
        let flags = data
            .get(flags_start..flags_end)
            .ok_or_else(|| Error::Decode("truncated MNG FRAM change flags".into()))?;
        if flags[1..].iter().any(|flag| *flag != 0) {
            return Err(Error::Unsupported(
                "MNG FRAM timeout, clipping, and sync changes are not supported".into(),
            ));
        }
        match flags[0] {
            0 => {
                if data.len() != flags_end {
                    return Err(Error::Decode("unexpected MNG FRAM fields".into()));
                }
            }
            change @ (1 | 2) => {
                let delay_end = flags_end + 4;
                let delay = data
                    .get(flags_end..delay_end)
                    .ok_or_else(|| Error::Decode("truncated MNG FRAM delay".into()))?;
                if data.len() != delay_end {
                    return Err(Error::Decode("unexpected MNG FRAM fields".into()));
                }
                self.delay = u32::from_be_bytes(delay.try_into().expect("checked FRAM delay"));
                if self.delay > 0x7fff_ffff {
                    return Err(Error::Decode(
                        "MNG FRAM delay exceeds the format limit".into(),
                    ));
                }
                if change == 2 {
                    self.default_delay = self.delay;
                }
            }
            change => {
                return Err(Error::Decode(format!(
                    "invalid MNG FRAM delay change flag {change}"
                )));
            }
        }
        Ok(())
    }

    fn finish_layer(&mut self) {
        self.delay = self.default_delay;
    }
}

fn mhdr_ticks(data: &[u8]) -> Result<u32> {
    if data.len() != 28 {
        return Err(Error::Decode("invalid MNG MHDR chunk".into()));
    }
    Ok(u32::from_be_bytes(
        data[8..12].try_into().expect("checked MHDR ticks"),
    ))
}

impl Codec for MngCodec {
    fn name(&self) -> &'static str {
        "MNG"
    }

    fn formats(&self) -> &'static str {
        "MNG"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if !input.starts_with(MNG_SIGNATURE) {
            return Err(Error::Decode("invalid MNG signature".into()));
        }
        let mut position = 8;
        let mut globals: Vec<Vec<u8>> = Vec::new();
        let mut png: Option<Vec<u8>> = None;
        let mut fram = FramState::default();
        let mut frame = 0_u32;
        while position < input.len() {
            let chunk = read_chunk(input, &mut position)?;
            match &chunk.kind {
                b"MHDR" => {
                    if png.is_some() {
                        return Err(Error::Decode("invalid MNG MHDR chunk".into()));
                    }
                    mhdr_ticks(chunk.data)?;
                }
                b"IHDR" => {
                    if png.is_some() {
                        return Err(Error::Decode("nested PNG stream in MNG".into()));
                    }
                    let mut stream = Vec::with_capacity(chunk.raw.len() + 8);
                    stream.extend_from_slice(PNG_SIGNATURE);
                    stream.extend_from_slice(chunk.raw);
                    for global in &globals {
                        stream.extend_from_slice(global);
                    }
                    png = Some(stream);
                }
                b"IEND" => {
                    let stream = png
                        .as_mut()
                        .ok_or_else(|| Error::Decode("MNG IEND outside a PNG stream".into()))?;
                    stream.extend_from_slice(chunk.raw);
                    if frame == options.page {
                        return fv_core::decode_with_options(
                            stream,
                            &LoadOptions {
                                page: 0,
                                allow_alpha: options.allow_alpha,
                                background: options.background,
                            },
                        );
                    }
                    frame += 1;
                    fram.finish_layer();
                    png = None;
                }
                b"MEND" => break,
                b"FRAM" => {
                    if png.is_some() {
                        return Err(Error::Decode("MNG FRAM inside a PNG stream".into()));
                    }
                    fram.apply(chunk.data)?;
                }
                b"DEFI" | b"MOVE" | b"CLIP" | b"SHOW" | b"SAVE" | b"SEEK" | b"DHDR" | b"DRAG"
                | b"DROP" | b"DBYK" | b"ORDR" | b"MAGN" | b"PAST" | b"DISC" | b"PROM" | b"BASI"
                | b"BASN" | b"JHDR" | b"JDAT" | b"JSEP" | b"IJNG" => {
                    return Err(Error::Unsupported(format!(
                        "MNG composition chunk {}",
                        String::from_utf8_lossy(&chunk.kind)
                    )));
                }
                b"TERM" | b"LOOP" | b"ENDL" | b"nEED" => {}
                _ if png.is_some() => {
                    png.as_mut()
                        .expect("checked PNG state")
                        .extend_from_slice(chunk.raw);
                }
                _ if is_global_png_ancillary(&chunk.kind) => {
                    globals.push(chunk.raw.to_vec());
                }
                _ => {}
            }
        }
        Err(Error::Invalid(format!(
            "MNG frame {} is unavailable",
            options.page
        )))
    }

    fn encode(&self, image: &Image, _options: &EncodeOptions) -> Result<Vec<u8>> {
        let buffer =
            image::RgbaImage::from_raw(image.width(), image.height(), image.as_rgba().to_vec())
                .ok_or_else(|| Error::Invalid("RGBA storage length mismatch".into()))?;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(buffer)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|error| Error::Encode(error.to_string()))?;
        let mut output = Vec::with_capacity(png.len() + 88);
        output.extend_from_slice(MNG_SIGNATURE);
        let mut header = Vec::with_capacity(28);
        for value in [image.width(), image.height(), 1000, 0, 0, 0, 1] {
            header.extend_from_slice(&value.to_be_bytes());
        }
        write_chunk(&mut output, *b"MHDR", &header);
        let mut position = 8;
        while position < png.len() {
            let chunk = read_chunk(&png, &mut position)?;
            output.extend_from_slice(chunk.raw);
        }
        write_chunk(&mut output, *b"MEND", &[]);
        Ok(output)
    }
}

pub fn frame_count(input: &[u8]) -> Result<usize> {
    if !input.starts_with(MNG_SIGNATURE) {
        return Err(Error::Decode("invalid MNG signature".into()));
    }
    let mut position = 8;
    let mut count = 0_usize;
    let mut in_png = false;
    while position < input.len() {
        let chunk = read_chunk(input, &mut position)?;
        match &chunk.kind {
            b"IHDR" => {
                if in_png {
                    return Err(Error::Decode("nested PNG stream in MNG".into()));
                }
                in_png = true;
            }
            b"IEND" => {
                if !in_png {
                    return Err(Error::Decode("MNG IEND outside a PNG stream".into()));
                }
                count = count
                    .checked_add(1)
                    .ok_or_else(|| Error::Invalid("MNG frame count overflow".into()))?;
                in_png = false;
            }
            b"MEND" => break,
            _ => {}
        }
    }
    if count == 0 {
        return Err(Error::Decode("MNG contains no embedded PNG frames".into()));
    }
    Ok(count)
}

pub fn frame_delay(input: &[u8], page: u32) -> Result<Option<Duration>> {
    if !input.starts_with(MNG_SIGNATURE) {
        return Err(Error::Decode("invalid MNG signature".into()));
    }
    let mut position = 8;
    let mut ticks_per_second = 0_u32;
    let mut fram = FramState::default();
    let mut frame = 0_u32;
    let mut in_png = false;
    while position < input.len() {
        let chunk = read_chunk(input, &mut position)?;
        match &chunk.kind {
            b"MHDR" => ticks_per_second = mhdr_ticks(chunk.data)?,
            b"IHDR" => {
                if in_png {
                    return Err(Error::Decode("nested PNG stream in MNG".into()));
                }
                in_png = true;
            }
            b"IEND" => {
                if !in_png {
                    return Err(Error::Decode("MNG IEND outside a PNG stream".into()));
                }
                let delay = fram.delay;
                fram.finish_layer();
                if frame == page {
                    if delay == 0 {
                        return Ok(None);
                    }
                    if ticks_per_second == 0 {
                        return Err(Error::Decode(
                            "MNG has a frame delay but zero ticks per second".into(),
                        ));
                    }
                    let milliseconds =
                        (u64::from(delay) * 1000).div_ceil(u64::from(ticks_per_second));
                    return Ok(Some(Duration::from_millis(milliseconds.max(1))));
                }
                frame += 1;
                in_png = false;
            }
            b"FRAM" => {
                if in_png {
                    return Err(Error::Decode("MNG FRAM inside a PNG stream".into()));
                }
                fram.apply(chunk.data)?;
            }
            b"MEND" => break,
            _ => {}
        }
    }
    Err(Error::Invalid(format!(
        "MNG frame {} is unavailable",
        page + 1
    )))
}

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    raw: &'a [u8],
}

fn read_chunk<'a>(input: &'a [u8], position: &mut usize) -> Result<Chunk<'a>> {
    let start = *position;
    let header = input
        .get(start..start + 8)
        .ok_or_else(|| Error::Decode("truncated MNG/PNG chunk header".into()))?;
    let length = u32::from_be_bytes(header[..4].try_into().expect("checked chunk")) as usize;
    let kind: [u8; 4] = header[4..8].try_into().expect("checked chunk");
    let data_start = start + 8;
    let data_end = data_start
        .checked_add(length)
        .ok_or_else(|| Error::Decode("chunk length overflow".into()))?;
    let end = data_end
        .checked_add(4)
        .ok_or_else(|| Error::Decode("chunk length overflow".into()))?;
    let data = input
        .get(data_start..data_end)
        .ok_or_else(|| Error::Decode("truncated MNG/PNG chunk data".into()))?;
    let expected = u32::from_be_bytes(
        input
            .get(data_end..end)
            .ok_or_else(|| Error::Decode("truncated MNG/PNG chunk CRC".into()))?
            .try_into()
            .expect("checked CRC"),
    );
    let mut hasher = Hasher::new();
    hasher.update(&kind);
    hasher.update(data);
    if hasher.finalize() != expected {
        return Err(Error::Decode(format!(
            "MNG/PNG {} chunk CRC mismatch",
            String::from_utf8_lossy(&kind)
        )));
    }
    *position = end;
    Ok(Chunk {
        kind,
        data,
        raw: &input[start..end],
    })
}

fn write_chunk(output: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    output.extend_from_slice(&(data.len() as u32).to_be_bytes());
    output.extend_from_slice(&kind);
    output.extend_from_slice(data);
    let mut hasher = Hasher::new();
    hasher.update(&kind);
    hasher.update(data);
    output.extend_from_slice(&hasher.finalize().to_be_bytes());
}

fn is_global_png_ancillary(kind: &[u8; 4]) -> bool {
    matches!(
        kind,
        b"gAMA" | b"cHRM" | b"iCCP" | b"sBIT" | b"sRGB" | b"pHYs"
    )
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("MNG");

#[cfg(test)]
mod tests {
    use super::*;

    fn fram(delay: u32, change: u8) -> Vec<u8> {
        let mut data = vec![1, 0, change, 0, 0, 0];
        data.extend_from_slice(&delay.to_be_bytes());
        data
    }

    fn append_embedded_png(output: &mut Vec<u8>, encoded: &[u8]) {
        let mut position = 8;
        while position < encoded.len() {
            let chunk = read_chunk(encoded, &mut position).unwrap();
            if &chunk.kind != b"MHDR" && &chunk.kind != b"MEND" {
                output.extend_from_slice(chunk.raw);
            }
        }
    }

    fn timed_animation(delays: &[Option<(u8, u32)>]) -> Vec<u8> {
        let red = MngCodec
            .encode(
                &Image::new(1, 1, vec![255, 0, 0, 255]).unwrap(),
                &EncodeOptions::default(),
            )
            .unwrap();
        let blue = MngCodec
            .encode(
                &Image::new(1, 1, vec![0, 0, 255, 255]).unwrap(),
                &EncodeOptions::default(),
            )
            .unwrap();
        let mut output = Vec::new();
        output.extend_from_slice(MNG_SIGNATURE);
        let mut header = Vec::new();
        for value in [1, 1, 1000, delays.len() as u32, delays.len() as u32, 0, 3] {
            header.extend_from_slice(&value.to_be_bytes());
        }
        write_chunk(&mut output, *b"MHDR", &header);
        for (index, delay) in delays.iter().enumerate() {
            if let Some((change, ticks)) = delay {
                write_chunk(&mut output, *b"FRAM", &fram(*ticks, *change));
            }
            append_embedded_png(&mut output, if index % 2 == 0 { &red } else { &blue });
        }
        write_chunk(&mut output, *b"MEND", &[]);
        output
    }

    #[test]
    fn fram_delays_support_one_shot_and_persistent_changes() {
        let input = timed_animation(&[Some((1, 25)), None, Some((2, 40)), None]);
        assert_eq!(frame_count(&input).unwrap(), 4);
        assert_eq!(
            frame_delay(&input, 0).unwrap(),
            Some(Duration::from_millis(25))
        );
        assert_eq!(frame_delay(&input, 1).unwrap(), None);
        assert_eq!(
            frame_delay(&input, 2).unwrap(),
            Some(Duration::from_millis(40))
        );
        assert_eq!(
            frame_delay(&input, 3).unwrap(),
            Some(Duration::from_millis(40))
        );
        for page in 0..4 {
            let image = MngCodec
                .decode(
                    &input,
                    &DecodeOptions {
                        page,
                        ..DecodeOptions::default()
                    },
                )
                .unwrap();
            let expected = if page % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(image.as_rgba(), expected);
        }
        assert!(frame_delay(&input, 4).is_err());
    }

    #[test]
    fn nonzero_delay_requires_a_tick_rate() {
        let mut input = timed_animation(&[Some((1, 25))]);
        input[24..28].fill(0);
        let mut hasher = Hasher::new();
        hasher.update(b"MHDR");
        hasher.update(&input[16..44]);
        let crc = hasher.finalize().to_be_bytes();
        input[44..48].copy_from_slice(&crc);
        assert!(frame_delay(&input, 0).is_err());
    }

    #[test]
    fn unsupported_fram_composition_is_rejected() {
        let mut data = fram(25, 1);
        data[0] = 2;
        let mut state = FramState::default();
        assert!(matches!(state.apply(&data), Err(Error::Unsupported(_))));
        data[0] = 1;
        data[3] = 1;
        assert!(matches!(state.apply(&data), Err(Error::Unsupported(_))));
    }

    #[test]
    fn imagemagick_mng_frames_are_decoded_independently() {
        let input = include_bytes!("../tests/animation.mng");
        let first = MngCodec.decode(input, &DecodeOptions::default()).unwrap();
        let second = MngCodec
            .decode(
                input,
                &DecodeOptions {
                    page: 1,
                    ..DecodeOptions::default()
                },
            )
            .unwrap();
        assert_eq!(first.dimensions(), (32, 32));
        assert_eq!(second.dimensions(), (32, 32));
        assert!(
            first
                .as_rgba()
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );
        assert!(
            second
                .as_rgba()
                .chunks_exact(4)
                .all(|pixel| pixel == [0, 0, 255, 255])
        );
        assert!(
            MngCodec
                .decode(
                    input,
                    &DecodeOptions {
                        page: 2,
                        ..DecodeOptions::default()
                    }
                )
                .is_err()
        );
    }

    #[test]
    fn single_image_mng_round_trip_preserves_rgba() {
        let image = Image::new(2, 1, vec![1, 2, 3, 4, 250, 251, 252, 255]).unwrap();
        let encoded = MngCodec.encode(&image, &EncodeOptions::default()).unwrap();
        assert!(encoded.starts_with(MNG_SIGNATURE));
        assert_eq!(
            MngCodec
                .decode(&encoded, &DecodeOptions::default())
                .unwrap(),
            image
        );
    }

    #[test]
    fn corrupt_chunk_crc_is_rejected() {
        let mut input = include_bytes!("../tests/reference.mng").to_vec();
        let index = input
            .windows(4)
            .position(|window| window == b"IDAT")
            .unwrap();
        input[index + 4] ^= 1;
        assert!(MngCodec.decode(&input, &DecodeOptions::default()).is_err());
    }
}

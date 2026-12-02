use wv_core::{Error, Image, Result};
use wv_plugin_api::{Codec, DecodeOptions, EncodeOptions};

pub struct PcxCodec;

impl Codec for PcxCodec {
    fn name(&self) -> &'static str {
        "PCX"
    }

    fn formats(&self) -> &'static str {
        "PCX"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("PCX contains one image".into()));
        }
        let (mut image, channels) = decode_pcx(input)?;
        if channels == 4 && !options.allow_alpha {
            composite(&mut image, options.background);
        }
        Ok(image)
    }

    fn encode(&self, image: &Image, _options: &EncodeOptions) -> Result<Vec<u8>> {
        encode_pcx(image)
    }
}

fn decode_pcx(input: &[u8]) -> Result<(Image, u8)> {
    if input.len() < 128 || input[0] != 0x0a {
        return Err(Error::Decode("not a PCX file".into()));
    }
    let encoding = input[2];
    let bits = input[3];
    let x_min = u16::from_le_bytes([input[4], input[5]]);
    let y_min = u16::from_le_bytes([input[6], input[7]]);
    let x_max = u16::from_le_bytes([input[8], input[9]]);
    let y_max = u16::from_le_bytes([input[10], input[11]]);
    let planes = input[65];
    let stride = u16::from_le_bytes([input[66], input[67]]) as usize;
    if encoding != 1 || planes == 0 || stride == 0 || x_max < x_min || y_max < y_min {
        return Err(Error::Decode("unsupported or invalid PCX header".into()));
    }
    let width = (x_max - x_min) as u32 + 1;
    let height = (y_max - y_min) as u32 + 1;
    let channels = match (bits, planes) {
        (8, 1) => 1,
        (8, 3) => 3,
        (8, 4) => 4,
        (1, 1..=4) | (2, 1) | (4, 1) => 1,
        _ => {
            return Err(Error::Unsupported(format!(
                "PCX layout {bits} bits × {planes} planes"
            )));
        }
    };
    let plane_bytes = stride
        .checked_mul(height as usize)
        .ok_or_else(|| Error::Decode("PCX plane size overflow".into()))?;
    let expected = plane_bytes
        .checked_mul(planes as usize)
        .ok_or_else(|| Error::Decode("PCX data size overflow".into()))?;
    let palette_offset =
        (input.len() >= 769 && input[input.len() - 769] == 0x0c).then(|| input.len() - 769);
    let data_end = palette_offset.unwrap_or(input.len());
    let mut position = 128_usize;
    let mut decoded = Vec::with_capacity(expected);
    while decoded.len() < expected {
        let first = *input
            .get(position)
            .ok_or_else(|| Error::Decode("truncated PCX RLE data".into()))?;
        position += 1;
        let (count, value) = if first & 0xc0 == 0xc0 {
            let count = (first & 0x3f) as usize;
            if count == 0 {
                return Err(Error::Decode("zero-length PCX RLE run".into()));
            }
            let value = *input
                .get(position)
                .ok_or_else(|| Error::Decode("truncated PCX RLE run".into()))?;
            position += 1;
            (count, value)
        } else {
            (1, first)
        };
        if decoded.len() + count > expected || position > data_end {
            return Err(Error::Decode(format!(
                "PCX RLE exceeds its planes: decoded {}, expected {}, position {}, data end {}",
                decoded.len(),
                expected,
                position,
                data_end
            )));
        }
        decoded.resize(decoded.len() + count, value);
    }
    let output_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| Error::Decode("PCX output size overflow".into()))?;
    let mut pixels = vec![0_u8; output_len];
    for y in 0..height as usize {
        for x in 0..width as usize {
            let target = (y * width as usize + x) * 4;
            match (bits, planes) {
                (8, 3) | (8, 4) => {
                    for channel in 0..3 {
                        pixels[target + channel] =
                            decoded[(y * planes as usize + channel) * stride + x];
                    }
                    pixels[target + 3] = if planes == 4 {
                        decoded[(y * planes as usize + 3) * stride + x]
                    } else {
                        255
                    };
                }
                (8, 1) => {
                    let index = decoded[y * stride + x] as usize;
                    let color = if let Some(offset) = palette_offset {
                        let start = offset + 1 + index * 3;
                        [input[start], input[start + 1], input[start + 2], 255]
                    } else {
                        let value = index as u8;
                        [value, value, value, 255]
                    };
                    pixels[target..target + 4].copy_from_slice(&color);
                }
                _ => {
                    let index = packed_index(&decoded, bits, planes, stride, x, y);
                    let start = 16 + index * 3;
                    pixels[target..target + 3].copy_from_slice(&input[start..start + 3]);
                    pixels[target + 3] = 255;
                }
            }
        }
    }
    let mut image = Image::new(width, height, pixels)?;
    let dpi_x = u16::from_le_bytes([input[12], input[13]]) as u32;
    let dpi_y = u16::from_le_bytes([input[14], input[15]]) as u32;
    if dpi_x > 0 && dpi_y > 0 {
        image.set_dpi(Some((dpi_x, dpi_y)));
    }
    Ok((image, channels))
}

fn packed_index(data: &[u8], bits: u8, planes: u8, stride: usize, x: usize, y: usize) -> usize {
    if bits == 1 && planes > 1 {
        return (0..planes as usize).fold(0_usize, |index, plane| {
            let bit = (data[(y * planes as usize + plane) * stride + x / 8] >> (7 - x % 8)) & 1;
            index | ((bit as usize) << plane)
        });
    }
    let byte = data[y * stride + x * bits as usize / 8];
    match bits {
        1 => ((byte >> (7 - x % 8)) & 1) as usize,
        2 => ((byte >> (6 - 2 * (x % 4))) & 3) as usize,
        4 => ((byte >> (4 - 4 * (x % 2))) & 0x0f) as usize,
        _ => unreachable!("validated packed PCX layout"),
    }
}

fn encode_pcx(image: &Image) -> Result<Vec<u8>> {
    let (width, height) = image.dimensions();
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err(Error::Unsupported(
            "PCX dimensions exceed 16-bit coordinates".into(),
        ));
    }
    let stride = (width as usize).div_ceil(2) * 2;
    let plane_bytes = stride
        .checked_mul(height as usize)
        .ok_or_else(|| Error::Encode("PCX plane size overflow".into()))?;
    let capacity = plane_bytes
        .checked_mul(6)
        .and_then(|size| size.checked_add(128))
        .ok_or_else(|| Error::Encode("PCX output size overflow".into()))?;
    let mut output = vec![0_u8; 128];
    output.reserve(capacity);
    output[0] = 0x0a;
    output[1] = 5;
    output[2] = 1;
    output[3] = 8;
    output[8..10].copy_from_slice(&(width as u16 - 1).to_le_bytes());
    output[10..12].copy_from_slice(&(height as u16 - 1).to_le_bytes());
    let (dpi_x, dpi_y) = image.dpi().unwrap_or((0, 0));
    output[12..14].copy_from_slice(&(dpi_x.min(u16::MAX as u32) as u16).to_le_bytes());
    output[14..16].copy_from_slice(&(dpi_y.min(u16::MAX as u32) as u16).to_le_bytes());
    output[65] = 3;
    output[66..68].copy_from_slice(&(stride as u16).to_le_bytes());
    output[68..70].copy_from_slice(&1_u16.to_le_bytes());
    for y in 0..height as usize {
        for channel in 0..3 {
            let mut plane = Vec::with_capacity(stride);
            for x in 0..width as usize {
                plane.push(image.as_rgba()[(y * width as usize + x) * 4 + channel]);
            }
            plane.resize(stride, 0);
            encode_rle(&plane, &mut output);
        }
    }
    Ok(output)
}

fn encode_rle(input: &[u8], output: &mut Vec<u8>) {
    let mut position = 0;
    while position < input.len() {
        let value = input[position];
        let mut count = 1;
        while position + count < input.len() && input[position + count] == value && count < 63 {
            count += 1;
        }
        if count < 2 && value & 0xc0 != 0xc0 {
            output.push(value);
        } else {
            output.extend_from_slice(&[0xc0 | count as u8, value]);
        }
        position += count;
    }
}

fn composite(image: &mut Image, background: [u8; 4]) {
    for pixel in image.as_rgba_mut().chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        for channel in 0..3 {
            pixel[channel] = ((pixel[channel] as u32 * alpha
                + background[channel] as u32 * background[3] as u32 * (255 - alpha) / 255
                + 127)
                / 255) as u8;
        }
        pixel[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_round_trip_uses_planar_rle() {
        let source = Image::new(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
            ],
        )
        .unwrap();
        let encoded = PcxCodec.encode(&source, &EncodeOptions::default()).unwrap();
        assert_eq!(&encoded[..4], &[0x0a, 5, 1, 8]);
        assert_eq!(encoded[65], 3);
        let decoded = PcxCodec
            .decode(&encoded, &DecodeOptions::default())
            .unwrap();
        let mut expected = source.clone();
        expected.as_rgba_mut()[15] = 255;
        assert_eq!(decoded, expected);
    }

    #[test]
    fn palette_and_rle_high_bytes_decode() {
        let mut bytes = vec![0_u8; 128];
        bytes[0] = 0x0a;
        bytes[1] = 5;
        bytes[2] = 1;
        bytes[3] = 8;
        bytes[8..10].copy_from_slice(&1_u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&1_u16.to_le_bytes());
        bytes[65] = 1;
        bytes[66..68].copy_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&[0xc4, 0xc1]);
        bytes.push(0x0c);
        for index in 0..256 {
            bytes.extend_from_slice(&[index as u8, 0, 0]);
        }
        let image = PcxCodec.decode(&bytes, &DecodeOptions::default()).unwrap();
        assert_eq!(
            image.as_rgba(),
            &[
                193, 0, 0, 255, 193, 0, 0, 255, 193, 0, 0, 255, 193, 0, 0, 255
            ]
        );
    }

    #[test]
    fn packed_four_bit_pixels_decode() {
        let mut bytes = vec![0_u8; 128];
        bytes[0] = 0x0a;
        bytes[2] = 1;
        bytes[3] = 4;
        bytes[8..10].copy_from_slice(&1_u16.to_le_bytes());
        bytes[65] = 1;
        bytes[66..68].copy_from_slice(&2_u16.to_le_bytes());
        bytes[16..19].copy_from_slice(&[255, 0, 0]);
        bytes[19..22].copy_from_slice(&[0, 255, 0]);
        bytes.extend_from_slice(&[0x01, 0]);
        let image = PcxCodec.decode(&bytes, &DecodeOptions::default()).unwrap();
        assert_eq!(image.as_rgba()[..3], [255, 0, 0]);
        assert_eq!(image.as_rgba()[4..7], [0, 255, 0]);
    }

    #[test]
    fn malformed_pcx_is_rejected() {
        assert!(PcxCodec.decode(&[], &DecodeOptions::default()).is_err());
        let mut bytes = vec![0_u8; 128];
        bytes[0] = 0x0a;
        bytes[2] = 1;
        bytes[3] = 8;
        bytes[65] = 1;
        bytes[66..68].copy_from_slice(&1_u16.to_le_bytes());
        assert!(PcxCodec.decode(&bytes, &DecodeOptions::default()).is_err());
    }
}

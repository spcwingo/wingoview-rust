use wv_core::{Error, Image, Result};
use wv_plugin_api::{Codec, DecodeOptions, EncodeOptions};

const HEADER_LEN: usize = 14;
const END_MARKER: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];
const MAX_AXIS: u32 = 100_000;
const MAX_PIXELS: u64 = 400_000_000;

pub struct QoiCodec;

impl Codec for QoiCodec {
    fn name(&self) -> &'static str {
        "QOI"
    }

    fn formats(&self) -> &'static str {
        "QOI"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        check_page(options)?;
        let (width, height, channels, mut pixels) = decode_qoi(input)?;
        if channels == 4 && !options.allow_alpha {
            composite(&mut pixels, options.background);
        }
        Image::new(width, height, pixels)
    }

    fn encode(&self, image: &Image, _options: &EncodeOptions) -> Result<Vec<u8>> {
        encode_qoi(image)
    }
}

fn check_page(options: &DecodeOptions) -> Result<()> {
    if options.page == 0 {
        Ok(())
    } else {
        Err(Error::Unsupported("QOI contains one image".into()))
    }
}

fn decode_qoi(input: &[u8]) -> Result<(u32, u32, u8, Vec<u8>)> {
    if input.len() < HEADER_LEN + END_MARKER.len() || &input[..4] != b"qoif" {
        return Err(Error::Decode("not a QOI file".into()));
    }
    let width = u32::from_be_bytes(input[4..8].try_into().expect("header"));
    let height = u32::from_be_bytes(input[8..12].try_into().expect("header"));
    let channels = input[12];
    let color_space = input[13];
    if width == 0 || height == 0 || width > MAX_AXIS || height > MAX_AXIS {
        return Err(Error::Decode(format!(
            "invalid QOI dimensions {width}x{height}"
        )));
    }
    let count = width as u64 * height as u64;
    if count == 0 || count >= MAX_PIXELS {
        return Err(Error::Decode(
            "QOI pixel count exceeds the compatibility limit".into(),
        ));
    }
    if !(channels == 3 || channels == 4) || color_space > 1 {
        return Err(Error::Decode(
            "invalid QOI channel or color-space declaration".into(),
        ));
    }
    let output_len = (count as usize)
        .checked_mul(4)
        .ok_or_else(|| Error::Decode("QOI output size overflow".into()))?;
    let mut output = Vec::with_capacity(output_len);
    let mut index = [[0_u8; 4]; 64];
    let mut pixel = [0_u8, 0, 0, 255];
    let mut position = HEADER_LEN;
    let mut run = 0_u8;
    while output.len() < output_len {
        if run > 0 {
            run -= 1;
        } else {
            let first = take(input, &mut position, 1)?[0];
            match first {
                0x00..=0x3f => pixel = index[first as usize],
                0x40..=0x7f => {
                    pixel[0] = pixel[0]
                        .wrapping_add(((first >> 4) & 3) as i8 as u8)
                        .wrapping_sub(2);
                    pixel[1] = pixel[1]
                        .wrapping_add(((first >> 2) & 3) as i8 as u8)
                        .wrapping_sub(2);
                    pixel[2] = pixel[2]
                        .wrapping_add((first & 3) as i8 as u8)
                        .wrapping_sub(2);
                }
                0x80..=0xbf => {
                    let second = take(input, &mut position, 1)?[0];
                    let green = (first & 0x3f) as i16 - 32;
                    let red = green + ((second >> 4) & 0x0f) as i16 - 8;
                    let blue = green + (second & 0x0f) as i16 - 8;
                    pixel[0] = add_signed(pixel[0], red);
                    pixel[1] = add_signed(pixel[1], green);
                    pixel[2] = add_signed(pixel[2], blue);
                }
                0xc0..=0xfd => run = first & 0x3f,
                0xfe => pixel[..3].copy_from_slice(take(input, &mut position, 3)?),
                0xff => pixel.copy_from_slice(take(input, &mut position, 4)?),
            }
        }
        output.extend_from_slice(&pixel);
        index[hash(pixel)] = pixel;
    }
    if take(input, &mut position, END_MARKER.len())? != END_MARKER || position != input.len() {
        return Err(Error::Decode(
            "QOI end marker or file length is invalid".into(),
        ));
    }
    Ok((width, height, channels, output))
}

fn take<'a>(input: &'a [u8], position: &mut usize, count: usize) -> Result<&'a [u8]> {
    let end = position
        .checked_add(count)
        .ok_or_else(|| Error::Decode("QOI offset overflow".into()))?;
    let bytes = input
        .get(*position..end)
        .ok_or_else(|| Error::Decode("truncated QOI data".into()))?;
    *position = end;
    Ok(bytes)
}

fn add_signed(value: u8, difference: i16) -> u8 {
    (value as i16 + difference).rem_euclid(256) as u8
}

fn hash(pixel: [u8; 4]) -> usize {
    (pixel[0] as usize * 3 + pixel[1] as usize * 5 + pixel[2] as usize * 7 + pixel[3] as usize * 11)
        % 64
}

fn encode_qoi(image: &Image) -> Result<Vec<u8>> {
    let (width, height) = image.dimensions();
    let count = width as u64 * height as u64;
    if width > MAX_AXIS || height > MAX_AXIS || count >= MAX_PIXELS {
        return Err(Error::Unsupported(
            "image exceeds QOI compatibility limits".into(),
        ));
    }
    let channels = if image.as_rgba().chunks_exact(4).any(|pixel| pixel[3] != 255) {
        4
    } else {
        3
    };
    let capacity = (count as usize)
        .checked_mul(channels as usize + 1)
        .and_then(|size| size.checked_add(HEADER_LEN + END_MARKER.len()))
        .ok_or_else(|| Error::Encode("QOI output size overflow".into()))?;
    let mut output = Vec::with_capacity(capacity);
    output.extend_from_slice(b"qoif");
    output.extend_from_slice(&width.to_be_bytes());
    output.extend_from_slice(&height.to_be_bytes());
    output.extend_from_slice(&[channels, 0]);
    let mut index = [[0_u8; 4]; 64];
    let mut previous = [0_u8, 0, 0, 255];
    let mut run = 0_u8;
    for (number, source) in image.as_rgba().chunks_exact(4).enumerate() {
        let pixel = [source[0], source[1], source[2], source[3]];
        if pixel == previous {
            run += 1;
            if run == 62 {
                output.push(0xc0 | (run - 1));
                run = 0;
            }
        } else {
            if run > 0 {
                output.push(0xc0 | (run - 1));
                run = 0;
            }
            let index_position = hash(pixel);
            if index[index_position] == pixel {
                output.push(index_position as u8);
            } else {
                index[index_position] = pixel;
                if pixel[3] != previous[3] {
                    output.push(0xff);
                    output.extend_from_slice(&pixel);
                } else {
                    let red = pixel[0].wrapping_sub(previous[0]) as i8;
                    let green = pixel[1].wrapping_sub(previous[1]) as i8;
                    let blue = pixel[2].wrapping_sub(previous[2]) as i8;
                    let red_green = red.wrapping_sub(green);
                    let blue_green = blue.wrapping_sub(green);
                    if (-2..=1).contains(&red)
                        && (-2..=1).contains(&green)
                        && (-2..=1).contains(&blue)
                    {
                        output.push(
                            0x40 | ((red + 2) as u8) << 4
                                | ((green + 2) as u8) << 2
                                | (blue + 2) as u8,
                        );
                    } else if (-32..=31).contains(&green)
                        && (-8..=7).contains(&red_green)
                        && (-8..=7).contains(&blue_green)
                    {
                        output.push(0x80 | (green + 32) as u8);
                        output.push(((red_green + 8) as u8) << 4 | (blue_green + 8) as u8);
                    } else {
                        output.push(0xfe);
                        output.extend_from_slice(&pixel[..3]);
                    }
                }
            }
        }
        previous = pixel;
        if number + 1 == count as usize && run > 0 {
            output.push(0xc0 | (run - 1));
        }
    }
    output.extend_from_slice(&END_MARKER);
    Ok(output)
}

fn composite(pixels: &mut [u8], background: [u8; 4]) {
    for pixel in pixels.chunks_exact_mut(4) {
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

    fn header(width: u32, height: u32, channels: u8) -> Vec<u8> {
        let mut bytes = vec![b'q', b'o', b'i', b'f'];
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[channels, 0]);
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Image> {
        QoiCodec.decode(bytes, &DecodeOptions::default())
    }

    #[test]
    fn all_qoi_opcodes_decode() {
        let first = [10, 20, 30, 255];
        let second = [11, 19, 28, 255];
        let third = [12, 19, 29, 255];
        let fourth = [100, 110, 120, 128];
        let mut bytes = header(7, 1, 4);
        bytes.push(0xfe);
        bytes.extend_from_slice(&first[..3]);
        bytes.push(0x40 | (3 << 4) | (1 << 2));
        bytes.push(0x80 | 32);
        bytes.push((9 << 4) | 9);
        bytes.push(hash(first) as u8);
        bytes.push(0xc1);
        bytes.push(0xff);
        bytes.extend_from_slice(&fourth);
        bytes.extend_from_slice(&END_MARKER);
        let image = decode(&bytes).unwrap();
        let expected = [first, second, third, first, first, first, fourth].concat();
        assert_eq!(image.as_rgba(), expected);
    }

    #[test]
    fn round_trip_preserves_alpha_and_rows() {
        let image = Image::new(
            3,
            2,
            vec![
                0, 0, 0, 255, 0, 0, 0, 255, 255, 0, 0, 255, 1, 2, 3, 4, 1, 2, 3, 4, 10, 20, 30, 255,
            ],
        )
        .unwrap();
        let encoded = QoiCodec.encode(&image, &EncodeOptions::default()).unwrap();
        assert_eq!(&encoded[encoded.len() - 8..], &END_MARKER);
        assert_eq!(decode(&encoded).unwrap(), image);
    }

    #[test]
    fn malformed_files_fail_without_panicking() {
        for bytes in [b"".as_slice(), b"qoif", &header(1, 1, 3)] {
            assert!(decode(bytes).is_err());
        }
        let mut bad_marker = header(1, 1, 3);
        bad_marker.extend_from_slice(&[0xfe, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(decode(&bad_marker).is_err());
        let mut truncated = header(2, 1, 3);
        truncated.push(0xfe);
        truncated.extend_from_slice(&[1, 2, 3]);
        assert!(decode(&truncated).is_err());
    }

    #[test]
    fn invalid_dimensions_and_channels_are_rejected() {
        assert!(decode(&header(0, 1, 3)).is_err());
        assert!(decode(&header(100_001, 1, 3)).is_err());
        assert!(decode(&header(1, 1, 2)).is_err());
    }

    #[test]
    fn alpha_can_be_composited() {
        let mut bytes = header(1, 1, 4);
        bytes.extend_from_slice(&[0xff, 100, 0, 0, 0]);
        bytes.extend_from_slice(&END_MARKER);
        let image = QoiCodec
            .decode(
                &bytes,
                &DecodeOptions {
                    allow_alpha: false,
                    background: [0, 100, 0, 255],
                    page: 0,
                },
            )
            .unwrap();
        assert_eq!(image.as_rgba(), &[0, 100, 0, 255]);
    }
}

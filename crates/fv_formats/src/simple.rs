use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use std::collections::HashMap;

pub struct XbmCodec;
pub struct XpmCodec;
pub struct WbmpCodec;

impl Codec for XbmCodec {
    fn name(&self) -> &'static str {
        "XBM"
    }
    fn formats(&self) -> &'static str {
        "XBM"
    }
    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        check_page(options, "XBM")?;
        decode_xbm(text(input)?)
    }
}

impl Codec for XpmCodec {
    fn name(&self) -> &'static str {
        "XPM"
    }
    fn formats(&self) -> &'static str {
        "XPM"
    }
    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        check_page(options, "XPM")?;
        decode_xpm(text(input)?)
    }
}

impl Codec for WbmpCodec {
    fn name(&self) -> &'static str {
        "WBMP"
    }
    fn formats(&self) -> &'static str {
        "WBMP"
    }
    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        check_page(options, "WBMP")?;
        decode_wbmp(input)
    }
}

fn check_page(options: &DecodeOptions, format: &str) -> Result<()> {
    if options.page == 0 {
        Ok(())
    } else {
        Err(Error::Unsupported(format!("{format} contains one image")))
    }
}

fn text(input: &[u8]) -> Result<&str> {
    std::str::from_utf8(input.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(input))
        .map_err(|_| Error::Decode("text image must be UTF-8/ASCII".into()))
}

fn decode_xbm(source: &str) -> Result<Image> {
    let source = remove_c_comments(source)?;
    let mut width = None;
    let mut height = None;
    for line in source.lines() {
        let mut words = line.split_whitespace();
        if words.next() != Some("#define") {
            continue;
        }
        let Some(name) = words.next() else { continue };
        let Some(value) = words.next() else { continue };
        if name.ends_with("_width") {
            width = Some(parse_decimal(value, "XBM width")?);
        } else if name.ends_with("_height") {
            height = Some(parse_decimal(value, "XBM height")?);
        }
    }
    let width = width.ok_or_else(|| Error::Decode("XBM width is missing".into()))?;
    let height = height.ok_or_else(|| Error::Decode("XBM height is missing".into()))?;
    if width == 0 || height == 0 {
        return Err(Error::Decode("XBM dimensions must be positive".into()));
    }
    let bits = source
        .split_once("bits")
        .map(|(_, rest)| rest)
        .ok_or_else(|| Error::Decode("XBM bits array is missing".into()))?;
    let start = bits
        .find('{')
        .ok_or_else(|| Error::Decode("XBM array body is missing".into()))?;
    let end = bits[start + 1..]
        .find('}')
        .ok_or_else(|| Error::Decode("unterminated XBM array".into()))?;
    let body = &bits[start + 1..start + 1 + end];
    let mut data = Vec::new();
    for item in body
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let value = if let Some(hex) = item.strip_prefix("0x").or_else(|| item.strip_prefix("0X")) {
            u8::from_str_radix(hex, 16)
                .map_err(|_| Error::Decode(format!("invalid XBM byte {item}")))?
        } else {
            item.parse::<u8>()
                .map_err(|_| Error::Decode(format!("invalid XBM byte {item}")))?
        };
        data.push(value);
    }
    let stride = (width as usize)
        .checked_add(7)
        .map(|value| value / 8)
        .ok_or_else(|| Error::Decode("XBM row size overflow".into()))?;
    let expected = stride
        .checked_mul(height as usize)
        .ok_or_else(|| Error::Decode("XBM data size overflow".into()))?;
    if data.len() != expected {
        return Err(Error::Decode(format!(
            "XBM contains {} bytes; expected {expected}",
            data.len()
        )));
    }
    let mut pixels = vec![255_u8; rgba_capacity(width, height)?];
    for y in 0..height as usize {
        for x in 0..width as usize {
            if data[y * stride + x / 8] & (1 << (x % 8)) != 0 {
                pixels[(y * width as usize + x) * 4..(y * width as usize + x) * 4 + 3].fill(0);
            }
        }
    }
    Image::new(width, height, pixels)
}

fn remove_c_comments(source: &str) -> Result<String> {
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index..].starts_with(b"/*") {
            let end = bytes[index + 2..]
                .windows(2)
                .position(|window| window == b"*/")
                .ok_or_else(|| Error::Decode("unterminated C comment".into()))?;
            output.push(' ');
            index += 2 + end + 2;
        } else if bytes[index..].starts_with(b"//") {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
        } else {
            let character = source[index..].chars().next().expect("character boundary");
            output.push(character);
            index += character.len_utf8();
        }
    }
    Ok(output)
}

fn parse_decimal(value: &str, name: &str) -> Result<u32> {
    value
        .parse::<u32>()
        .map_err(|_| Error::Decode(format!("invalid {name}: {value}")))
}

fn rgba_capacity(width: u32, height: u32) -> Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| Error::Decode("image allocation size overflow".into()))
}

fn decode_xpm(source: &str) -> Result<Image> {
    let strings = quoted_strings(source)?;
    let header = strings
        .first()
        .ok_or_else(|| Error::Decode("XPM header is missing".into()))?;
    let fields: Vec<_> = header.split_whitespace().collect();
    if fields.len() < 4 {
        return Err(Error::Decode(
            "XPM header needs width, height, colors, and characters per pixel".into(),
        ));
    }
    let width = parse_decimal(fields[0], "XPM width")?;
    let height = parse_decimal(fields[1], "XPM height")?;
    let color_count = parse_decimal(fields[2], "XPM color count")? as usize;
    let characters = parse_decimal(fields[3], "XPM characters per pixel")? as usize;
    if width == 0 || height == 0 || color_count == 0 || characters == 0 {
        return Err(Error::Decode("XPM header values must be positive".into()));
    }
    let expected_strings = color_count
        .checked_add(height as usize)
        .and_then(|count| count.checked_add(1))
        .ok_or_else(|| Error::Decode("XPM item count overflow".into()))?;
    if strings.len() != expected_strings {
        return Err(Error::Decode(
            "XPM color or row count does not match its header".into(),
        ));
    }
    let row_len = (width as usize)
        .checked_mul(characters)
        .ok_or_else(|| Error::Decode("XPM row size overflow".into()))?;
    let mut colors = HashMap::new();
    for line in &strings[1..=color_count] {
        if line.len() < characters {
            return Err(Error::Decode("XPM color key is truncated".into()));
        }
        let key = line.as_bytes()[..characters].to_vec();
        let descriptor = std::str::from_utf8(&line.as_bytes()[characters..])
            .map_err(|_| Error::Decode("XPM color descriptor is not UTF-8".into()))?;
        let color = parse_xpm_color(descriptor)?;
        if colors.insert(key, color).is_some() {
            return Err(Error::Decode("duplicate XPM color key".into()));
        }
    }
    let mut pixels = Vec::with_capacity(rgba_capacity(width, height)?);
    for row in &strings[color_count + 1..] {
        if row.len() != row_len {
            return Err(Error::Decode(
                "XPM row width does not match its header".into(),
            ));
        }
        for symbol in row.as_bytes().chunks_exact(characters) {
            let color = colors
                .get(symbol)
                .ok_or_else(|| Error::Decode("XPM row uses an undefined color".into()))?;
            pixels.extend_from_slice(color);
        }
    }
    Image::new(width, height, pixels)
}

fn quoted_strings(source: &str) -> Result<Vec<String>> {
    let mut output = Vec::new();
    let mut chars = source.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '"' {
            continue;
        }
        let mut value = String::new();
        let mut terminated = false;
        while let Some(character) = chars.next() {
            match character {
                '"' => {
                    terminated = true;
                    break;
                }
                '\\' => {
                    let escaped = chars
                        .next()
                        .ok_or_else(|| Error::Decode("truncated XPM escape".into()))?;
                    match escaped {
                        'n' => value.push('\n'),
                        'r' => value.push('\r'),
                        't' => value.push('\t'),
                        '\\' => value.push('\\'),
                        '"' => value.push('"'),
                        'x' => {
                            let first = chars
                                .next()
                                .ok_or_else(|| Error::Decode("truncated XPM hex escape".into()))?;
                            let second = chars
                                .next()
                                .ok_or_else(|| Error::Decode("truncated XPM hex escape".into()))?;
                            let byte = u8::from_str_radix(&format!("{first}{second}"), 16)
                                .map_err(|_| Error::Decode("invalid XPM hex escape".into()))?;
                            value.push(byte as char);
                        }
                        other => value.push(other),
                    }
                }
                other => value.push(other),
            }
        }
        if !terminated {
            return Err(Error::Decode("unterminated XPM string".into()));
        }
        output.push(value);
    }
    Ok(output)
}

fn parse_xpm_color(descriptor: &str) -> Result<[u8; 4]> {
    let words: Vec<_> = descriptor.split_whitespace().collect();
    let mut selected = None;
    let mut index = 0;
    while index + 1 < words.len() {
        let key = words[index];
        let value = words[index + 1];
        if key == "c" {
            selected = Some(value);
            break;
        }
        if selected.is_none() && matches!(key, "s" | "m" | "g" | "g4") {
            selected = Some(value);
        }
        index += 2;
    }
    let value =
        selected.ok_or_else(|| Error::Decode("XPM color has no usable color key".into()))?;
    if value.eq_ignore_ascii_case("none") {
        return Ok([0, 0, 0, 0]);
    }
    if let Some(hex) = value.strip_prefix('#') {
        if hex.len() % 3 != 0 {
            return Err(Error::Decode("invalid XPM hexadecimal color".into()));
        }
        let digits = hex.len() / 3;
        if !(1..=4).contains(&digits) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::Decode("invalid XPM hexadecimal color".into()));
        }
        let max = ((1_u32 << (digits * 4)) - 1) as u64;
        let mut color = [0_u8, 0, 0, 255];
        for (channel, output) in color.iter_mut().enumerate().take(3) {
            let start = channel * digits;
            let component = u32::from_str_radix(&hex[start..start + digits], 16)
                .map_err(|_| Error::Decode("invalid XPM color component".into()))?
                as u64;
            *output = ((component * 255 + max / 2) / max) as u8;
        }
        return Ok(color);
    }
    let normalized = value.to_ascii_lowercase().replace([' ', '_'], "");
    let rgb = match normalized.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" => [0, 255, 255],
        "magenta" => [255, 0, 255],
        "gray" | "grey" => [128, 128, 128],
        "transparent" => return Ok([0, 0, 0, 0]),
        _ => return Err(Error::Unsupported(format!("XPM named color {value}"))),
    };
    Ok([rgb[0], rgb[1], rgb[2], 255])
}

fn decode_wbmp(input: &[u8]) -> Result<Image> {
    let mut position = 0;
    let kind = read_multibyte(input, &mut position)?;
    let fixed = take_byte(input, &mut position)?;
    if kind != 0 || fixed != 0 {
        return Err(Error::Unsupported("only WBMP type 0 is supported".into()));
    }
    let width = read_multibyte(input, &mut position)?;
    let height = read_multibyte(input, &mut position)?;
    if width == 0 || height == 0 {
        return Err(Error::Decode("WBMP dimensions must be positive".into()));
    }
    let stride = (width as usize)
        .checked_add(7)
        .map(|value| value / 8)
        .ok_or_else(|| Error::Decode("WBMP row size overflow".into()))?;
    let expected = stride
        .checked_mul(height as usize)
        .ok_or_else(|| Error::Decode("WBMP size overflow".into()))?;
    let end = position
        .checked_add(expected)
        .ok_or_else(|| Error::Decode("WBMP file size overflow".into()))?;
    let data = input
        .get(position..end)
        .ok_or_else(|| Error::Decode("truncated WBMP pixels".into()))?;
    if end != input.len() {
        return Err(Error::Decode("trailing data after WBMP pixels".into()));
    }
    let mut pixels = vec![255_u8; rgba_capacity(width, height)?];
    for y in 0..height as usize {
        for x in 0..width as usize {
            if data[y * stride + x / 8] & (0x80 >> (x % 8)) != 0 {
                pixels[(y * width as usize + x) * 4..(y * width as usize + x) * 4 + 3].fill(0);
            }
        }
    }
    Image::new(width, height, pixels)
}

fn read_multibyte(input: &[u8], position: &mut usize) -> Result<u32> {
    let mut value = 0_u32;
    for index in 0..5 {
        let byte = take_byte(input, position)?;
        if index == 4 && byte & 0xf0 != 0 {
            return Err(Error::Decode("WBMP integer exceeds 32 bits".into()));
        }
        value = value
            .checked_mul(128)
            .and_then(|value| value.checked_add((byte & 0x7f) as u32))
            .ok_or_else(|| Error::Decode("WBMP integer overflow".into()))?;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Decode("unterminated WBMP integer".into()))
}

fn take_byte(input: &[u8], position: &mut usize) -> Result<u8> {
    let byte = input
        .get(*position)
        .copied()
        .ok_or_else(|| Error::Decode("truncated WBMP header".into()))?;
    *position += 1;
    Ok(byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xbm_decodes_lsb_first_rows() {
        let source = r#"/* sample */
#define sample_width 9
#define sample_height 2
static unsigned char sample_bits[] = { 0x01, 0x01, 0x00, 0x01 };"#;
        let image = XbmCodec
            .decode(source.as_bytes(), &DecodeOptions::default())
            .unwrap();
        assert_eq!(image.dimensions(), (9, 2));
        assert_eq!(&image.as_rgba()[..4], &[0, 0, 0, 255]);
        assert_eq!(&image.as_rgba()[8 * 4..9 * 4], &[0, 0, 0, 255]);
        assert_eq!(&image.as_rgba()[9 * 4..10 * 4], &[255, 255, 255, 255]);
        assert_eq!(&image.as_rgba()[17 * 4..18 * 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn malformed_xbm_is_rejected() {
        assert!(
            XbmCodec
                .decode(b"#define x_width 1", &DecodeOptions::default())
                .is_err()
        );
        assert!(
            XbmCodec
                .decode(
                    b"#define x_width 1\n#define x_height 1\nchar x_bits[]={0,0};",
                    &DecodeOptions::default()
                )
                .is_err()
        );
    }

    #[test]
    fn xpm_decodes_hex_named_and_transparent_colors() {
        let source = r#"/* XPM */
static char *sample[] = {
"3 1 3 1",
"a c #FF0000",
"b c None",
"c c white",
"abc"
};"#;
        let image = XpmCodec
            .decode(source.as_bytes(), &DecodeOptions::default())
            .unwrap();
        assert_eq!(
            image.as_rgba(),
            &[255, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255]
        );
    }

    #[test]
    fn xpm_checks_rows_and_colors() {
        let bad = "\"2 1 1 1\", \"a c #000\", \"ab\"";
        assert!(
            XpmCodec
                .decode(bad.as_bytes(), &DecodeOptions::default())
                .is_err()
        );
        let duplicate = "\"1 1 1 1\", \"a c #000\", \"a c #000\", \"a\"";
        assert!(
            XpmCodec
                .decode(duplicate.as_bytes(), &DecodeOptions::default())
                .is_err()
        );
    }

    #[test]
    fn wbmp_decodes_multibyte_dimensions() {
        let mut bytes = vec![0, 0, 0x81, 0x00, 2];
        let mut first_row = [0_u8; 16];
        first_row[0] = 0x80;
        bytes.extend_from_slice(&first_row);
        let mut second_row = [0_u8; 16];
        second_row[15] = 1;
        bytes.extend_from_slice(&second_row);
        let image = WbmpCodec.decode(&bytes, &DecodeOptions::default()).unwrap();
        assert_eq!(image.dimensions(), (128, 2));
        assert_eq!(&image.as_rgba()[..4], &[0, 0, 0, 255]);
        assert_eq!(&image.as_rgba()[4..8], &[255, 255, 255, 255]);
        assert_eq!(&image.as_rgba()[128 * 4..129 * 4], &[255, 255, 255, 255]);
        assert_eq!(&image.as_rgba()[255 * 4..256 * 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn wbmp_rejects_invalid_headers_and_lengths() {
        assert!(
            WbmpCodec
                .decode(&[1, 0, 1, 1, 0x80], &DecodeOptions::default())
                .is_err()
        );
        assert!(
            WbmpCodec
                .decode(&[0, 0, 1, 1], &DecodeOptions::default())
                .is_err()
        );
        assert!(
            WbmpCodec
                .decode(&[0, 0, 1, 1, 0x80, 0], &DecodeOptions::default())
                .is_err()
        );
        assert!(
            WbmpCodec
                .decode(
                    &[0, 0, 0x80, 0x80, 0x80, 0x80, 0x80, 0],
                    &DecodeOptions::default()
                )
                .is_err()
        );
    }
}

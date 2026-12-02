use crc32fast::Hasher;
use wv_core::{Error, Image, Result};
use std::borrow::Cow;
use std::time::Duration;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const IHDR: [u8; 4] = *b"IHDR";
const ACTL: [u8; 4] = *b"acTL";

#[derive(Clone, Copy)]
struct Header {
    width: u32,
    height: u32,
}

#[derive(Clone, Copy)]
struct FrameControl {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    delay_numerator: u16,
    delay_denominator: u16,
    dispose: u8,
    blend: u8,
}

enum FrameData<'a> {
    Idat,
    Fdat(Vec<&'a [u8]>),
}

struct Frame<'a> {
    control: FrameControl,
    data: FrameData<'a>,
}

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
}

struct ParsedPng<'a> {
    source: &'a [u8],
    header: Header,
    ihdr: [u8; 13],
    chunks: Vec<Chunk<'a>>,
    idat: Vec<&'a [u8]>,
    frames: Vec<Frame<'a>>,
    animated: bool,
}

pub fn frame_count(input: &[u8]) -> Result<usize> {
    let parsed = ParsedPng::parse(input)?;
    Ok(if parsed.animated {
        parsed.frames.len()
    } else {
        1
    })
}

pub fn frame_delay(input: &[u8], page: usize) -> Result<Option<Duration>> {
    let parsed = ParsedPng::parse(input)?;
    if !parsed.animated {
        return if page == 0 {
            Ok(None)
        } else {
            Err(invalid_page(page, 1))
        };
    }
    let frame = parsed
        .frames
        .get(page)
        .ok_or_else(|| invalid_page(page, parsed.frames.len()))?;
    let denominator = if frame.control.delay_denominator == 0 {
        100
    } else {
        u64::from(frame.control.delay_denominator)
    };
    let nanoseconds =
        (u64::from(frame.control.delay_numerator) * 1_000_000_000).div_ceil(denominator);
    Ok(Some(Duration::from_nanos(nanoseconds)))
}

pub fn decode_frame(input: &[u8], page: usize) -> Result<Image> {
    let parsed = ParsedPng::parse(input)?;
    if !parsed.animated {
        return if page == 0 {
            decode_png(input)
        } else {
            Err(invalid_page(page, 1))
        };
    }
    if page >= parsed.frames.len() {
        return Err(invalid_page(page, parsed.frames.len()));
    }
    render_frame(&parsed, page)
}

fn invalid_page(page: usize, count: usize) -> Error {
    Error::Invalid(format!(
        "APNG frame {} does not exist (frame count: {count})",
        page + 1
    ))
}

impl<'a> ParsedPng<'a> {
    fn parse(source: &'a [u8]) -> Result<Self> {
        if source.get(..8) != Some(PNG_SIGNATURE) {
            return Err(Error::Decode("invalid PNG signature".into()));
        }
        let mut position = 8;
        let mut chunks = Vec::new();
        let mut header = None;
        let mut ihdr = [0_u8; 13];
        let mut idat = Vec::new();
        let mut frames: Vec<Frame<'a>> = Vec::new();
        let mut declared_frames = None;
        let mut animated = false;
        let mut seen_idat = false;
        let mut idat_closed = false;
        let mut seen_iend = false;
        let mut expected_sequence = 0_u32;
        let mut pending_frame = None;
        let mut current_has_data = false;

        while position < source.len() {
            let chunk = read_chunk(source, &mut position)?;
            if chunks.is_empty() && chunk.kind != IHDR {
                return Err(Error::Decode("PNG IHDR must be the first chunk".into()));
            }
            if seen_idat && chunk.kind != *b"IDAT" {
                idat_closed = true;
            }
            match chunk.kind {
                IHDR => {
                    if header.is_some() {
                        return Err(Error::Decode("duplicate PNG IHDR chunk".into()));
                    }
                    let data: &[u8; 13] = chunk
                        .data
                        .try_into()
                        .map_err(|_| Error::Decode("PNG IHDR must contain 13 bytes".into()))?;
                    ihdr.copy_from_slice(data);
                    header = Some(validate_ihdr(data)?);
                }
                ACTL => {
                    if animated {
                        return Err(Error::Decode("duplicate APNG acTL chunk".into()));
                    }
                    if seen_idat {
                        return Err(Error::Decode("APNG acTL chunk must precede IDAT".into()));
                    }
                    let data: &[u8; 8] = chunk
                        .data
                        .try_into()
                        .map_err(|_| Error::Decode("APNG acTL must contain 8 bytes".into()))?;
                    let count = u32::from_be_bytes(data[..4].try_into().unwrap());
                    if count == 0 {
                        return Err(Error::Decode(
                            "APNG acTL frame count must be nonzero".into(),
                        ));
                    }
                    declared_frames = Some(count);
                    animated = true;
                }
                kind if kind == *b"fcTL" => {
                    if !animated {
                        return Err(Error::Decode(
                            "APNG fcTL chunk requires a preceding acTL".into(),
                        ));
                    }
                    if pending_frame.is_some() && !current_has_data {
                        return Err(Error::Decode("APNG frame has no IDAT or fdAT data".into()));
                    }
                    check_sequence(chunk.data, &mut expected_sequence, "fcTL")?;
                    let control = parse_frame_control(chunk.data)?;
                    let dimensions = header
                        .ok_or_else(|| Error::Decode("APNG fcTL precedes PNG IHDR".into()))?;
                    validate_region(dimensions, control, !seen_idat)?;
                    let data = if seen_idat {
                        FrameData::Fdat(Vec::new())
                    } else {
                        if !frames.is_empty() {
                            return Err(Error::Decode(
                                "only the first APNG frame may use IDAT".into(),
                            ));
                        }
                        FrameData::Idat
                    };
                    frames.push(Frame { control, data });
                    pending_frame = Some(frames.len() - 1);
                    current_has_data = false;
                }
                kind if kind == *b"IDAT" => {
                    if idat_closed {
                        return Err(Error::Decode(
                            "PNG IDAT chunks must be consecutive and precede fdAT".into(),
                        ));
                    }
                    seen_idat = true;
                    idat.push(chunk.data);
                    if let Some(index) = pending_frame {
                        if !matches!(frames[index].data, FrameData::Idat) {
                            return Err(Error::Decode(
                                "APNG fdAT frame cannot be followed by IDAT".into(),
                            ));
                        }
                        current_has_data = true;
                    }
                }
                kind if kind == *b"fdAT" => {
                    if !animated || !seen_idat {
                        return Err(Error::Decode(
                            "APNG fdAT requires acTL and a preceding IDAT".into(),
                        ));
                    }
                    check_sequence(chunk.data, &mut expected_sequence, "fdAT")?;
                    let index = pending_frame
                        .ok_or_else(|| Error::Decode("APNG fdAT has no preceding fcTL".into()))?;
                    match &mut frames[index].data {
                        FrameData::Fdat(parts) => parts.push(&chunk.data[4..]),
                        FrameData::Idat => {
                            return Err(Error::Decode(
                                "APNG IDAT frame must end before fdAT begins".into(),
                            ));
                        }
                    }
                    current_has_data = true;
                }
                kind if kind == *b"IEND" => {
                    if !chunk.data.is_empty() {
                        return Err(Error::Decode("PNG IEND must be empty".into()));
                    }
                    if !seen_idat {
                        return Err(Error::Decode("PNG has no IDAT data".into()));
                    }
                    if pending_frame.is_some() && !current_has_data {
                        return Err(Error::Decode("APNG frame has no IDAT or fdAT data".into()));
                    }
                    seen_iend = true;
                    chunks.push(chunk);
                    break;
                }
                _ => {}
            }
            chunks.push(chunk);
        }

        let header = header.ok_or_else(|| Error::Decode("PNG has no IHDR".into()))?;
        if !seen_iend {
            return Err(Error::Decode("PNG has no IEND chunk".into()));
        }
        if position != source.len() {
            return Err(Error::Decode("data follows PNG IEND chunk".into()));
        }
        if let Some(declared) = declared_frames
            && frames.len() != declared as usize
        {
            return Err(Error::Decode(format!(
                "APNG acTL declares {declared} frames but {} fcTL chunks were found",
                frames.len()
            )));
        }
        Ok(Self {
            source,
            header,
            ihdr,
            chunks,
            idat,
            frames,
            animated,
        })
    }
}

fn validate_ihdr(data: &[u8; 13]) -> Result<Header> {
    let width = u32::from_be_bytes(data[..4].try_into().unwrap());
    let height = u32::from_be_bytes(data[4..8].try_into().unwrap());
    if width == 0 || height == 0 {
        return Err(Error::Decode("PNG dimensions must be nonzero".into()));
    }
    let depth = data[8];
    let color = data[9];
    let valid_depth = match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        other => {
            return Err(Error::Unsupported(format!("PNG color type {other}")));
        }
    };
    if !valid_depth {
        return Err(Error::Decode(format!(
            "PNG bit depth {depth} is invalid for color type {color}"
        )));
    }
    if data[10] != 0 {
        return Err(Error::Unsupported(format!(
            "PNG compression method {}",
            data[10]
        )));
    }
    if data[11] != 0 {
        return Err(Error::Unsupported(format!(
            "PNG filter method {}",
            data[11]
        )));
    }
    if data[12] > 1 {
        return Err(Error::Unsupported(format!(
            "PNG interlace method {}",
            data[12]
        )));
    }
    Ok(Header { width, height })
}

fn parse_frame_control(data: &[u8]) -> Result<FrameControl> {
    let data: &[u8; 26] = data
        .try_into()
        .map_err(|_| Error::Decode("APNG fcTL must contain 26 bytes".into()))?;
    let control = FrameControl {
        width: u32::from_be_bytes(data[4..8].try_into().unwrap()),
        height: u32::from_be_bytes(data[8..12].try_into().unwrap()),
        x: u32::from_be_bytes(data[12..16].try_into().unwrap()),
        y: u32::from_be_bytes(data[16..20].try_into().unwrap()),
        delay_numerator: u16::from_be_bytes(data[20..22].try_into().unwrap()),
        delay_denominator: u16::from_be_bytes(data[22..24].try_into().unwrap()),
        dispose: data[24],
        blend: data[25],
    };
    if control.dispose > 2 {
        return Err(Error::Unsupported(format!(
            "APNG dispose_op {}",
            control.dispose
        )));
    }
    if control.blend > 1 {
        return Err(Error::Unsupported(format!(
            "APNG blend_op {}",
            control.blend
        )));
    }
    Ok(control)
}

fn validate_region(header: Header, control: FrameControl, uses_idat: bool) -> Result<()> {
    if control.width == 0 || control.height == 0 {
        return Err(Error::Decode(
            "APNG frame dimensions must be nonzero".into(),
        ));
    }
    let right = control
        .x
        .checked_add(control.width)
        .ok_or_else(|| Error::Decode("APNG frame horizontal bounds overflow".into()))?;
    let bottom = control
        .y
        .checked_add(control.height)
        .ok_or_else(|| Error::Decode("APNG frame vertical bounds overflow".into()))?;
    if right > header.width || bottom > header.height {
        return Err(Error::Decode(format!(
            "APNG frame region ({},{},{}x{}) exceeds {}x{} canvas",
            control.x, control.y, control.width, control.height, header.width, header.height
        )));
    }
    if uses_idat
        && (control.x != 0
            || control.y != 0
            || control.width != header.width
            || control.height != header.height)
    {
        return Err(Error::Decode(
            "APNG IDAT frame must cover the complete canvas at (0,0)".into(),
        ));
    }
    Ok(())
}

fn check_sequence(data: &[u8], expected: &mut u32, kind: &str) -> Result<()> {
    let bytes: &[u8; 4] = data
        .get(..4)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| Error::Decode(format!("APNG {kind} has no sequence number")))?;
    let actual = u32::from_be_bytes(*bytes);
    if actual != *expected {
        return Err(Error::Decode(format!(
            "APNG {kind} sequence number {actual} does not match expected {}",
            *expected
        )));
    }
    *expected = expected
        .checked_add(1)
        .ok_or_else(|| Error::Decode("APNG sequence number overflow".into()))?;
    Ok(())
}

fn read_chunk<'a>(input: &'a [u8], position: &mut usize) -> Result<Chunk<'a>> {
    let start = *position;
    let prefix_end = start
        .checked_add(8)
        .ok_or_else(|| Error::Decode("PNG chunk offset overflow".into()))?;
    if prefix_end > input.len() {
        return Err(Error::Decode("truncated PNG chunk header".into()));
    }
    let length = u32::from_be_bytes(input[start..start + 4].try_into().unwrap()) as usize;
    let end = prefix_end
        .checked_add(length)
        .and_then(|end| end.checked_add(4))
        .ok_or_else(|| Error::Decode("PNG chunk length overflow".into()))?;
    if end > input.len() {
        return Err(Error::Decode("truncated PNG chunk data".into()));
    }
    let kind: [u8; 4] = input[start + 4..prefix_end].try_into().unwrap();
    let data = &input[prefix_end..prefix_end + length];
    let expected = u32::from_be_bytes(input[end - 4..end].try_into().unwrap());
    let mut hasher = Hasher::new();
    hasher.update(&kind);
    hasher.update(data);
    if hasher.finalize() != expected {
        return Err(Error::Decode(format!(
            "PNG {} chunk CRC mismatch",
            String::from_utf8_lossy(&kind)
        )));
    }
    *position = end;
    Ok(Chunk { kind, data })
}

fn render_frame(parsed: &ParsedPng<'_>, target: usize) -> Result<Image> {
    let mut canvas =
        Image::solid(parsed.header.width, parsed.header.height, [0, 0, 0, 0])?.into_rgba();
    for (index, frame) in parsed.frames.iter().enumerate().take(target + 1) {
        let control = frame.control;
        let png = build_frame_png(parsed, frame)?;
        let decoded = decode_png(&png)?;
        if decoded.dimensions() != (control.width, control.height) {
            return Err(Error::Decode(
                "APNG decoded frame dimensions do not match fcTL".into(),
            ));
        }
        let previous = (control.dispose == 2 && index > 0 && index != target)
            .then(|| copy_region(&canvas, parsed.header.width, control));
        blend_region(&mut canvas, parsed.header.width, control, decoded.as_rgba());
        if index == target {
            return Image::new(parsed.header.width, parsed.header.height, canvas);
        }
        match control.dispose {
            0 => {}
            1 => clear_region(&mut canvas, parsed.header.width, control),
            2 if index == 0 => clear_region(&mut canvas, parsed.header.width, control),
            2 => restore_region(
                &mut canvas,
                parsed.header.width,
                control,
                &previous.unwrap(),
            ),
            _ => unreachable!("dispose_op was validated while parsing"),
        }
    }
    Err(Error::Decode(
        "APNG frame rendering did not complete".into(),
    ))
}

fn build_frame_png<'a>(parsed: &'a ParsedPng<'a>, frame: &Frame<'a>) -> Result<Vec<u8>> {
    let parts: &[&[u8]] = match &frame.data {
        FrameData::Idat => &parsed.idat,
        FrameData::Fdat(parts) => parts,
    };
    let compressed = join_parts(parts)?;
    let mut output = Vec::with_capacity(parsed.source.len());
    output.extend_from_slice(PNG_SIGNATURE);
    let mut wrote_idat = false;
    for chunk in &parsed.chunks {
        match chunk.kind {
            IHDR => {
                let mut ihdr = parsed.ihdr;
                ihdr[..4].copy_from_slice(&frame.control.width.to_be_bytes());
                ihdr[4..8].copy_from_slice(&frame.control.height.to_be_bytes());
                write_chunk(&mut output, IHDR, &ihdr)?;
            }
            kind if kind == *b"IDAT" => {
                if !wrote_idat {
                    write_chunk(&mut output, *b"IDAT", &compressed)?;
                    wrote_idat = true;
                }
            }
            ACTL => {}
            kind if kind == *b"fcTL" || kind == *b"fdAT" => {}
            _ => write_chunk(&mut output, chunk.kind, chunk.data)?,
        }
    }
    Ok(output)
}

fn join_parts<'a>(parts: &[&'a [u8]]) -> Result<Cow<'a, [u8]>> {
    if let [part] = parts {
        return Ok(Cow::Borrowed(*part));
    }
    let length = parts.iter().try_fold(0_usize, |length, part| {
        length
            .checked_add(part.len())
            .ok_or_else(|| Error::Decode("APNG compressed data length overflow".into()))
    })?;
    let mut joined = Vec::with_capacity(length);
    for part in parts {
        joined.extend_from_slice(part);
    }
    Ok(Cow::Owned(joined))
}

fn write_chunk(output: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) -> Result<()> {
    let length = u32::try_from(data.len())
        .map_err(|_| Error::Decode("PNG chunk exceeds u32 length".into()))?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(&kind);
    output.extend_from_slice(data);
    let mut hasher = Hasher::new();
    hasher.update(&kind);
    hasher.update(data);
    output.extend_from_slice(&hasher.finalize().to_be_bytes());
    Ok(())
}

fn decode_png(bytes: &[u8]) -> Result<Image> {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| Error::Decode(format!("PNG frame decode: {error}")))?
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    Image::new(width, height, decoded.into_raw())
}

fn blend_region(canvas: &mut [u8], canvas_width: u32, control: FrameControl, source: &[u8]) {
    if control.blend == 0 {
        for row in 0..control.height as usize {
            let source_start = row * control.width as usize * 4;
            let target_start =
                ((control.y as usize + row) * canvas_width as usize + control.x as usize) * 4;
            let length = control.width as usize * 4;
            canvas[target_start..target_start + length]
                .copy_from_slice(&source[source_start..source_start + length]);
        }
        return;
    }
    for row in 0..control.height as usize {
        for column in 0..control.width as usize {
            let source_index = (row * control.width as usize + column) * 4;
            let target_index =
                ((control.y as usize + row) * canvas_width as usize + control.x as usize + column)
                    * 4;
            blend_over(
                &mut canvas[target_index..target_index + 4],
                &source[source_index..source_index + 4],
            );
        }
    }
}

fn blend_over(destination: &mut [u8], source: &[u8]) {
    let source_alpha = u32::from(source[3]);
    let destination_alpha = u32::from(destination[3]);
    let alpha_numerator = source_alpha * 255 + destination_alpha * (255 - source_alpha);
    if alpha_numerator == 0 {
        destination.copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    for channel in 0..3 {
        let numerator = u32::from(source[channel]) * source_alpha * 255
            + u32::from(destination[channel]) * destination_alpha * (255 - source_alpha);
        destination[channel] = ((numerator + alpha_numerator / 2) / alpha_numerator) as u8;
    }
    destination[3] = ((alpha_numerator + 127) / 255) as u8;
}

fn copy_region(canvas: &[u8], canvas_width: u32, control: FrameControl) -> Vec<u8> {
    let mut copy = vec![0_u8; control.width as usize * control.height as usize * 4];
    for row in 0..control.height as usize {
        let start = ((control.y as usize + row) * canvas_width as usize + control.x as usize) * 4;
        let length = control.width as usize * 4;
        copy[row * length..(row + 1) * length].copy_from_slice(&canvas[start..start + length]);
    }
    copy
}

fn clear_region(canvas: &mut [u8], canvas_width: u32, control: FrameControl) {
    for row in 0..control.height as usize {
        let start = ((control.y as usize + row) * canvas_width as usize + control.x as usize) * 4;
        let length = control.width as usize * 4;
        canvas[start..start + length].fill(0);
    }
}

fn restore_region(canvas: &mut [u8], canvas_width: u32, control: FrameControl, previous: &[u8]) {
    for row in 0..control.height as usize {
        let start = ((control.y as usize + row) * canvas_width as usize + control.x as usize) * 4;
        let length = control.width as usize * 4;
        canvas[start..start + length].copy_from_slice(&previous[row * length..(row + 1) * length]);
    }
}

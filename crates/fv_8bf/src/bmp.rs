use crate::{Error, Result};
use std::fs;
use std::path::Path;

const FILE_HEADER: usize = 14;
const INFO_HEADER: usize = 40;
const PIXEL_OFFSET: usize = FILE_HEADER + INFO_HEADER;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BmpImage {
    width: u32,
    height: u32,
    channels: usize,
    pixels: Vec<u8>,
}

impl BmpImage {
    pub fn new(width: u32, height: u32, channels: usize, pixels: Vec<u8>) -> Result<Self> {
        if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(Error::Invalid(
                "BMP dimensions are outside the supported range".into(),
            ));
        }
        if channels != 3 && channels != 4 {
            return Err(Error::Invalid(
                "BMP must have three or four channels".into(),
            ));
        }
        let expected = packed_stride(width, channels)?
            .checked_mul(height as usize)
            .ok_or_else(|| Error::Invalid("BMP storage size overflow".into()))?;
        if pixels.len() != expected {
            return Err(Error::Invalid(format!(
                "BMP storage length is {}, expected {expected}",
                pixels.len()
            )));
        }
        Ok(Self {
            width,
            height,
            channels,
            pixels,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn stride(&self) -> Result<usize> {
        packed_stride(self.width, self.channels)
    }
    /// Create a BmpImage from RGBA pixels, handling row alignment
    pub fn from_rgba(width: u32, height: u32, rgba_pixels: Vec<u8>) -> Result<Self> {
        let channels = 4;
        let packed = packed_stride(width, channels)?;
        let stride = align_stride(packed)?;
        let expected = stride
            .checked_mul(height as usize)
            .ok_or_else(|| Error::Invalid("BMP storage size overflow".into()))?;
        if rgba_pixels.len() != width as usize * height as usize * 4 {
            return Err(Error::Invalid(format!(
                "RGBA buffer has {} bytes, expected {}",
                rgba_pixels.len(),
                width as usize * height as usize * 4
            )));
        }
        let mut pixels = vec![0_u8; expected];
        for y in 0..height as usize {
            let src_start = y * width as usize * 4;
            let dst_start = y * stride;
            pixels[dst_start..dst_start + packed]
                .copy_from_slice(&rgba_pixels[src_start..src_start + packed]);
        }
        Self::new(width, height, channels, pixels)
    }
}

pub fn read_bmp(path: &Path) -> Result<BmpImage> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    decode_bmp(&bytes)
}

pub fn write_bmp(path: &Path, image: &BmpImage) -> Result<()> {
    let bytes = encode_bmp(image)?;
    fs::write(path, bytes).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

pub fn decode_bmp(bytes: &[u8]) -> Result<BmpImage> {
    if bytes.len() < PIXEL_OFFSET || &bytes[..2] != b"BM" {
        return Err(Error::Invalid("not a Windows BMP file".into()));
    }
    let dib_size = read_u32(bytes, 14)? as usize;
    if dib_size < INFO_HEADER || PIXEL_OFFSET > bytes.len() {
        return Err(Error::Invalid("unsupported BMP information header".into()));
    }
    let width = read_i32(bytes, 18)?;
    let height = read_i32(bytes, 22)?;
    if width <= 0 || height == 0 || height == i32::MIN {
        return Err(Error::Invalid("invalid BMP dimensions".into()));
    }
    if read_u16(bytes, 26)? != 1 {
        return Err(Error::Invalid("BMP plane count must be one".into()));
    }
    let bits = read_u16(bytes, 28)?;
    let channels = match bits {
        24 => 3,
        32 => 4,
        _ => return Err(Error::Unsupported(format!("{bits}-bit BMP pixels"))),
    };
    if read_u32(bytes, 30)? != 0 {
        return Err(Error::Unsupported(
            "compressed or bitfield BMP pixels".into(),
        ));
    }
    let data_offset = read_u32(bytes, 10)? as usize;
    if data_offset < FILE_HEADER + dib_size || data_offset > bytes.len() {
        return Err(Error::Invalid("invalid BMP pixel offset".into()));
    }
    let width_u32 = width as u32;
    let height_u32 = height.unsigned_abs();
    let packed = packed_stride(width_u32, channels)?;
    let source_stride = align_stride(packed)?;
    let rows = height_u32 as usize;
    let required = data_offset
        .checked_add(
            source_stride
                .checked_mul(rows)
                .ok_or_else(|| Error::Invalid("BMP storage size overflow".into()))?,
        )
        .ok_or_else(|| Error::Invalid("BMP storage size overflow".into()))?;
    if required > bytes.len() {
        return Err(Error::Invalid("truncated BMP pixel data".into()));
    }
    let mut pixels = vec![0_u8; packed * rows];
    for target_y in 0..rows {
        let source_y = if height > 0 {
            rows - 1 - target_y
        } else {
            target_y
        };
        let source = data_offset + source_y * source_stride;
        let target = target_y * packed;
        pixels[target..target + packed].copy_from_slice(&bytes[source..source + packed]);
    }
    BmpImage::new(width_u32, height_u32, channels, pixels)
}

pub fn encode_bmp(image: &BmpImage) -> Result<Vec<u8>> {
    let packed = image.stride()?;
    let file_stride = align_stride(packed)?;
    let rows = image.height as usize;
    let image_size = file_stride
        .checked_mul(rows)
        .ok_or_else(|| Error::Invalid("BMP storage size overflow".into()))?;
    let file_size = PIXEL_OFFSET
        .checked_add(image_size)
        .ok_or_else(|| Error::Invalid("BMP storage size overflow".into()))?;
    let file_size_u32 = u32::try_from(file_size)
        .map_err(|_| Error::Invalid("BMP exceeds the 32-bit file size limit".into()))?;
    let image_size_u32 = u32::try_from(image_size)
        .map_err(|_| Error::Invalid("BMP exceeds the 32-bit image size limit".into()))?;
    let mut output = vec![0_u8; file_size];
    output[..2].copy_from_slice(b"BM");
    output[2..6].copy_from_slice(&file_size_u32.to_le_bytes());
    output[10..14].copy_from_slice(&(PIXEL_OFFSET as u32).to_le_bytes());
    output[14..18].copy_from_slice(&(INFO_HEADER as u32).to_le_bytes());
    output[18..22].copy_from_slice(&(image.width as i32).to_le_bytes());
    output[22..26].copy_from_slice(&(image.height as i32).to_le_bytes());
    output[26..28].copy_from_slice(&1_u16.to_le_bytes());
    output[28..30].copy_from_slice(&((image.channels * 8) as u16).to_le_bytes());
    output[34..38].copy_from_slice(&image_size_u32.to_le_bytes());
    for source_y in 0..rows {
        let target_y = rows - 1 - source_y;
        let source = source_y * packed;
        let target = PIXEL_OFFSET + target_y * file_stride;
        output[target..target + packed].copy_from_slice(&image.pixels[source..source + packed]);
    }
    Ok(output)
}

fn packed_stride(width: u32, channels: usize) -> Result<usize> {
    (width as usize)
        .checked_mul(channels)
        .ok_or_else(|| Error::Invalid("BMP row size overflow".into()))
}

fn align_stride(packed: usize) -> Result<usize> {
    packed
        .checked_add(3)
        .map(|value| value & !3)
        .ok_or_else(|| Error::Invalid("BMP row alignment overflow".into()))
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16> {
    let value = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| Error::Invalid("truncated BMP header".into()))?;
    Ok(u16::from_le_bytes(
        value.try_into().expect("checked BMP field"),
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| Error::Invalid("truncated BMP header".into()))?;
    Ok(u32::from_le_bytes(
        value.try_into().expect("checked BMP field"),
    ))
}

fn read_i32(bytes: &[u8], offset: usize) -> Result<i32> {
    Ok(read_u32(bytes, offset)? as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp24_round_trip_preserves_bgr_and_padding() {
        let image = BmpImage::new(2, 2, 3, (0_u8..12).collect()).unwrap();
        let encoded = encode_bmp(&image).unwrap();
        assert_eq!(encoded.len(), PIXEL_OFFSET + 16);
        assert_eq!(decode_bmp(&encoded).unwrap(), image);
    }

    #[test]
    fn bmp32_round_trip_preserves_alpha() {
        let image = BmpImage::new(2, 1, 4, vec![1, 2, 3, 4, 250, 251, 252, 0]).unwrap();
        assert_eq!(decode_bmp(&encode_bmp(&image).unwrap()).unwrap(), image);
    }

    #[test]
    fn top_down_bmp_is_normalized() {
        let image = BmpImage::new(1, 2, 3, vec![1, 2, 3, 4, 5, 6]).unwrap();
        let mut encoded = encode_bmp(&image).unwrap();
        encoded[22..26].copy_from_slice(&(-2_i32).to_le_bytes());
        encoded[PIXEL_OFFSET..PIXEL_OFFSET + 3].copy_from_slice(&[1, 2, 3]);
        encoded[PIXEL_OFFSET + 4..PIXEL_OFFSET + 7].copy_from_slice(&[4, 5, 6]);
        assert_eq!(decode_bmp(&encoded).unwrap(), image);
    }

    #[test]
    fn truncated_and_compressed_bmps_are_rejected() {
        let image = BmpImage::new(1, 1, 3, vec![1, 2, 3]).unwrap();
        let encoded = encode_bmp(&image).unwrap();
        assert!(decode_bmp(&encoded[..encoded.len() - 1]).is_err());
        let mut compressed = encoded;
        compressed[30..34].copy_from_slice(&1_u32.to_le_bytes());
        assert!(matches!(
            decode_bmp(&compressed),
            Err(Error::Unsupported(_))
        ));
    }
}

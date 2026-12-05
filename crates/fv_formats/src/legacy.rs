use fv_core::{Error, Image, Result};

#[cfg(windows)]
use fv_plugin_api::{Codec, DecodeOptions, EncodeOptions};

#[repr(C)]
#[derive(Debug, Default)]
#[cfg(windows)]
pub struct LegacyReadInfo {
    reserved_00: [u8; 20],
    allow_alpha: u32,
    width: u32,
    height: u32,
    source_bpp: u32,
    has_alpha: u32,
    reserved_28: u32,
    pages: u32,
}

fn image_to_dib(image: &Image) -> Result<Vec<u8>> {
    if image.width() > i32::MAX as u32 || image.height() > i32::MAX as u32 {
        return Err(Error::Invalid(
            "DIB dimensions exceed the Win32 range".into(),
        ));
    }
    let has_alpha = image.as_rgba().chunks_exact(4).any(|pixel| pixel[3] != 255);
    let bpp = if has_alpha { 32_u16 } else { 24_u16 };
    let bytes_per_pixel = (bpp / 8) as usize;
    let stride = (image.width() as usize)
        .checked_mul(bytes_per_pixel)
        .and_then(|row| row.checked_add(3))
        .map(|row| row / 4 * 4)
        .ok_or_else(|| Error::Invalid("DIB row size overflow".into()))?;
    let pixel_bytes = stride
        .checked_mul(image.height() as usize)
        .ok_or_else(|| Error::Invalid("DIB pixel size overflow".into()))?;
    let mut dib = vec![
        0_u8;
        40_usize
            .checked_add(pixel_bytes)
            .ok_or_else(|| Error::Invalid("DIB allocation overflow".into()))?
    ];
    put_u32(&mut dib, 0, 40);
    put_i32(&mut dib, 4, image.width() as i32);
    put_i32(&mut dib, 8, image.height() as i32);
    put_u16(&mut dib, 12, 1);
    put_u16(&mut dib, 14, bpp);
    put_u32(&mut dib, 20, pixel_bytes as u32);
    let (dpi_x, dpi_y) = image
        .dpi()
        .map(|(x, y)| (dpi_to_ppm(x), dpi_to_ppm(y)))
        .unwrap_or((0, 0));
    put_i32(&mut dib, 24, dpi_x);
    put_i32(&mut dib, 28, dpi_y);
    for output_y in 0..image.height() as usize {
        let source_y = image.height() as usize - 1 - output_y;
        for x in 0..image.width() as usize {
            let source = (source_y * image.width() as usize + x) * 4;
            let target = 40 + output_y * stride + x * bytes_per_pixel;
            dib[target] = image.as_rgba()[source + 2];
            dib[target + 1] = image.as_rgba()[source + 1];
            dib[target + 2] = image.as_rgba()[source];
            if bpp == 32 {
                dib[target + 3] = image.as_rgba()[source + 3];
            }
        }
    }
    Ok(dib)
}

fn image_from_dib(dib: &[u8]) -> Result<Image> {
    if dib.len() < 40 || read_u32(dib, 0)? < 40 {
        return Err(Error::Decode("DIB header is missing or truncated".into()));
    }
    let width = read_i32(dib, 4)?;
    let signed_height = read_i32(dib, 8)?;
    let planes = read_u16(dib, 12)?;
    let bpp = read_u16(dib, 14)?;
    let compression = read_u32(dib, 16)?;
    if width <= 0
        || signed_height == 0
        || planes != 1
        || !matches!(bpp, 24 | 32)
        || compression != 0
    {
        return Err(Error::Unsupported(
            "only uncompressed 24-bit and 32-bit DIBs are supported".into(),
        ));
    }
    let width = width as u32;
    let height = signed_height.unsigned_abs();
    let bytes_per_pixel = (bpp / 8) as usize;
    let stride = (width as usize)
        .checked_mul(bytes_per_pixel)
        .and_then(|row| row.checked_add(3))
        .map(|row| row / 4 * 4)
        .ok_or_else(|| Error::Decode("DIB row size overflow".into()))?;
    let color_count = read_u32(dib, 32)? as usize;
    let data_offset = 40_usize
        .checked_add(
            color_count
                .checked_mul(4)
                .ok_or_else(|| Error::Decode("DIB palette overflow".into()))?,
        )
        .ok_or_else(|| Error::Decode("DIB data offset overflow".into()))?;
    let pixel_bytes = stride
        .checked_mul(height as usize)
        .ok_or_else(|| Error::Decode("DIB pixel size overflow".into()))?;
    let end = data_offset
        .checked_add(pixel_bytes)
        .ok_or_else(|| Error::Decode("DIB size overflow".into()))?;
    if end > dib.len() {
        return Err(Error::Decode("truncated DIB pixels".into()));
    }
    let output_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| Error::Decode("DIB output size overflow".into()))?;
    let mut pixels = vec![0_u8; output_len];
    for output_y in 0..height as usize {
        let source_y = if signed_height > 0 {
            height as usize - 1 - output_y
        } else {
            output_y
        };
        for x in 0..width as usize {
            let source = data_offset + source_y * stride + x * bytes_per_pixel;
            let target = (output_y * width as usize + x) * 4;
            pixels[target] = dib[source + 2];
            pixels[target + 1] = dib[source + 1];
            pixels[target + 2] = dib[source];
            pixels[target + 3] = if bpp == 32 { dib[source + 3] } else { 255 };
        }
    }
    let mut image = Image::new(width, height, pixels)?;
    let dpi_x = ppm_to_dpi(read_i32(dib, 24)?);
    let dpi_y = ppm_to_dpi(read_i32(dib, 28)?);
    image.set_dpi(dpi_x.zip(dpi_y));
    Ok(image)
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_i32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16> {
    let value = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| Error::Decode("truncated DIB field".into()))?;
    Ok(u16::from_le_bytes(value.try_into().expect("two bytes")))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| Error::Decode("truncated DIB field".into()))?;
    Ok(u32::from_le_bytes(value.try_into().expect("four bytes")))
}

fn read_i32(bytes: &[u8], offset: usize) -> Result<i32> {
    read_u32(bytes, offset).map(|value| value as i32)
}

fn dpi_to_ppm(dpi: u32) -> i32 {
    (dpi as f64 / 0.0254).round().clamp(1.0, i32::MAX as f64) as i32
}

fn ppm_to_dpi(ppm: i32) -> Option<u32> {
    (ppm > 0).then_some((ppm as f64 * 0.0254).round().max(1.0) as u32)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::QoiCodec;
    use std::ffi::{OsStr, OsString, c_void};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::Memory::{
        GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };

    #[allow(non_snake_case)]
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Read_QOI_W(
        filename: *const u16,
        _offset: u64,
        error: *mut u16,
        comment: *mut u16,
        info: *mut LegacyReadInfo,
    ) -> *mut c_void {
        unsafe {
            if !comment.is_null() {
                *comment = 0;
            }
            if info.is_null() {
                return std::ptr::null_mut();
            }
            let info = &mut *info;
            info.width = 0;
            info.height = 0;
            info.source_bpp = 0;
            info.has_alpha = 0;
            info.pages = 1;
            match read(filename, info.allow_alpha != 0) {
                Ok((image, source_channels)) => {
                    info.width = image.width();
                    info.height = image.height();
                    info.source_bpp = source_channels as u32 * 8;
                    info.has_alpha = u32::from(source_channels == 4);
                    match image_to_dib(&image) {
                        Ok(dib) => allocate_dib(&dib),
                        Err(message) => fail(error, &message.to_string()),
                    }
                }
                Err(message) => fail(error, &message.to_string()),
            }
        }
    }

    #[allow(non_snake_case)]
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn SaveQOI_W(
        dib: *mut c_void,
        _reserved: u64,
        filename: *const u16,
        _options: *const c_void,
        error: *mut u16,
    ) -> i32 {
        unsafe {
            if dib.is_null() {
                return 0;
            }
            if !error.is_null() {
                *error = 0;
            }
            let pixels = GlobalLock(dib);
            if pixels.is_null() {
                return 0;
            }
            let available = GlobalSize(dib);
            if available < 40 {
                GlobalUnlock(dib);
                return 0;
            }
            let header = std::slice::from_raw_parts(pixels.cast::<u8>(), 40);
            let size = dib_size(header)
                .map_err(|error| error.to_string())
                .and_then(|size| {
                    if size > available {
                        Err("DIB exceeds its GlobalAlloc allocation".to_owned())
                    } else {
                        Ok(size)
                    }
                });
            let result = match size {
                Ok(size) => {
                    let bytes = std::slice::from_raw_parts(pixels.cast::<u8>(), size);
                    image_from_dib(bytes)
                        .map_err(|error| error.to_string())
                        .and_then(|image| {
                            QoiCodec
                                .encode(&image, &EncodeOptions::default())
                                .map_err(|error| error.to_string())
                        })
                        .and_then(|bytes| {
                            let path = wide_path(filename);
                            std::fs::write(&path, bytes).map_err(|error| {
                                format!("Can't open file for writing: {}: {error}", path.display())
                            })
                        })
                }
                Err(message) => Err(message),
            };
            GlobalUnlock(dib);
            match result {
                Ok(()) => 1,
                Err(message) => {
                    if !error.is_null() {
                        write_wide(error, &message);
                    }
                    0
                }
            }
        }
    }

    unsafe fn read(filename: *const u16, allow_alpha: bool) -> Result<(Image, u8)> {
        let path = wide_path(filename);
        let bytes = std::fs::read(&path).map_err(|source| Error::Io { path, source })?;
        if bytes.len() < 14 {
            return Err(Error::Decode("Unknown QOI file".into()));
        }
        let channels = bytes[12];
        let image = QoiCodec.decode(
            &bytes,
            &DecodeOptions {
                page: 0,
                allow_alpha,
                background: [0, 0, 0, 0],
            },
        )?;
        Ok((image, channels))
    }

    unsafe fn allocate_dib(dib: &[u8]) -> *mut c_void {
        unsafe {
            let handle = GlobalAlloc(GMEM_ZEROINIT, dib.len());
            if handle.is_null() {
                return std::ptr::null_mut();
            }
            let target = GlobalLock(handle);
            if target.is_null() {
                GlobalFree(handle);
                return std::ptr::null_mut();
            }
            std::ptr::copy_nonoverlapping(dib.as_ptr(), target.cast::<u8>(), dib.len());
            GlobalUnlock(handle);
            handle
        }
    }

    unsafe fn fail(error: *mut u16, message: &str) -> *mut c_void {
        if !error.is_null() {
            write_wide(error, message);
        }
        std::ptr::null_mut()
    }

    fn dib_size(header: &[u8]) -> Result<usize> {
        let width = read_i32(header, 4)?.unsigned_abs() as usize;
        let height = read_i32(header, 8)?.unsigned_abs() as usize;
        let bpp = read_u16(header, 14)? as usize;
        let colors = read_u32(header, 32)? as usize;
        let stride = width
            .checked_mul(bpp / 8)
            .and_then(|row| row.checked_add(3))
            .map(|row| row / 4 * 4)
            .ok_or_else(|| Error::Decode("DIB row size overflow".into()))?;
        let palette_bytes = colors
            .checked_mul(4)
            .ok_or_else(|| Error::Decode("DIB palette size overflow".into()))?;
        stride
            .checked_mul(height)
            .and_then(|size| size.checked_add(40))
            .and_then(|size| size.checked_add(palette_bytes))
            .ok_or_else(|| Error::Decode("DIB size overflow".into()))
    }

    fn wide_path(pointer: *const u16) -> PathBuf {
        let mut length = 0;
        unsafe {
            while *pointer.add(length) != 0 {
                length += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
                pointer, length,
            )))
        }
    }

    fn write_wide(pointer: *mut u16, message: &str) {
        let wide: Vec<u16> = OsStr::new(message).encode_wide().chain(Some(0)).collect();
        unsafe {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), pointer, wide.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_round_trip_preserves_bottom_up_bgr_rows() {
        let source = Image::new(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
        let dib = image_to_dib(&source).unwrap();
        assert_eq!(dib.len(), 48);
        assert_eq!(&dib[40..46], &[3, 2, 1, 6, 5, 4]);
        assert_eq!(image_from_dib(&dib).unwrap(), source);
    }

    #[test]
    fn dib_round_trip_preserves_alpha() {
        let source = Image::new(1, 1, vec![10, 20, 30, 40]).unwrap();
        let dib = image_to_dib(&source).unwrap();
        assert_eq!(&dib[14..16], &32_u16.to_le_bytes());
        assert_eq!(&dib[40..44], &[30, 20, 10, 40]);
        assert_eq!(image_from_dib(&dib).unwrap(), source);
    }

    #[test]
    fn negative_dib_height_means_top_down_rows() {
        let source = Image::new(1, 1, vec![1, 2, 3, 255]).unwrap();
        let mut dib = image_to_dib(&source).unwrap();
        put_i32(&mut dib, 8, -1);
        dib[40..44].copy_from_slice(&[3, 2, 1, 0]);
        assert_eq!(image_from_dib(&dib).unwrap(), source);
    }

    #[test]
    fn malformed_dib_is_rejected() {
        assert!(image_from_dib(&[]).is_err());
        let source = Image::solid(1, 1, [0, 0, 0, 255]).unwrap();
        let mut dib = image_to_dib(&source).unwrap();
        put_u16(&mut dib, 14, 16);
        assert!(image_from_dib(&dib).is_err());
        put_u16(&mut dib, 14, 24);
        dib.truncate(41);
        assert!(image_from_dib(&dib).is_err());
    }
}

use wv_core::{Error, Image, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeOptions {
    pub page: u32,
    pub allow_alpha: bool,
    pub background: [u8; 4],
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self {
            page: 0,
            allow_alpha: true,
            background: [0, 0, 0, 0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeOptions {
    pub lossless: bool,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        Self { lossless: true }
    }
}

pub trait Codec: Send + Sync {
    fn name(&self) -> &'static str;
    fn formats(&self) -> &'static str;

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image>;

    fn encode(&self, _image: &Image, _options: &EncodeOptions) -> Result<Vec<u8>> {
        Err(Error::Unsupported(format!("{} encoding", self.name())))
    }
}

/// Writes the two unbounded C strings used by IrfanView's legacy plugin ABI (compatible with WingoView).
///
/// # Safety
/// Both pointers must be valid, aligned, non-null, and point to writable buffers
/// large enough for the corresponding NUL-terminated string. The legacy ABI has
/// no buffer-length parameters, so callers must provide the original capacities.
pub unsafe fn write_legacy_info(
    version: *mut std::ffi::c_char,
    formats: *mut std::ffi::c_char,
    version_bytes: &[u8],
    format_bytes: &[u8],
) {
    debug_assert_eq!(version_bytes.last(), Some(&0));
    debug_assert_eq!(format_bytes.last(), Some(&0));
    unsafe {
        std::ptr::copy_nonoverlapping(version_bytes.as_ptr(), version.cast(), version_bytes.len());
        std::ptr::copy_nonoverlapping(format_bytes.as_ptr(), formats.cast(), format_bytes.len());
    }
}

#[macro_export]
macro_rules! export_get_plugin_info {
    ($formats:literal) => {
        #[allow(non_snake_case)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn GetPlugInInfo(
            version: *mut std::ffi::c_char,
            formats: *mut std::ffi::c_char,
        ) -> i32 {
            unsafe {
                $crate::write_legacy_info(
                    version,
                    formats,
                    b"4.76\0",
                    concat!($formats, "\0").as_bytes(),
                );
            }
            0
        }
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn legacy_info_has_wingoview_version() {
        let mut version = [1_i8; 16];
        let mut formats = [2_i8; 32];
        unsafe {
            super::write_legacy_info(
                version.as_mut_ptr(),
                formats.as_mut_ptr(),
                b"4.76\0",
                b"QOI\0",
            );
        }
        assert_eq!(&version[..5], b"4.76\0".map(|byte| byte as i8));
        assert_eq!(&formats[..4], b"QOI\0".map(|byte| byte as i8));
    }
}

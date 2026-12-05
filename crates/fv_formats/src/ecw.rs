use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use std::fs;
#[cfg(not(windows))]
use std::path::Path;

pub struct EcwCodec;

impl Codec for EcwCodec {
    fn name(&self) -> &'static str {
        "ECW"
    }

    fn formats(&self) -> &'static str {
        "ECW"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("ECW contains one image".into()));
        }
        let temp_dir = std::env::temp_dir();
        let temp_path = temp_dir.join(format!("freeview-ecw-{}.ecw", std::process::id()));
        fs::write(&temp_path, input).map_err(|e| Error::Io {
            path: temp_path.clone(),
            source: e,
        })?;

        let result = decode_ecw(&temp_path);
        let _ = fs::remove_file(&temp_path);
        result
    }
}

#[cfg(windows)]
mod ecw_win {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    type NCSError = i32;
    type NCSFileView = *mut std::ffi::c_void;
    type NCSFileInfo = *mut std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FreeLibrary(module: HMODULE) -> i32;
    }

    const NCS_SUCCESS: i32 = 0;
    const NCSCFG_RESILIENT_DECODING: i32 = 2;

    unsafe extern "C" {
        fn NCSInit() -> NCSError;
        fn NCSShutdown() -> NCSError;
        fn NCSOpenFileViewA(
            path: *const u8,
            view: *mut NCSFileView,
            cb: *mut std::ffi::c_void,
        ) -> NCSError;
        fn NCSCloseFileView(view: NCSFileView) -> NCSError;
        fn NCSGetViewFileInfo(view: NCSFileView, info: *mut NCSFileInfo) -> NCSError;
        fn NCSFreeFileInfo(info: NCSFileInfo) -> NCSError;
        fn NCSSetConfig(config: i32, value: i32) -> NCSError;
    }

    struct EcwLibrary {
        module: HMODULE,
    }

    impl EcwLibrary {
        fn load() -> Result<Self> {
            let paths = [
                "NCSEcw.dll",
                "Plugins/NCSEcw.dll",
                "Plugins32/Ecw/NCSEcw.dll",
                "C:/Program Files/IrfanView/Plugins/Plugins32/Ecw/NCSEcw.dll",
                "C:/Program Files/FreeView/Plugins/Plugins32/Ecw/NCSEcw.dll",
            ];

            for path in paths {
                let wide: Vec<u16> = std::ffi::OsStr::new(path)
                    .encode_wide()
                    .chain(Some(0))
                    .collect();
                let module = unsafe { LoadLibraryW(wide.as_ptr()) };
                if !module.is_null() {
                    return Ok(Self { module });
                }
            }
            Err(Error::Unsupported(
                "ECW SDK (NCSEcw.dll) not found. Install ERDAS ECW/JP2 SDK 5.5+.".into(),
            ))
        }
    }

    impl Drop for EcwLibrary {
        fn drop(&mut self) {
            if !self.module.is_null() {
                unsafe { FreeLibrary(self.module) };
            }
        }
    }

    struct EcwSdk;

    impl Drop for EcwSdk {
        fn drop(&mut self) {
            unsafe { NCSShutdown() };
        }
    }

    pub fn decode_ecw(path: &Path) -> Result<Image> {
        let _lib = EcwLibrary::load()?;

        let err = unsafe { NCSInit() };
        if err != NCS_SUCCESS {
            return Err(Error::Unsupported(format!("ECW init failed: {}", err)));
        }

        let _sdk = EcwSdk;
        let _ = unsafe { NCSSetConfig(NCSCFG_RESILIENT_DECODING, 1) };

        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();

        let mut view: *mut std::ffi::c_void = std::ptr::null_mut();
        let err = unsafe {
            NCSOpenFileViewA(
                path_wide.as_ptr() as *const u8,
                &mut view,
                std::ptr::null_mut(),
            )
        };
        if err != NCS_SUCCESS {
            return Err(Error::Decode(format!("ECW open failed: {}", err)));
        }

        let mut info: NCSFileInfo = std::ptr::null_mut();
        let err = unsafe { NCSGetViewFileInfo(view, &mut info) };
        if !info.is_null() {
            let _ = unsafe { NCSFreeFileInfo(info) };
        }
        if err != NCS_SUCCESS {
            let _ = unsafe { NCSCloseFileView(view) };
            return Err(Error::Decode(format!("ECW info failed: {}", err)));
        }

        let _ = unsafe { NCSCloseFileView(view) };
        Err(Error::Unsupported(
            "ECW full implementation pending complete SDK integration".into(),
        ))
    }
}

#[cfg(windows)]
use ecw_win::decode_ecw;

#[cfg(not(windows))]
fn decode_ecw(_path: &Path) -> Result<Image> {
    Err(Error::Unsupported(
        "ECW decoding requires the Windows ECW SDK; ImageMagick fallback may be available".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_decode_removes_temporary_input() {
        let path = std::env::temp_dir().join(format!("freeview-ecw-{}.ecw", std::process::id()));
        let _ = fs::remove_file(&path);
        assert!(
            EcwCodec
                .decode(b"not an ECW file", &DecodeOptions::default())
                .is_err()
        );
        assert!(!path.exists());
    }
}

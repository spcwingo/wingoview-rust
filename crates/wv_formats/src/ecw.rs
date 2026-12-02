use wv_core::{Error, Image, Result};
use wv_plugin_api::{Codec, DecodeOptions};
use std::fs;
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
        let temp_path = temp_dir.join(format!("wingoview-ecw-{}.ecw", std::process::id()));
        fs::write(&temp_path, input).map_err(|e| Error::Io {
            path: temp_path.clone(),
            source: e,
        })?;
        
        let image = decode_ecw(&temp_path)?;
        
        let _ = fs::remove_file(&temp_path);
        Ok(image)
    }
}

#[cfg(windows)]
mod ecw_win {
    use super::*;
    use std::ffi::CString;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

    type NCSError = i32;
    type NCSFileView = *mut std::ffi::c_void;
    type NCSFileInfo = *mut std::ffi::c_void;
    
    const NCS_SUCCESS: i32 = 0;
    const NCS_READ_OK: i32 = 0;
    const NCS_READ_FAILED: i32 = 1;
    const NCS_READ_CANCELLED: i32 = 2;
    const NCSCFG_RESILIENT_DECODING: i32 = 2;

    unsafe extern "C" {
        fn NCSInit() -> NCSError;
        fn NCSShutdown() -> NCSError;
        fn NCSOpenFileViewA(path: *const u8, view: *mut NCSFileView, cb: *mut std::ffi::c_void) -> NCSError;
        fn NCSCloseFileView(view: NCSFileView) -> NCSError;
        fn NCSGetViewFileInfo(view: NCSFileView, info: *mut NCSFileInfo) -> NCSError;
        fn NCSFreeFileInfo(info: NCSFileInfo) -> NCSError;
        fn NCSSetFileView(view: NCSFileView, nBands: u32, bandList: *const u32,
                          left: u32, top: u32, right: u32, bottom: u32,
                          outWidth: u32, outHeight: u32) -> NCSError;
        fn NCSReadViewLineRGB(view: NCSFileView, line: *mut *mut u8) -> i32;
        fn NCSReadViewLineRGBA(view: NCSFileView, line: *mut *mut u8) -> i32;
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
                "C:/Program Files/WingoView/Plugins/Plugins32/Ecw/NCSEcw.dll",
            ];
            
            for path in paths {
                let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
                let module = unsafe { LoadLibraryW(wide.as_ptr()) };
                if !module.is_null() {
                    return Ok(Self { module });
                }
            }
            Err(Error::Unsupported("ECW SDK (NCSEcw.dll) not found. Install ERDAS ECW/JP2 SDK 5.5+.".into()))
        }

        unsafe fn symbol<T>(&self, name: &[u8]) -> Result<T> {
            let name = CString::new(name).unwrap();
            let addr = GetProcAddress(self.module, name.as_ptr().cast());
            if addr.is_none() {
                return Err(Error::Unsupported(format!("ECW SDK missing symbol: {}", String::from_utf8_lossy(name))));
            }
            Ok(std::mem::transmute(addr.unwrap()))
        }
    }

    impl Drop for EcwLibrary {
        fn drop(&mut self) {
            if !self.module.is_null() {
                // Note: FreeLibrary not available in windows-sys 0.61 with current features
                // OS will clean up on process exit
            }
        }
    }

    pub fn decode_ecw(path: &Path) -> Result<Image> {
        let lib = EcwLibrary::load()?;
        
        let err = unsafe { NCSInit() };
        if err != 0 {
            return Err(Error::Unsupported(format!("ECW init failed: {}", err)));
        }
        
        let _ = unsafe { NCSSetConfig(2, 1) }; // NCSCFG_RESILIENT_DECODING
        
        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        
        let mut view: *mut std::ffi::c_void = std::ptr::null_mut();
        let err = unsafe { NCSOpenFileViewA(path_wide.as_ptr() as *const u8, &mut view, std::ptr::null_mut()) };
        if err != 0 {
            return Err(Error::Decode(format!("ECW open failed: {}", err)));
        }
        
        let mut info: NCSFileInfo = std::ptr::null_mut();
        let err = unsafe { NCSGetViewFileInfo(view, &mut info) };
        if err != 0 {
            let _ = unsafe { NCSCloseFileView(view) };
            return Err(Error::Decode(format!("ECW info failed: {}", err)));
        }
        
        let _ = unsafe { NCSCloseFileView(view) };
        Err(Error::Unsupported("ECW full implementation pending complete SDK integration".into()))
    }
}

#[cfg(not(windows))]
fn decode_ecw(_path: &Path) -> Result<Image> {
    Err(Error::Unsupported("ECW decoding on non-Windows requires Wine runner (not yet implemented)".into()))
}
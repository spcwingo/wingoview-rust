use wv_core::{Error, Image, Result};
use wv_plugin_api::{Codec, DecodeOptions};
use std::fs;
use std::path::Path;

pub struct MrsidCodec;

impl Codec for MrsidCodec {
    fn name(&self) -> &'static str {
        "MrSID"
    }

    fn formats(&self) -> &'static str {
        "SID"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("MrSID contains one image".into()));
        }
        let temp_dir = std::env::temp_dir();
        let temp_path = temp_dir.join(format!("wingoview-mrsid-{}.sid", std::process::id()));
        fs::write(&temp_path, input).map_err(|e| Error::Io {
            path: temp_path.clone(),
            source: e,
        })?;
        
        let image = decode_mrsid(&temp_path)?;
        
        let _ = fs::remove_file(&temp_path);
        Ok(image)
    }
}

#[cfg(windows)]
mod mrsid_win {
    use super::*;
    use std::ffi::CString;
    use std::path::Path;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    use windows_sys::Win32::System::LibraryLoader::FreeLibrary;

    type LT_STATUS = i32;
    type LTICImageH = *mut std::ffi::c_void;
    
    const LT_STS_OK: i32 = 0;
    
    const LTI_COLORSPACE_RGB: u32 = 0x000301;
    const LTI_COLORSPACE_RGBA: u32 = 0x010301;
    const LTI_COLORSPACE_GRAYSCALE: u32 = 0x000101;
    const LTI_COLORSPACE_MULTISPECTRAL: u32 = 0x00FF01;

    const LTI_DATATYPE_UINT8: u32 = 1;
    const LTI_DATATYPE_UINT16: u32 = 3;
    const LTI_DATATYPE_FLOAT32: u32 = 7;

    unsafe extern "C" {
        fn ltic_openMrSIDImageFile(image: *mut LTICImageH, path: *const u16) -> i32;
        fn ltic_closeImage(image: LTICImageH) -> i32;
        fn ltic_getWidth(image: LTICImageH) -> u32;
        fn ltic_getHeight(image: LTICImageH) -> u32;
        fn ltic_getNumBands(image: LTICImageH) -> u16;
        fn ltic_getColorSpace(image: LTICImageH) -> u32;
        fn ltic_getDataType(image: LTICImageH) -> u32;
        fn ltic_decode(
            image: LTICImageH,
            xUpperLeft: f64,
            yUpperLeft: f64,
            xSize: u32,
            ySize: u32,
            magnification: f64,
            bandBuffers: *mut *mut std::ffi::c_void,
        ) -> i32;
        fn ltic_getDataTypeSize(dataType: u32) -> u32;
    }

    struct MrsidLibrary {
        module: HMODULE,
    }

    impl MrsidLibrary {
        fn load() -> Result<Self> {
            let paths = [
                "lti_dsdk_cdll_9.5.dll",
                "Plugins/MrSID/lti_dsdk_cdll_9.5.dll",
                "C:/Program Files/IrfanView/Plugins/MrSID/lti_dsdk_cdll_9.5.dll",
                "C:/Program Files/WingoView/Plugins/MrSID/lti_dsdk_cdll_9.5.dll",
            ];
            
            for path in paths {
                let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
                let module = unsafe { LoadLibraryW(wide.as_ptr()) };
                if !module.is_null() {
                    return Ok(Self { module });
                }
            }
            Err(Error::Unsupported("MrSID SDK (lti_dsdk_cdll_9.5.dll) not found. Install LizardTech MrSID Decode SDK 9.5.".into()))
        }

        unsafe fn symbol<T>(&self, name: &[u8]) -> Result<T> {
            let name = CString::new(name).unwrap();
            let addr = GetProcAddress(self.module, name.as_ptr().cast());
            if addr.is_none() {
                return Err(Error::Unsupported(format!("MrSID SDK missing symbol: {}", String::from_utf8_lossy(name))));
            }
            Ok(std::mem::transmute(addr.unwrap()))
        }
    }

    impl Drop for MrsidLibrary {
        fn drop(&mut self) {
            if !self.module.is_null() {
                unsafe { FreeLibrary(self.module) };
            }
        }
    }

    pub fn decode_mrsid(path: &Path) -> Result<Image> {
        let lib = MrsidLibrary::load()?;
        
        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        
        let mut image: LTICImageH = std::ptr::null_mut();
        let sts = unsafe { ltic_openMrSIDImageFile(&mut image, path_wide.as_ptr()) };
        if sts != 0 {
            return Err(Error::Decode(format!("MrSID open failed: {}", sts)));
        }
        
        let width = unsafe { ltic_getWidth(image) } as usize;
        let height = unsafe { ltic_getHeight(image) } as usize;
        let bands = unsafe { ltic_getNumBands(image) } as usize;
        
        let data_type = unsafe { ltic_getDataType(image) };
        let elem_size = unsafe { ltic_getDataTypeSize(data_type) } as usize;
        
        let mut band_buffers = Vec::with_capacity(4);
        for _ in 0..bands {
            let layout = std::alloc::Layout::from_size_align(
                (width * height * std::mem::size_of::<u16>()).unwrap(), 16
            ).unwrap();
            let buf = unsafe { std::alloc::alloc(layout) };
            band_buffers.push(buf);
        }
        
        let mut band_ptrs: Vec<*mut std::ffi::c_void> = band_buffers.iter().map(|b| *b as *mut std::ffi::c_void).collect();
        
        let sts = unsafe { 
            ltic_decode(image, 0.0, 0.0, width as u32, height as u32, 1.0, band_ptrs.as_mut_ptr())
        };
        if sts != 0 {
            for buf in &band_buffers {
                let layout = std::alloc::Layout::from_size_align(
                    (width * height * std::mem::size_of::<u16>()).unwrap(), 16
                ).unwrap();
                unsafe { std::alloc::dealloc(*buf, layout) };
            }
            unsafe { ltic_closeImage(image) };
            return Err(Error::Decode(format!("MrSID decode failed: {}", sts)));
        }
        
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        
        let color_space = unsafe { ltic_getColorSpace(image) };
        
        for y in 0..height {
            for x in 0..width {
                let idx = (y * width + x) as usize;
                if bands >= 3 {
                    let r = unsafe { *band_buffers[0].add(idx) as u16 };
                    let g = unsafe { *band_buffers[1].add(idx) as u16 };
                    let b = unsafe { *band_buffers[2].add(idx) as u16 };
                    let a = if bands >= 4 { unsafe { *band_buffers[3].add(idx) as u16 } } else { 65535 };
                    pixels.push((r >> 8) as u8);
                    pixels.push((g >> 8) as u8);
                    pixels.push((b >> 8) as u8);
                    pixels.push((a >> 8) as u8);
                } else if bands == 1 {
                    let v = unsafe { *band_buffers[0].add(idx) as u16 };
                    let v8 = (v >> 8) as u8;
                    pixels.extend_from_slice(&[v8, v8, v8, 255]);
                }
            }
            
            for buf in &band_buffers {
                let layout = std::alloc::Layout::from_size_align(
                    (width * height * std::mem::size_of::<u16>()).unwrap(), 16
                ).unwrap();
                unsafe { std::alloc::dealloc(*buf, layout) };
            }
            unsafe { ltic_closeImage(image) };
            
            return Ok(Image::new(width as u32, height as u32, pixels)?);
        }
    }
}

#[cfg(not(windows))]
fn decode_mrsid(_path: &Path) -> Result<Image> {
    Err(Error::Unsupported("MrSID decoding on non-Windows requires Wine runner (not yet implemented)".into()))
}
use crate::bmp::{read_bmp, write_bmp};
use crate::{Error, Result};
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

type Handle = *mut c_void;
type SetImage = unsafe extern "C" fn(i32, i32, i32, *mut c_void, i32, *mut c_void, i32) -> i32;
type SetImageOrientation = unsafe extern "C" fn(i32) -> i32;
type SetProgress = unsafe extern "C" fn(Option<extern "C" fn(u32, u32)>) -> i32;
type SetColorPicker = unsafe extern "C" fn(Option<extern "C" fn(*mut u32) -> bool>) -> i32;
type PlugInLoad = unsafe extern "C" fn(*const u16) -> i32;
type PlugInExecute = unsafe extern "C" fn(Handle) -> i32;
type ReleaseImages = unsafe extern "C" fn() -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(path: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: Handle) -> i32;
    fn GetLastError() -> u32;
    fn GetCurrentDirectoryW(length: u32, buffer: *mut u16) -> u32;
    fn SetCurrentDirectoryW(path: *const u16) -> i32;
}

#[repr(C)]
struct ChooseColor {
    struct_size: u32,
    owner: Handle,
    instance: Handle,
    rgb_result: u32,
    custom_colors: *mut u32,
    flags: u32,
    custom_data: isize,
    hook: Handle,
    template_name: *const u16,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn ChooseColorW(dialog: *mut ChooseColor) -> i32;
}

struct Module(Handle);

impl Module {
    fn load(path: &Path) -> Result<Self> {
        let path = wide(path.as_os_str())?;
        let module = unsafe { LoadLibraryW(path.as_ptr()) };
        if module.is_null() {
            return Err(Error::Host {
                operation: "LoadLibraryW",
                code: unsafe { GetLastError() } as i32,
            });
        }
        Ok(Self(module))
    }

    unsafe fn symbol<T: Copy>(&self, name: &'static [u8], operation: &'static str) -> Result<T> {
        let address = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        if address.is_null() {
            return Err(Error::Host {
                operation,
                code: unsafe { GetLastError() } as i32,
            });
        }
        assert_eq!(size_of::<T>(), size_of::<*mut c_void>());
        Ok(unsafe { std::mem::transmute_copy(&address) })
    }

    unsafe fn optional_symbol<T: Copy>(&self, name: &'static [u8]) -> Result<Option<T>> {
        let address = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        if address.is_null() {
            return Ok(None);
        }
        assert_eq!(size_of::<T>(), size_of::<*mut c_void>());
        Ok(Some(unsafe { std::mem::transmute_copy(&address) }))
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

struct PspiHost {
    _module: Module,
    set_image: SetImage,
    plug_in_load: PlugInLoad,
    plug_in_execute: PlugInExecute,
    release_images: ReleaseImages,
}

impl PspiHost {
    fn load(path: &Path) -> Result<Self> {
        let module = Module::load(path)?;
        let set_image = unsafe { module.symbol(b"pspiSetImage\0", "pspiSetImage")? };
        let plug_in_load = unsafe { module.symbol(b"pspiPlugInLoad\0", "pspiPlugInLoad")? };
        let plug_in_execute =
            unsafe { module.symbol(b"pspiPlugInExecute\0", "pspiPlugInExecute")? };
        let release_images =
            unsafe { module.symbol(b"pspiReleaseAllImages\0", "pspiReleaseAllImages")? };
        let host = Self {
            _module: module,
            set_image,
            plug_in_load,
            plug_in_execute,
            release_images,
        };
        if let Some(set_orientation) = unsafe {
            host._module
                .optional_symbol::<SetImageOrientation>(b"pspiSetImageOrientation\0")?
        } {
            check("pspiSetImageOrientation", unsafe { set_orientation(0) })?;
        }
        if let Some(set_progress) = unsafe {
            host._module
                .optional_symbol::<SetProgress>(b"pspiSetProgressCallBack\0")?
        } {
            check("pspiSetProgressCallBack", unsafe {
                set_progress(Some(progress))
            })?;
        }
        if let Some(set_color_picker) = unsafe {
            host._module
                .optional_symbol::<SetColorPicker>(b"pspiSetColorPickerCallBack\0")?
        } {
            check("pspiSetColorPickerCallBack", unsafe {
                set_color_picker(Some(color_picker))
            })?;
        }
        Ok(host)
    }

    fn load_filter(&self, filter: &Path) -> Result<()> {
        let filter = wide(filter.as_os_str())?;
        check("pspiPlugInLoad", unsafe {
            (self.plug_in_load)(filter.as_ptr())
        })
    }

    fn set_image(&self, image: &mut crate::BmpImage) -> Result<()> {
        let stride = i32::try_from(image.stride()?)
            .map_err(|_| Error::Invalid("BMP stride exceeds the host limit".into()))?;
        let image_type = if image.channels() == 4 { 1 } else { 0 };
        check("pspiSetImage", unsafe {
            (self.set_image)(
                image_type,
                image.width() as i32,
                image.height() as i32,
                image.pixels_mut().as_mut_ptr().cast(),
                stride,
                std::ptr::null_mut(),
                0,
            )
        })
    }

    fn execute(&self) -> Result<()> {
        check("pspiPlugInExecute", unsafe {
            (self.plug_in_execute)(std::ptr::null_mut())
        })
    }
}

impl Drop for PspiHost {
    fn drop(&mut self) {
        unsafe {
            (self.release_images)();
        }
    }
}

struct CurrentDirectory {
    original: Vec<u16>,
}

impl CurrentDirectory {
    fn change(path: &Path) -> Result<Self> {
        let length = unsafe { GetCurrentDirectoryW(0, std::ptr::null_mut()) };
        if length == 0 {
            return Err(last_error("GetCurrentDirectoryW"));
        }
        let mut original = vec![0_u16; length as usize];
        if unsafe { GetCurrentDirectoryW(length, original.as_mut_ptr()) } == 0 {
            return Err(last_error("GetCurrentDirectoryW"));
        }
        let path = wide(path.as_os_str())?;
        if unsafe { SetCurrentDirectoryW(path.as_ptr()) } == 0 {
            return Err(last_error("SetCurrentDirectoryW"));
        }
        Ok(Self { original })
    }
}

impl Drop for CurrentDirectory {
    fn drop(&mut self) {
        unsafe {
            SetCurrentDirectoryW(self.original.as_ptr());
        }
    }
}

pub(crate) fn apply_filter(host: &Path, filter: &Path, input: &Path, output: &Path) -> Result<()> {
    let host = canonicalize(host)?;
    let filter = canonicalize(filter)?;
    let input = canonicalize(input)?;
    let output = std::path::absolute(output).map_err(|source| Error::Io {
        path: output.to_owned(),
        source,
    })?;
    let mut image = read_bmp(&input)?;
    let directory = filter.parent().map(CurrentDirectory::change).transpose()?;
    let host = PspiHost::load(&host)?;
    host.load_filter(&filter)?;
    host.set_image(&mut image)?;
    host.execute()?;
    drop(host);
    drop(directory);
    write_bmp(&output, &image)
}

fn canonicalize(path: &Path) -> Result<PathBuf> {
    std::fs::canonicalize(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

fn check(operation: &'static str, code: i32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else if operation == "pspiPlugInExecute" && code == 5 {
        Err(Error::Cancelled)
    } else {
        Err(Error::Host { operation, code })
    }
}

fn last_error(operation: &'static str) -> Error {
    Error::Host {
        operation,
        code: unsafe { GetLastError() } as i32,
    }
}

fn wide(value: &OsStr) -> Result<Vec<u16>> {
    let mut wide = value.encode_wide().collect::<Vec<_>>();
    if wide.contains(&0) {
        return Err(Error::Invalid(
            "Windows path contains an interior NUL".into(),
        ));
    }
    wide.push(0);
    Ok(wide)
}

extern "C" fn progress(done: u32, total: u32) {
    if total != 0 {
        eprint!("\r8BF progress: {}%", done.saturating_mul(100) / total);
        if done == total {
            eprintln!();
        }
    }
}

extern "C" fn color_picker(color: *mut u32) -> bool {
    if color.is_null() {
        return false;
    }
    let initial = unsafe { *color };
    let mut custom_colors = [0_u32; 16];
    let mut dialog = ChooseColor {
        struct_size: size_of::<ChooseColor>() as u32,
        owner: std::ptr::null_mut(),
        instance: std::ptr::null_mut(),
        rgb_result: swap_red_blue(initial),
        custom_colors: custom_colors.as_mut_ptr(),
        flags: 3,
        custom_data: 0,
        hook: std::ptr::null_mut(),
        template_name: std::ptr::null(),
    };
    if unsafe { ChooseColorW(&mut dialog) } == 0 {
        return false;
    }
    unsafe {
        *color = swap_red_blue(dialog.rgb_result);
    }
    true
}

fn swap_red_blue(color: u32) -> u32 {
    (color & 0xff00_0000) | ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}

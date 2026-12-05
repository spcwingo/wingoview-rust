use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use libloading::Library;
use std::ffi::{CStr, c_char, c_void};

pub struct CamRawCodec;

impl Codec for CamRawCodec {
    fn name(&self) -> &'static str {
        "Camera RAW"
    }

    fn formats(&self) -> &'static str {
        "DNG CR2 CR3 CRW NEF NRW ARW SRF SR2 ORF RW2 RAF PEF MRW ERF KDC DCS MEF SRW ARI IIQ 3FR MOS"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("camera RAW contains one image".into()));
        }
        decode_raw(input)
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!(
    "DNG CR2 CR3 CRW NEF NRW ARW SRF SR2 ORF RW2 RAF PEF MRW ERF KDC DCS MEF SRW ARI IIQ 3FR MOS"
);

type Init = unsafe extern "C" fn(u32) -> *mut c_void;
type OpenBuffer = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> i32;
type Process = unsafe extern "C" fn(*mut c_void) -> i32;
type MakeImage = unsafe extern "C" fn(*mut c_void, *mut i32) -> *mut ProcessedImage;
type ClearImage = unsafe extern "C" fn(*mut ProcessedImage);
type Close = unsafe extern "C" fn(*mut c_void);
type StrError = unsafe extern "C" fn(i32) -> *const c_char;
type SetNumThreads = unsafe extern "C" fn(i32);

#[repr(C)]
struct ProcessedImage {
    kind: u32,
    height: u16,
    width: u16,
    colors: u16,
    bits: u16,
    data_size: u32,
}

struct Api {
    init: Init,
    open_buffer: OpenBuffer,
    unpack: Process,
    process: Process,
    make_image: MakeImage,
    clear_image: ClearImage,
    close: Close,
    strerror: StrError,
    _library: Library,
    _gomp: Library,
}

impl Api {
    fn load() -> Result<Self> {
        for candidate in [
            "libraw_r.so.25",
            "libraw_r.so.23",
            "libraw_r.so",
            "libraw_r.dylib",
            "libraw.dll",
        ] {
            // SAFETY: loading a library is unsafe; symbols are copied only while the library is alive.
            let Ok(library) = (unsafe { Library::new(candidate) }) else {
                continue;
            };
            // SAFETY: LibRaw's C API defines these exact signatures and symbol names.
            unsafe {
                let gomp = Library::new("libgomp.so.1").map_err(|error| {
                    Error::Unsupported(format!("OpenMP runtime is unavailable: {error}"))
                })?;
                let set_threads: SetNumThreads =
                    *gomp.get(b"omp_set_num_threads\0").map_err(symbol_error)?;
                // LibRaw 0.22.3 crashes in this process with multiple OpenMP workers.
                // This application has no other OpenMP consumers, so keep its workers single-threaded.
                set_threads(1);
                return Ok(Self {
                    init: *library.get(b"libraw_init\0").map_err(symbol_error)?,
                    open_buffer: *library.get(b"libraw_open_buffer\0").map_err(symbol_error)?,
                    unpack: *library.get(b"libraw_unpack\0").map_err(symbol_error)?,
                    process: *library
                        .get(b"libraw_dcraw_process\0")
                        .map_err(symbol_error)?,
                    make_image: *library
                        .get(b"libraw_dcraw_make_mem_image\0")
                        .map_err(symbol_error)?,
                    clear_image: *library
                        .get(b"libraw_dcraw_clear_mem\0")
                        .map_err(symbol_error)?,
                    close: *library.get(b"libraw_close\0").map_err(symbol_error)?,
                    strerror: *library.get(b"libraw_strerror\0").map_err(symbol_error)?,
                    _library: library,
                    _gomp: gomp,
                });
            }
        }
        Err(Error::Unsupported(
            "LibRaw runtime was not found (libraw_r.so.25 or compatible)".into(),
        ))
    }

    fn check(&self, code: i32, operation: &str) -> Result<()> {
        if code == 0 {
            return Ok(());
        }
        // SAFETY: LibRaw returns a static NUL-terminated string for its error codes.
        let message = unsafe {
            let pointer = (self.strerror)(code);
            if pointer.is_null() {
                "unknown LibRaw error".into()
            } else {
                CStr::from_ptr(pointer).to_string_lossy()
            }
        };
        Err(Error::Decode(format!(
            "LibRaw {operation} failed: {message}"
        )))
    }
}

fn symbol_error(error: libloading::Error) -> Error {
    Error::Unsupported(format!("LibRaw symbol is unavailable: {error}"))
}

struct Handle {
    pointer: *mut c_void,
    close: Close,
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this pointer came from libraw_init and is closed exactly once.
        unsafe { (self.close)(self.pointer) }
    }
}

struct Processed {
    pointer: *mut ProcessedImage,
    clear: ClearImage,
}

impl Drop for Processed {
    fn drop(&mut self) {
        // SAFETY: this pointer came from libraw_dcraw_make_mem_image and is freed exactly once.
        unsafe { (self.clear)(self.pointer) }
    }
}

fn decode_raw(input: &[u8]) -> Result<Image> {
    if input.is_empty() {
        return Err(Error::Decode("camera RAW input is empty".into()));
    }
    let api = Api::load()?;
    // SAFETY: initialization and all calls below follow LibRaw's documented call order.
    let handle = unsafe {
        let pointer = (api.init)(0);
        if pointer.is_null() {
            return Err(Error::Decode("LibRaw initialization failed".into()));
        }
        Handle {
            pointer,
            close: api.close,
        }
    };
    unsafe {
        api.check(
            (api.open_buffer)(handle.pointer, input.as_ptr().cast(), input.len()),
            "open",
        )?;
        api.check((api.unpack)(handle.pointer), "unpack")?;
        api.check((api.process)(handle.pointer), "process")?;
        let mut error = 0;
        let pointer = (api.make_image)(handle.pointer, &mut error);
        api.check(error, "image creation")?;
        if pointer.is_null() {
            return Err(Error::Decode("LibRaw returned no processed image".into()));
        }
        let processed = Processed {
            pointer,
            clear: api.clear_image,
        };
        let header = &*processed.pointer;
        if header.kind != 2 || header.bits != 8 {
            return Err(Error::Unsupported(format!(
                "LibRaw output type {} with {} bits",
                header.kind, header.bits
            )));
        }
        let width = u32::from(header.width);
        let height = u32::from(header.height);
        let channels = usize::from(header.colors);
        if !matches!(channels, 1 | 3 | 4) {
            return Err(Error::Unsupported(format!(
                "LibRaw output has {channels} channels"
            )));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(channels))
            .ok_or_else(|| Error::Decode("LibRaw output size overflow".into()))?;
        if header.data_size as usize != expected {
            return Err(Error::Decode(format!(
                "LibRaw returned {} bytes; expected {expected}",
                header.data_size
            )));
        }
        let source = std::slice::from_raw_parts(processed.pointer.add(1).cast::<u8>(), expected);
        let count = width as usize * height as usize;
        let mut pixels = Vec::with_capacity(count * 4);
        for pixel in source.chunks_exact(channels) {
            match channels {
                1 => pixels.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]),
                3 => pixels.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]),
                4 => pixels.extend_from_slice(pixel),
                _ => unreachable!("validated channel count"),
            }
        }
        Image::new(width, height, pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dng_is_unpacked_and_demosaiced_by_libraw() {
        let image = CamRawCodec
            .decode(
                include_bytes!("../tests/reference.dng"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (64, 64));
        assert_eq!(image.as_rgba().len(), 64 * 64 * 4);
        assert!(
            image
                .as_rgba()
                .chunks_exact(4)
                .any(|pixel| pixel[..3] != [0, 0, 0])
        );
    }

    #[test]
    fn invalid_raw_data_is_rejected() {
        assert!(
            CamRawCodec
                .decode(b"not RAW", &DecodeOptions::default())
                .is_err()
        );
    }
}

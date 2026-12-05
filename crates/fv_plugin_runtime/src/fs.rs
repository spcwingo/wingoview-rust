//! Native file and fork APIs for `Plugin.dll` clients.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const FS_ERR_SHORT_READ: u32 = 0xffffffed;
const FS_ERR_DELETE: i32 = -36;
const FS_ERR_OPEN: i32 = -23;
const FS_ERR_CREATE: i32 = -20;
const FS_ERR_WRITE_PROTECT: i16 = -46;
const FS_ERR_WRITE_OTHER: i16 = -72;

#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;

struct FileEntry {
    file: File,
    position: u64,
}

fn files() -> &'static Mutex<HashMap<usize, FileEntry>> {
    static FILES: OnceLock<Mutex<HashMap<usize, FileEntry>>> = OnceLock::new();
    FILES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_handle() -> &'static AtomicUsize {
    static NEXT_HANDLE: AtomicUsize = AtomicUsize::new(1);
    &NEXT_HANDLE
}

fn insert_file(file: File) -> usize {
    let handle = next_handle().fetch_add(1, Ordering::Relaxed);
    files()
        .lock()
        .unwrap()
        .insert(handle, FileEntry { file, position: 0 });
    handle
}

fn path_from_spec(spec: *const u8) -> Option<PathBuf> {
    if spec.is_null() {
        return None;
    }
    let mut length = 0_usize;
    while length < 4096 {
        if unsafe { spec.add(9 + length).read() } == 0 {
            let bytes = unsafe { std::slice::from_raw_parts(spec.add(9), length) };
            #[cfg(unix)]
            {
                return Some(PathBuf::from(OsString::from_vec(bytes.to_vec())));
            }
            #[cfg(not(unix))]
            {
                return Some(PathBuf::from(String::from_utf8_lossy(bytes).into_owned()));
            }
        }
        length += 1;
    }
    None
}

fn write_spec_fallback(spec: *mut u8, fallback: bool) {
    unsafe {
        spec.add(4)
            .cast::<u32>()
            .write_unaligned(u32::from(fallback));
    }
}

fn write_error(error: &std::io::Error) -> i16 {
    if error.kind() == std::io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(19) {
        FS_ERR_WRITE_PROTECT
    } else {
        FS_ERR_WRITE_OTHER
    }
}

/// Open a file and return its native handle.
pub fn open_df(spec: *mut u8, permission: u8, result: *mut usize) -> i32 {
    let Some(path) = path_from_spec(spec) else {
        return FS_ERR_OPEN;
    };
    let read_only = permission & 3 == 1;
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(!read_only).create(!read_only);
    match options.open(&path) {
        Ok(file) => {
            write_spec_fallback(spec, false);
            unsafe { *result = insert_file(file) };
            0
        }
        Err(_) if permission & 3 == 0 => match File::open(path) {
            Ok(file) => {
                write_spec_fallback(spec, true);
                unsafe { *result = insert_file(file) };
                0
            }
            Err(_) => FS_ERR_OPEN,
        },
        Err(_) => FS_ERR_OPEN,
    }
}

/// Create or truncate a file.
pub fn create_file(spec: *const u8) -> i32 {
    let Some(path) = path_from_spec(spec) else {
        return FS_ERR_CREATE;
    };
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
    {
        Ok(_) => 0,
        Err(_) => FS_ERR_CREATE,
    }
}

/// Delete a file.
pub fn delete_file(spec: *const u8) -> i32 {
    let Some(path) = path_from_spec(spec) else {
        return FS_ERR_DELETE;
    };
    match std::fs::remove_file(path) {
        Ok(()) => 0,
        Err(_) => FS_ERR_DELETE,
    }
}

/// Close a native file handle.
pub fn close_file(handle: usize) {
    files().lock().unwrap().remove(&handle);
}

/// Set a fork position using start/current/end modes.
pub fn set_fork_position(handle: usize, mode: i16, low: u32, high: i32) -> i32 {
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        return FS_ERR_DELETE;
    };
    let mut offset = ((high as i64) << 32) | low as u64 as i64;
    if mode == 2 {
        offset = -offset;
    }
    let base = match mode {
        0 => 0_i64,
        1 => entry.position as i64,
        2 => match entry.file.metadata() {
            Ok(metadata) => metadata.len() as i64,
            Err(_) => return FS_ERR_DELETE,
        },
        _ => return FS_ERR_DELETE,
    };
    let Some(position) = base.checked_add(offset) else {
        return FS_ERR_DELETE;
    };
    if position < 0 || entry.file.seek(SeekFrom::Start(position as u64)).is_err() {
        return FS_ERR_DELETE;
    }
    entry.position = position as u64;
    0
}

/// Return the current fork position as low/high signed words.
pub fn get_fork_position(handle: usize, result: *mut u32) -> i32 {
    let position = files()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|entry| entry.position)
        .unwrap_or(u32::MAX as u64);
    unsafe {
        result.write(position as u32);
        result.add(1).write((position as i64 >> 32) as u32);
    }
    0
}

/// Return the current fork position as a 32-bit value.
pub fn get_fpos(handle: usize, result: *mut u32) -> i32 {
    let position = files()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|entry| entry.position)
        .unwrap_or(u32::MAX as u64);
    unsafe { *result = position as u32 };
    0
}

/// Return a file's current length as low/high words.
pub fn get_fork_size(handle: usize, result: *mut u32) -> i32 {
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        return FS_ERR_DELETE;
    };
    match entry.file.metadata() {
        Ok(metadata) => {
            unsafe {
                result.write(metadata.len() as u32);
                result.add(1).write(0);
            }
            0
        }
        Err(_) => FS_ERR_DELETE,
    }
}

/// Return a file's current length as a 32-bit value.
pub fn get_eof(handle: usize, result: *mut u32) -> i32 {
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        return FS_ERR_DELETE;
    };
    match entry.file.metadata() {
        Ok(metadata) => {
            unsafe { *result = metadata.len() as u32 };
            0
        }
        Err(_) => FS_ERR_DELETE,
    }
}

/// Read exactly the requested byte count, returning `0x10000` on success.
pub fn read_file(handle: usize, count: *mut u32, buffer: *mut u8) -> u32 {
    let requested = unsafe { *count } as usize;
    let output = if requested == 0 {
        &mut []
    } else {
        unsafe { std::slice::from_raw_parts_mut(buffer, requested) }
    };
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        unsafe { *count = 0 };
        return FS_ERR_SHORT_READ;
    };
    match entry.file.read(output) {
        Ok(actual) => {
            unsafe { *count = actual as u32 };
            entry.position += actual as u64;
            if actual == requested {
                0x10000
            } else {
                FS_ERR_SHORT_READ
            }
        }
        Err(_) => {
            unsafe { *count = 0 };
            FS_ERR_SHORT_READ
        }
    }
}

/// Write bytes and return `0x10000` on success or a Windows-style error code.
pub fn write_file(handle: usize, count: *mut u32, buffer: *const u8) -> u32 {
    let requested = unsafe { *count } as usize;
    let input = if requested == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(buffer, requested) }
    };
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        unsafe { *count = 0 };
        return FS_ERR_WRITE_OTHER as u32;
    };
    match entry.file.write(input) {
        Ok(actual) => {
            unsafe { *count = actual as u32 };
            entry.position += actual as u64;
            0x10000
        }
        Err(error) => {
            unsafe { *count = 0 };
            write_error(&error) as u32
        }
    }
}

/// Read a fork using the seven-argument `FSReadFork` convention.
pub fn read_fork(
    handle: usize,
    _reserved1: u32,
    _reserved2: u32,
    _reserved3: u32,
    count: u32,
    buffer: *mut u8,
    actual: *mut u32,
) -> i16 {
    let requested = count as usize;
    let output = if requested == 0 {
        &mut []
    } else {
        unsafe { std::slice::from_raw_parts_mut(buffer, requested) }
    };
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        if !actual.is_null() {
            unsafe { *actual = 0 };
        }
        return -19;
    };
    match entry.file.read(output) {
        Ok(read) => {
            entry.position += read as u64;
            if !actual.is_null() {
                unsafe { *actual = read as u32 };
            }
            if read == requested { 0 } else { -19 }
        }
        Err(_) => {
            if !actual.is_null() {
                unsafe { *actual = 0 };
            }
            -19
        }
    }
}

/// Write a fork using the seven-argument `FSWriteFork` convention.
pub fn write_fork(
    handle: usize,
    _reserved1: u32,
    _reserved2: u32,
    _reserved3: u32,
    count: u32,
    buffer: *const u8,
    actual: *mut u32,
) -> i16 {
    let requested = count as usize;
    let input = if requested == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(buffer, requested) }
    };
    let mut files = files().lock().unwrap();
    let Some(entry) = files.get_mut(&handle) else {
        if !actual.is_null() {
            unsafe { *actual = 0 };
        }
        return FS_ERR_WRITE_OTHER;
    };
    match entry.file.write(input) {
        Ok(written) => {
            entry.position += written as u64;
            if !actual.is_null() {
                unsafe { *actual = written as u32 };
            }
            0
        }
        Err(error) => {
            if !actual.is_null() {
                unsafe { *actual = 0 };
            }
            write_error(&error)
        }
    }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSpCreate(spec: *const u8) -> i32 {
    create_file(spec)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSpOpenDF(spec: *mut u8, permission: u8, result: *mut usize) -> i32 {
    open_df(spec, permission, result)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSpDelete(spec: *const u8) -> i32 {
    delete_file(spec)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSClose(handle: usize) {
    close_file(handle)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSSetForkPosition(handle: usize, mode: i16, low: u32, high: i32) -> i32 {
    set_fork_position(handle, mode, low, high)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn SetFPos(handle: usize, mode: i16, position: u32) {
    set_fork_position(handle, mode, position, position as i32 >> 31);
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSGetForkPosition(handle: usize, result: *mut u32) -> i32 {
    get_fork_position(handle, result)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn GetFPos(handle: usize, result: *mut u32) -> i32 {
    get_fpos(handle, result)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSGetForkSize(handle: usize, result: *mut u32) -> i32 {
    get_fork_size(handle, result)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn GetEOF(handle: usize, result: *mut u32) -> i32 {
    get_eof(handle, result)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSRead(handle: usize, count: *mut u32, buffer: *mut u8) -> u32 {
    read_file(handle, count, buffer)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSWrite(handle: usize, count: *mut u32, buffer: *const u8) -> u32 {
    write_file(handle, count, buffer)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSReadFork(
    handle: usize,
    reserved1: u32,
    reserved2: u32,
    reserved3: u32,
    count: u32,
    buffer: *mut u8,
    actual: *mut u32,
) -> i16 {
    read_fork(
        handle, reserved1, reserved2, reserved3, count, buffer, actual,
    )
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FSWriteFork(
    handle: usize,
    reserved1: u32,
    reserved2: u32,
    reserved3: u32,
    count: u32,
    buffer: *const u8,
    actual: *mut u32,
) -> i16 {
    write_fork(
        handle, reserved1, reserved2, reserved3, count, buffer, actual,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn spec_for(path: &std::path::Path) -> Vec<u8> {
        let mut spec = vec![0_u8; 256];
        let bytes = path.as_os_str().as_encoded_bytes();
        spec[9..9 + bytes.len()].copy_from_slice(bytes);
        spec
    }

    fn temp_path() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("fv-fs-test-{}-{nonce}.bin", std::process::id()))
    }

    #[test]
    fn file_lifecycle_matches_reference() {
        let path = temp_path();
        let mut spec = spec_for(&path);
        assert_eq!(FSpCreate(spec.as_ptr()), 0);
        let mut handle = 0_usize;
        assert_eq!(FSpOpenDF(spec.as_mut_ptr(), 2, &mut handle), 0);
        assert!(handle != 0);

        let mut actual = 0_u32;
        assert_eq!(
            FSWriteFork(handle, 0, 0, 0, 4, b"TEST".as_ptr(), &mut actual),
            0
        );
        assert_eq!(actual, 4);
        assert_eq!(FSSetForkPosition(handle, 0, 0, 0), 0);

        let mut position = [u32::MAX; 2];
        assert_eq!(FSGetForkPosition(handle, position.as_mut_ptr()), 0);
        assert_eq!(position, [0, 0]);
        let mut size = [u32::MAX; 2];
        assert_eq!(FSGetForkSize(handle, size.as_mut_ptr()), 0);
        assert_eq!(size, [4, 0]);

        let mut decoded = [0_u8; 4];
        actual = 0;
        assert_eq!(
            FSReadFork(handle, 0, 0, 0, 4, decoded.as_mut_ptr(), &mut actual),
            0
        );
        assert_eq!(actual, 4);
        assert_eq!(&decoded, b"TEST");

        assert_eq!(FSSetForkPosition(handle, 2, 2, 0), 0);
        let mut count = 2_u32;
        assert_eq!(FSWrite(handle, &mut count, b"XY".as_ptr()), 0x10000);
        assert_eq!(count, 2);
        assert_eq!(FSSetForkPosition(handle, 2, 2, 0), 0);
        let mut read_buffer = [0_u8; 2];
        count = 2;
        assert_eq!(
            FSRead(handle, &mut count, read_buffer.as_mut_ptr()),
            0x10000
        );
        assert_eq!(&read_buffer, b"XY");

        count = 1;
        assert_eq!(
            FSRead(handle, &mut count, read_buffer.as_mut_ptr()),
            FS_ERR_SHORT_READ
        );
        assert_eq!(count, 0);
        FSClose(handle);
        assert_eq!(FSpDelete(spec.as_ptr()), 0);
        assert!(!path.exists());
        assert_eq!(FSpDelete(spec.as_ptr()), FS_ERR_DELETE);
    }

    #[test]
    fn open_permissions_and_create_errors_are_reported() {
        let path = temp_path();
        let mut spec = spec_for(&path);
        assert_eq!(FSpCreate(spec.as_ptr()), 0);
        let mut handle = 0_usize;
        assert_eq!(FSpOpenDF(spec.as_mut_ptr(), 1, &mut handle), 0);
        let mut count = 1_u32;
        assert_ne!(FSWrite(handle, &mut count, b"X".as_ptr()), 0x10000);
        FSClose(handle);
        assert_eq!(FSpDelete(spec.as_ptr()), 0);

        let invalid = std::env::temp_dir().join(format!("missing-{}/file.bin", std::process::id()));
        let invalid_spec = spec_for(&invalid);
        assert_eq!(FSpCreate(invalid_spec.as_ptr()), FS_ERR_CREATE);
    }

    #[test]
    fn zero_length_operations_succeed() {
        let path = temp_path();
        let mut spec = spec_for(&path);
        assert_eq!(FSpCreate(spec.as_ptr()), 0);
        let mut handle = 0_usize;
        assert_eq!(FSpOpenDF(spec.as_mut_ptr(), 0, &mut handle), 0);
        let mut count = 0_u32;
        assert_eq!(FSRead(handle, &mut count, std::ptr::null_mut()), 0x10000);
        assert_eq!(FSWrite(handle, &mut count, std::ptr::null()), 0x10000);
        assert_eq!(
            FSReadFork(
                handle,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            0
        );
        assert_eq!(
            FSWriteFork(handle, 0, 0, 0, 0, std::ptr::null(), std::ptr::null_mut()),
            0
        );
        FSClose(handle);
        assert_eq!(FSpDelete(spec.as_ptr()), 0);
    }
}

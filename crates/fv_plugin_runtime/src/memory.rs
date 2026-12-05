//! Native pointer, handle, and host-callback support for `Plugin.dll` clients.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI16, Ordering};
use std::sync::{Mutex, OnceLock};

const MEM_ERR_NULL_HANDLE: i16 = -109;
const MEM_ERR_NULL_PARAMETER: i16 = -111;
const MEM_ERR_ALLOCATION: i16 = -108;

static MEM_ERROR: AtomicI16 = AtomicI16::new(0);

fn allocations() -> &'static Mutex<HashMap<usize, usize>> {
    static ALLOCATIONS: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();
    ALLOCATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[repr(C)]
struct HandleEntry {
    data_pointer: *mut u8,
    cookie: usize,
    data: Vec<u8>,
}

impl HandleEntry {
    fn from_data(data: Vec<u8>) -> *mut *mut u8 {
        let mut entry = Box::new(Self {
            data_pointer: std::ptr::null_mut(),
            cookie: 0,
            data,
        });
        entry.data_pointer = entry.data.as_mut_ptr();
        let handle = Box::into_raw(entry);
        unsafe {
            (*handle).data_pointer = (*handle).data.as_mut_ptr();
            allocations()
                .lock()
                .unwrap()
                .insert((*handle).data_pointer as usize, handle as usize);
            handle.cast()
        }
    }

    unsafe fn from_handle<'a>(handle: *mut *mut u8) -> Option<&'a mut Self> {
        unsafe { handle.cast::<Self>().as_mut() }
    }
}

fn zeroed(size: usize) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size).ok()?;
    data.resize(size, 0);
    Some(data)
}

/// Allocate a zeroed handle and return its stable handle address.
pub fn new_handle(size: usize) -> *mut *mut u8 {
    MEM_ERROR.store(0, Ordering::Relaxed);
    match zeroed(size) {
        Some(data) => HandleEntry::from_data(data),
        None => {
            MEM_ERROR.store(MEM_ERR_ALLOCATION, Ordering::Relaxed);
            std::ptr::null_mut()
        }
    }
}

/// Return a handle's current data size.
pub fn get_handle_size(handle: *mut *mut u8) -> usize {
    if handle.is_null() {
        MEM_ERROR.store(MEM_ERR_NULL_HANDLE, Ordering::Relaxed);
        return 0;
    }
    MEM_ERROR.store(0, Ordering::Relaxed);
    unsafe { HandleEntry::from_handle(handle) }
        .map(|entry| entry.data.len())
        .unwrap_or(0)
}

/// Resize a handle's data allocation while preserving its stable handle address.
pub fn set_handle_size(handle: *mut *mut u8, size: usize) {
    if handle.is_null() {
        MEM_ERROR.store(MEM_ERR_NULL_PARAMETER, Ordering::Relaxed);
        return;
    }
    MEM_ERROR.store(0, Ordering::Relaxed);
    let Some(entry) = (unsafe { HandleEntry::from_handle(handle) }) else {
        MEM_ERROR.store(MEM_ERR_ALLOCATION, Ordering::Relaxed);
        return;
    };
    let old_pointer = entry.data_pointer;
    if size > entry.data.len()
        && entry
            .data
            .try_reserve_exact(size - entry.data.len())
            .is_err()
    {
        MEM_ERROR.store(MEM_ERR_ALLOCATION, Ordering::Relaxed);
        return;
    }
    entry.data.resize(size, 0);
    entry.data_pointer = entry.data.as_mut_ptr();
    let mut allocations = allocations().lock().unwrap();
    allocations.remove(&(old_pointer as usize));
    allocations.insert(entry.data_pointer as usize, handle as usize);
}

/// Dispose of a handle and its data allocation.
pub fn dispose_handle(handle: *mut *mut u8) {
    if handle.is_null() {
        MEM_ERROR.store(MEM_ERR_NULL_HANDLE, Ordering::Relaxed);
        return;
    }
    MEM_ERROR.store(0, Ordering::Relaxed);
    unsafe {
        let data_pointer = *handle;
        allocations()
            .lock()
            .unwrap()
            .remove(&(data_pointer as usize));
        drop(Box::from_raw(handle.cast::<HandleEntry>()));
    }
}

/// Return the handle associated with an existing data pointer.
pub fn hand_from_ptr(pointer: *const u8) -> *mut *mut u8 {
    if pointer.is_null() {
        return std::ptr::null_mut();
    }
    allocations()
        .lock()
        .unwrap()
        .get(&(pointer as usize))
        .copied()
        .map(|handle| handle as *mut *mut u8)
        .unwrap_or(std::ptr::null_mut())
}

/// Duplicate a handle and its data allocation.
pub fn dup_handle(handle: *mut *mut u8) -> *mut *mut u8 {
    let Some(entry) = (unsafe { HandleEntry::from_handle(handle) }) else {
        return std::ptr::null_mut();
    };
    HandleEntry::from_data(entry.data.clone())
}

/// Allocate a zeroed pointer.
pub fn alloc_pointer(size: usize) -> *mut u8 {
    let handle = new_handle(size);
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    unsafe { *handle }
}

/// Free a pointer allocated by `alloc_pointer` or `new_ptr`.
pub fn free_pointer(pointer: *mut u8) {
    if pointer.is_null() {
        return;
    }
    let handle = allocations().lock().unwrap().remove(&(pointer as usize));
    if let Some(handle) = handle {
        unsafe {
            drop(Box::from_raw(
                (handle as *mut *mut u8).cast::<HandleEntry>(),
            ))
        };
    }
}

/// Return the last allocator error code.
pub fn mem_error() -> i16 {
    MEM_ERROR.load(Ordering::Relaxed)
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HandleProcs {
    pub version: u16,
    pub count: i16,
    pub new_handle: Option<unsafe extern "C" fn(usize) -> *mut *mut u8>,
    pub dispose_handle: Option<unsafe extern "C" fn(*mut *mut u8)>,
    pub get_handle_size: Option<unsafe extern "C" fn(*mut *mut u8) -> usize>,
    pub set_handle_size: Option<unsafe extern "C" fn(*mut *mut u8, usize)>,
    pub lock_handle: Option<unsafe extern "C" fn(*mut *mut u8, bool) -> *mut u8>,
    pub unlock_handle: Option<unsafe extern "C" fn(*mut *mut u8)>,
}

fn host_procs_available(procs: *const HandleProcs) -> bool {
    let Some(procs) = (unsafe { procs.as_ref() }) else {
        return false;
    };
    procs.version == 1
        && procs.count >= 6
        && procs.new_handle.is_some()
        && procs.dispose_handle.is_some()
        && procs.get_handle_size.is_some()
        && procs.set_handle_size.is_some()
        && procs.lock_handle.is_some()
        && procs.unlock_handle.is_some()
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn MemError() -> i16 {
    mem_error()
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn NewHandle(size: usize) -> *mut *mut u8 {
    new_handle(size)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn NewHandleClear(size: usize) -> *mut *mut u8 {
    new_handle(size)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn GetHandleSize(handle: *mut *mut u8) -> usize {
    get_handle_size(handle)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn SetHandleSize(handle: *mut *mut u8, size: usize) {
    set_handle_size(handle, size)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn DisposeHandle(handle: *mut *mut u8) {
    dispose_handle(handle)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn DupHandle(handle: *mut *mut u8) -> *mut *mut u8 {
    dup_handle(handle)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HandFromPtr(pointer: *const u8) -> *mut *mut u8 {
    hand_from_ptr(pointer)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HLock() {}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HUnlock() {}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn NewPtr(size: usize) -> *mut u8 {
    alloc_pointer(size)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn NewPtrClear(size: usize) -> *mut u8 {
    alloc_pointer(size)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn AllocPointer(size: usize) -> *mut u8 {
    alloc_pointer(size)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn FreePointer(pointer: *mut u8) {
    free_pointer(pointer)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn DisposePtr(pointer: *mut u8) {
    free_pointer(pointer)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn DisposPtr(pointer: *mut u8) {
    free_pointer(pointer)
}

/// Copy `count` non-overlapping bytes, matching `BlockMove`/`BlockMoveData`.
///
/// # Safety
/// Both ranges must be valid for `count` bytes and must not overlap.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn BlockMove(source: *const u8, destination: *mut u8, count: usize) {
    unsafe { std::ptr::copy_nonoverlapping(source, destination, count) }
}

/// Alias for `BlockMove` with identical pointer requirements.
///
/// # Safety
/// Both ranges must be valid for `count` bytes and must not overlap.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn BlockMoveData(source: *const u8, destination: *mut u8, count: usize) {
    unsafe { std::ptr::copy_nonoverlapping(source, destination, count) }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostHandleProcsAvailable(procs: *const HandleProcs, _unused: *mut u8) -> bool {
    host_procs_available(procs)
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostNewHandle(procs: *const HandleProcs, size: usize) -> *mut *mut u8 {
    if host_procs_available(procs) {
        let callback = unsafe { (*procs).new_handle.unwrap_unchecked() };
        unsafe { callback(size) }
    } else {
        new_handle(size)
    }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostDisposeHandle(procs: *const HandleProcs, handle: *mut *mut u8) {
    if host_procs_available(procs) {
        let callback = unsafe { (*procs).dispose_handle.unwrap_unchecked() };
        unsafe { callback(handle) }
    } else {
        dispose_handle(handle)
    }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostGetHandleSize(procs: *const HandleProcs, handle: *mut *mut u8) -> usize {
    if host_procs_available(procs) {
        let callback = unsafe { (*procs).get_handle_size.unwrap_unchecked() };
        unsafe { callback(handle) }
    } else {
        get_handle_size(handle)
    }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostSetHandleSize(procs: *const HandleProcs, handle: *mut *mut u8, size: usize) {
    if host_procs_available(procs) {
        let callback = unsafe { (*procs).set_handle_size.unwrap_unchecked() };
        unsafe { callback(handle, size) }
    } else {
        set_handle_size(handle, size);
        mem_error();
    }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostLockHandle(
    procs: *const HandleProcs,
    handle: *mut *mut u8,
    _high_byte: bool,
) -> *mut u8 {
    if host_procs_available(procs) {
        let callback = unsafe { (*procs).lock_handle.unwrap_unchecked() };
        unsafe { callback(handle, _high_byte) }
    } else {
        unsafe { *handle }
    }
}

#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "C" fn HostUnlockHandle(procs: *const HandleProcs, handle: *mut *mut u8) {
    if host_procs_available(procs) {
        let callback = unsafe { (*procs).unlock_handle.unwrap_unchecked() };
        unsafe { callback(handle) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    #[test]
    fn handle_lifecycle_resize_duplicate_and_lookup() {
        let handle = new_handle(16);
        assert!(!handle.is_null());
        assert_eq!(get_handle_size(handle), 16);
        unsafe {
            assert!(!(*handle).is_null());
            assert!(
                std::slice::from_raw_parts(*handle, 16)
                    .iter()
                    .all(|byte| *byte == 0)
            );
            *(*handle).add(0) = 42;
            *(*handle).add(15) = 99;
        }

        set_handle_size(handle, 32);
        assert_eq!(get_handle_size(handle), 32);
        unsafe {
            assert_eq!(*(*handle).add(0), 42);
            assert_eq!(*(*handle).add(15), 99);
            assert!(
                std::slice::from_raw_parts((*handle).add(16), 16)
                    .iter()
                    .all(|byte| *byte == 0)
            );
            assert_eq!(hand_from_ptr(*handle), handle);
        }

        let duplicate = dup_handle(handle);
        assert_ne!(duplicate, handle);
        assert_eq!(get_handle_size(duplicate), 32);
        unsafe {
            assert_eq!(*(*duplicate).add(0), 42);
            *(*duplicate).add(0) = 7;
            assert_eq!(*(*handle).add(0), 42);
        }

        dispose_handle(duplicate);
        dispose_handle(handle);
    }

    #[test]
    fn pointer_allocations_are_zeroed_and_freed() {
        let pointer = alloc_pointer(64);
        assert!(!pointer.is_null());
        unsafe {
            assert!(
                std::slice::from_raw_parts(pointer, 64)
                    .iter()
                    .all(|byte| *byte == 0)
            );
            assert!(!hand_from_ptr(pointer).is_null());
        }
        free_pointer(pointer);
        assert!(hand_from_ptr(pointer).is_null());
    }

    #[test]
    fn invalid_handle_operations_set_mem_error() {
        assert_eq!(get_handle_size(std::ptr::null_mut()), 0);
        assert_eq!(mem_error(), MEM_ERR_NULL_HANDLE);
        set_handle_size(std::ptr::null_mut(), 10);
        assert_eq!(mem_error(), MEM_ERR_NULL_PARAMETER);
        dispose_handle(std::ptr::null_mut());
        assert_eq!(mem_error(), MEM_ERR_NULL_HANDLE);
    }

    #[test]
    fn allocations_survive_repeated_resize_cycles() {
        for index in 0..500 {
            let handle = new_handle(index % 31 + 1);
            assert!(!handle.is_null());
            for size in [64, 128, 32, 256, 16] {
                set_handle_size(handle, size);
                assert_eq!(get_handle_size(handle), size);
            }
            dispose_handle(handle);
        }
    }

    static HOST_NEW_CALLS: AtomicUsize = AtomicUsize::new(0);
    static HOST_DISPOSE_CALLS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn counted_new(size: usize) -> *mut *mut u8 {
        HOST_NEW_CALLS.fetch_add(1, AtomicOrdering::Relaxed);
        new_handle(size)
    }

    unsafe extern "C" fn counted_dispose(handle: *mut *mut u8) {
        HOST_DISPOSE_CALLS.fetch_add(1, AtomicOrdering::Relaxed);
        dispose_handle(handle)
    }

    unsafe extern "C" fn host_lock(handle: *mut *mut u8, _high_byte: bool) -> *mut u8 {
        unsafe { *handle }
    }

    unsafe extern "C" fn host_unlock(_handle: *mut *mut u8) {}

    fn host_procs() -> HandleProcs {
        HandleProcs {
            version: 1,
            count: 6,
            new_handle: Some(counted_new),
            dispose_handle: Some(counted_dispose),
            get_handle_size: Some(GetHandleSize),
            set_handle_size: Some(SetHandleSize),
            lock_handle: Some(host_lock),
            unlock_handle: Some(host_unlock),
        }
    }

    #[test]
    fn host_callbacks_and_native_fallbacks_work() {
        let procs = host_procs();
        let handle = HostNewHandle(&procs, 24);
        assert_eq!(HOST_NEW_CALLS.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(HostGetHandleSize(&procs, handle), 24);
        HostSetHandleSize(&procs, handle, 48);
        assert_eq!(HostGetHandleSize(&procs, handle), 48);
        let locked = HostLockHandle(&procs, handle, false);
        assert_eq!(locked, unsafe { *handle });
        HostDisposeHandle(&procs, handle);
        assert_eq!(HOST_DISPOSE_CALLS.load(AtomicOrdering::Relaxed), 1);

        let fallback = HostNewHandle(std::ptr::null(), 8);
        assert!(!fallback.is_null());
        HostDisposeHandle(std::ptr::null(), fallback);
    }
}

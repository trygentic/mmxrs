//! malloc and friends for the statically linked C++ core on wasm, on top of
//! Rust's allocator, so only one allocator grows linear memory. Each block
//! keeps its alignment and total size in the 8 bytes before the pointer.
use std::alloc::{alloc, dealloc, Layout};
use std::ffi::c_void;
use std::ptr::null_mut;

const MIN_ALIGN: usize = 16;

unsafe fn allocate(size: usize, align: usize) -> *mut c_void {
    let align = align.max(MIN_ALIGN);
    let Some(total) = size.checked_add(align) else {
        return null_mut();
    };
    let Ok(layout) = Layout::from_size_align(total, align) else {
        return null_mut();
    };
    let base = unsafe { alloc(layout) };
    if base.is_null() {
        return null_mut();
    }
    unsafe {
        let user = base.add(align);
        user.cast::<usize>().sub(2).write(align);
        user.cast::<usize>().sub(1).write(total);
        user.cast()
    }
}
unsafe fn header(p: *mut c_void) -> (usize, usize) {
    unsafe { (p.cast::<usize>().sub(2).read(), p.cast::<usize>().sub(1).read()) }
}

#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    unsafe { allocate(size, MIN_ALIGN) }
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn free(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    unsafe {
        let (align, total) = header(p);
        dealloc(p.cast::<u8>().sub(align), Layout::from_size_align_unchecked(total, align));
    }
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn calloc(n: usize, size: usize) -> *mut c_void {
    let Some(bytes) = n.checked_mul(size) else {
        return null_mut();
    };
    let p = unsafe { malloc(bytes) };
    if !p.is_null() {
        unsafe { p.cast::<u8>().write_bytes(0, bytes) };
    }
    p
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn realloc(p: *mut c_void, size: usize) -> *mut c_void {
    if p.is_null() {
        return unsafe { malloc(size) };
    }
    let (align, total) = unsafe { header(p) };
    let q = unsafe { allocate(size, align) };
    if !q.is_null() {
        unsafe {
            q.cast::<u8>().copy_from_nonoverlapping(p.cast(), size.min(total - align));
            free(p);
        }
    }
    q
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn memalign(align: usize, size: usize) -> *mut c_void {
    if !align.is_power_of_two() {
        return null_mut();
    }
    unsafe { allocate(size, align) }
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn aligned_alloc(align: usize, size: usize) -> *mut c_void {
    unsafe { memalign(align, size) }
}
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub unsafe extern "C" fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> i32 {
    let p = unsafe { memalign(align, size) };
    if p.is_null() {
        return 12; // ENOMEM
    }
    unsafe { out.write(p) };
    0
}

/// The rest of emscripten's JS runtime that its libc calls. The core never
/// opens files or reads the clock during play: files fail and time is fixed.
#[cfg(target_arch = "wasm32")]
mod runtime {
    use std::ffi::c_void;
    const ENOSYS: i32 = 52;
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __libc_malloc(size: usize) -> *mut c_void {
        unsafe { super::malloc(size) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn emscripten_builtin_malloc(size: usize) -> *mut c_void {
        unsafe { super::malloc(size) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __libc_calloc(n: usize, size: usize) -> *mut c_void {
        unsafe { super::calloc(n, size) }
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __libc_free(p: *mut c_void) {
        unsafe { super::free(p) }
    }
    // Variadic C calls pass their extra arguments as one pointer on wasm.
    #[unsafe(no_mangle)]
    extern "C" fn __syscall_openat(_: i32, _: *const u8, _: i32, _: *mut c_void) -> i32 {
        -ENOSYS
    }
    #[unsafe(no_mangle)]
    extern "C" fn __syscall_fcntl64(_: i32, _: i32, _: *mut c_void) -> i32 {
        -ENOSYS
    }
    #[unsafe(no_mangle)]
    extern "C" fn __syscall_ioctl(_: i32, _: i32, _: *mut c_void) -> i32 {
        -ENOSYS
    }
    #[unsafe(no_mangle)]
    extern "C" fn __syscall_ftruncate64(_: i32, _: i64) -> i32 {
        -ENOSYS
    }
    #[unsafe(no_mangle)]
    extern "C" fn _abort_js() -> ! {
        panic!("Snes9x core aborted")
    }
    #[unsafe(no_mangle)]
    extern "C" fn exit(code: i32) -> ! {
        panic!("Snes9x core exited with {code}")
    }
    #[unsafe(no_mangle)]
    extern "C" fn emscripten_date_now() -> f64 {
        0.0
    }
    // WASI calls from stdio and getenv: no environment, no readable files,
    // and writes to stdout/stderr are accepted and dropped.
    const EBADF: i32 = 8;
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __wasi_environ_sizes_get(count: *mut usize, bytes: *mut usize) -> i32 {
        unsafe {
            count.write(0);
            bytes.write(0);
        }
        0
    }
    #[unsafe(no_mangle)]
    extern "C" fn __wasi_environ_get(_: *mut *mut u8, _: *mut u8) -> i32 {
        0
    }
    #[unsafe(no_mangle)]
    extern "C" fn __wasi_fd_close(_: i32) -> i32 {
        0
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __wasi_fd_read(_: i32, _: *const c_void, _: usize, read: *mut usize) -> i32 {
        unsafe { read.write(0) };
        EBADF
    }
    #[unsafe(no_mangle)]
    extern "C" fn __wasi_fd_seek(_: i32, _: i64, _: i32, _: *mut u64) -> i32 {
        EBADF
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn __wasi_fd_write(
        _: i32,
        iovs: *const (*const u8, usize),
        count: usize,
        written: *mut usize,
    ) -> i32 {
        unsafe {
            let total = (0..count).map(|i| (*iovs.add(i)).1).sum();
            written.write(total);
        }
        0
    }
    /// UTC, with every field of `struct tm` (11 ints and two pointers) zero.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn _localtime_js(_: i64, tm: *mut u8) -> i32 {
        unsafe { tm.write_bytes(0, 11 * 4 + 2 * std::mem::size_of::<usize>()) };
        0
    }
    #[unsafe(no_mangle)]
    unsafe extern "C" fn _tzset_js(zone: *mut i32, daylight: *mut i32, std: *mut u8, dst: *mut u8) {
        unsafe {
            zone.write(0);
            daylight.write(0);
            std.copy_from_nonoverlapping(b"UTC\0".as_ptr(), 4);
            dst.copy_from_nonoverlapping(b"UTC\0".as_ptr(), 4);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocks_keep_contents_alignment_and_zeroing() {
        unsafe {
            let p = super::calloc(10, 4).cast::<u8>();
            assert!((0..40).all(|i| *p.add(i) == 0));
            p.write_bytes(7, 40);
            let q = super::realloc(p.cast(), 4000).cast::<u8>();
            assert!((0..40).all(|i| *q.add(i) == 7));
            super::free(q.cast());
            let a = super::memalign(256, 3);
            assert_eq!(a as usize % 256, 0);
            super::free(a);
        }
    }
}

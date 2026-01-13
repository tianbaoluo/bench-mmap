pub mod latency_stat;
pub mod mmap;
pub mod util;
mod error;
pub mod frame;
pub mod mmap2;

#[inline(always)]
#[cold]
pub fn cold_path() {}

#[inline(always)]
pub fn likely(b: bool) -> bool {
    if b {
        true
    } else {
        cold_path();
        false
    }
}

#[inline(always)]
pub fn unlikely(b: bool) -> bool {
    if b {
        cold_path();
        true
    } else {
        false
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[inline(always)]
pub fn pause() {
    use std::arch::asm;
    unsafe {
        asm!("PAUSE");
    }
}

#[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
#[inline(always)]
pub fn pause() {
    std::hint::spin_loop();
}

#[inline(always)]
pub fn now_ms() -> i64 {
    unsafe {
        let mut time: libc::timespec = std::mem::zeroed();
        if unlikely(libc::clock_gettime(libc::CLOCK_REALTIME, &mut time) == -1) {
            unreachable!("Call libc::clock_gettime(libc::CLOCK_REALTIME, &mut time) error: {:?}", std::io::Error::last_os_error());
        }
        time.tv_sec as i64 * 1000 + time.tv_nsec / 1000_000
    }
}

#[inline(always)]
pub fn now_us() -> i64 {
    unsafe {
        let mut time: libc::timespec = std::mem::zeroed();
        if unlikely(libc::clock_gettime(libc::CLOCK_REALTIME, &mut time) == -1) {
            unreachable!("Call libc::clock_gettime(libc::CLOCK_REALTIME, &mut time) error: {:?}", std::io::Error::last_os_error());
        }
        time.tv_sec as i64 * 1000_000 + time.tv_nsec / 1000
    }
}

#[inline(always)]
pub fn now_ns() -> i128 {
    unsafe {
        let mut time: libc::timespec = std::mem::zeroed();
        if unlikely(libc::clock_gettime(libc::CLOCK_REALTIME, &mut time) == -1) {
            unreachable!("Call libc::clock_gettime(libc::CLOCK_REALTIME, &mut time) error: {:?}", std::io::Error::last_os_error());
        }
        time.tv_sec as i128 * 1000_000_000 + time.tv_nsec as i128
    }
}


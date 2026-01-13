use std::ffi::{c_void, CString};
use std::path::PathBuf;
use std::ptr;
use std::ptr::{null, null_mut};
use std::str::FromStr;
use libc::*;
use spdlog::{info, warn};
use crate::error::{JournalError, Result};
use crate::util::p;

pub struct FlightMMap {
  ptr: usize,
  size: usize,
}

pub struct WMMap {
  ptr: *mut u8,
  size: usize,
}

impl WMMap {
  pub fn load_mmap_buffer(path: &str, size: usize) -> Result<Self> {
    let ptr = load_mmap_buffer_w(path, size, false)?;
    Ok(WMMap {
      ptr,
      size,
    })
  }

  #[inline(always)]
  pub fn repr_off_as<T>(&self, offset: usize) -> &mut T {
    unsafe {
      &mut *(self.ptr.add(offset) as *mut T)
    }
  }

  #[inline(always)]
  pub fn repr_as<T>(&self) -> &mut T {
    unsafe {
      &mut *(self.ptr as *mut T)
    }
  }

  pub fn to_flight(mut self) -> FlightMMap {
    let ptr = self.ptr as usize;
    self.ptr = null_mut();
    FlightMMap {
      ptr,
      size: self.size,
    }
  }

  pub fn from_flight(flight: FlightMMap) -> Self {
    WMMap {
      ptr: flight.ptr as *mut u8,
      size: flight.size,
    }
  }
}

impl Drop for WMMap {
  fn drop(&mut self) {
    if !self.ptr.is_null() {
      if !release_mmap_buffer(self.ptr, self.size, false) {
        warn!("[write] Could not relase page {:?}", p(self.ptr));
      }
    }
  }
}

pub struct RMMap {
  ptr: *mut u8,
  size: usize,
}

impl RMMap {
  pub fn load_mmap_buffer(path: &str, size: usize) -> Result<Self> {
    let ptr = load_mmap_buffer_r(path, size, false)?;
    Ok(RMMap {
      ptr,
      size,
    })
  }

  #[inline(always)]
  pub fn repr_as<T>(&self) -> &T {
    unsafe {
      &*(self.ptr as *const T)
    }
  }

  #[inline(always)]
  pub fn repr_off_as<T>(&self, offset: usize) -> &T {
    unsafe {
      &*(self.ptr.add(offset) as *const T)
    }
  }
}

impl Drop for RMMap {
  fn drop(&mut self) {
    if !self.ptr.is_null() {
      if !release_mmap_buffer(self.ptr, self.size, false) {
        warn!("[read] Could not release page {:?}", p(self.ptr));
      }
    }
  }
}

#[inline]
pub fn load_mmap_buffer(path: &str, size: usize, is_writing: bool, lazy: bool) -> Result<*mut u8> {
  if is_writing {
    load_mmap_buffer_w(path, size, lazy)
  } else {
    load_mmap_buffer_r(path, size, lazy)
  }
}

fn load_mmap_buffer_w(path: &str, size: usize, lazy: bool) -> Result<*mut u8> {
  unsafe {
    let access_mode = O_RDWR | O_CREAT;
    let mode_t = S_IWUSR | S_IRUSR;

    let file_path = CString::new(path).unwrap();
    let fd = open(file_path.as_ptr(), access_mode, mode_t as c_uint);
    if fd < 0 {
      return Err(JournalError::FileNotFound(PathBuf::from_str(path).unwrap(), std::io::Error::last_os_error()));
    }
    if lseek(fd, (size - 1) as _, SEEK_SET) == -1 {
      return Err(io_error(path, "failed to stretch for page"));
    }
    // std::thread::sleep(std::time::Duration::from_secs(1));
    let empty = CString::default();
    if write(fd, empty.as_ptr() as _, 1) == -1 {
      close(fd);
      return Err(io_error(path, "unable to write for page"));
    }

    /*
     * MAP_FIXED is dup2 for memory mappings, and it's useful in exactly the same situations where dup2 is useful for file
     * descriptors: when you want to perform a replace operation that atomically reassigns a resource identifier (memory
     * range in the case of MAP_FIXED, or fd in the case of dup2) to refer to a new resource without the possibility of
     * races where it might get reassigned to something else if you first released the old resource then attempted to
     * regain it for the new resource.
     */

    let prot = PROT_READ | PROT_WRITE;

    #[cfg(not(target_os = "linux"))]
    let map_flags = MAP_SHARED;
    #[cfg(target_os = "linux")]
    let map_flags = MAP_SHARED | MAP_POPULATE;
    let buffer = mmap(ptr::null_mut(), size, prot, map_flags, fd, 0);

    if buffer == MAP_FAILED {
      close(fd);
      return Err(io_error(path, "Error mapping file to buffer"));
    }

    if !lazy && madvise(buffer, size, MADV_RANDOM) != 0 && mlock(buffer, size) != 0 {
      munmap(buffer, size);
      close(fd);
      return Err(io_error(path, "failed to lock memory for page"));
    }

    close(fd);
    info!("alloc mmap write {:?}", p(buffer));
    let _ = ptr::write(buffer as *mut u8, 0);

    Ok(buffer as _)
  }
}

fn load_mmap_buffer_r(path: &str, size: usize, lazy: bool) -> Result<*mut u8> {
  unsafe {
    let file_path = CString::new(path).unwrap();
    let fd = open(file_path.as_ptr(), O_RDONLY, S_IRUSR as c_uint);
    if fd < 0 {
      return Err(JournalError::FileNotFound(PathBuf::from_str(path).unwrap(), std::io::Error::last_os_error()));
    }
    if !lazy {
      let file_len = lseek(fd, 0, SEEK_END);
      if (file_len as usize) < size {
        close(fd);
        return Err(JournalError::Initializing(PathBuf::from_str(path).unwrap()));
      }

      // if lseek(fd, size as _, SEEK_SET) == -1 {
      //   return Err(io_error(path, "failed to stretch for page"));
      // }
    }

    /*
     * MAP_FIXED is dup2 for memory mappings, and it's useful in exactly the same situations where dup2 is useful for file
     * descriptors: when you want to perform a replace operation that atomically reassigns a resource identifier (memory
     * range in the case of MAP_FIXED, or fd in the case of dup2) to refer to a new resource without the possibility of
     * races where it might get reassigned to something else if you first released the old resource then attempted to
     * regain it for the new resource.
     */

    let prot = PROT_READ;

    #[cfg(not(target_os = "linux"))]
    let map_flags = MAP_SHARED;
    #[cfg(target_os = "linux")]
    let map_flags = MAP_SHARED | MAP_POPULATE;
    let buffer = mmap(ptr::null_mut(), size, prot, map_flags, fd, 0);

    if buffer == MAP_FAILED {
      close(fd);
      return Err(io_error(path, "Error mapping file to buffer"));
    }

    if !lazy && madvise(buffer, size, MADV_RANDOM) != 0 && mlock(buffer, size) != 0 {
      munmap(buffer, size);
      close(fd);
      return Err(io_error(path, "failed to lock memory for page"));
    }

    let _ = ptr::read(buffer as *const u8);
    close(fd);
    info!("alloc mmap read {:?}", p(buffer));

    Ok(buffer as _)
  }
}

pub fn release_mmap_buffer(address: *mut u8, size: usize, lazy: bool) -> bool {
  info!("release mmap {:?}", p(address));
  unsafe {
    let buffer: *mut c_void = address as _;
    if !lazy && munlock(buffer, size) != 0 {
      return false;
    }

    if munmap(buffer, size) != 0 {
      return false;
    }

    true
  }
}

#[inline(always)]
fn io_error(path: &str, msg: &str) -> JournalError {
  JournalError::OpenIOError(PathBuf::from_str(path).unwrap(), msg.to_string(), std::io::Error::last_os_error())
}
use std::fs::OpenOptions;
use std::io;
use std::io::{Seek, SeekFrom};
use std::path::PathBuf;
use std::str::FromStr;
use memmap2::{Advice, Mmap, MmapMut};
use crate::error::JournalError;

pub fn load_mmap_mut(path: &str, len: u64) -> crate::error::Result<MmapMut> {
  let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?;
  file.set_len(len as _)?;

  let mmap = unsafe { MmapMut::map_mut(&file)? };
  mmap.advise(Advice::Random)?;
  mmap.lock()?;
  Ok(mmap)
}

pub fn load_mmap(path: &str, len: u64) -> crate::error::Result<Mmap> {
  let mut file = OpenOptions::new().read(true).write(false).create(false).truncate(false).open(path)?;
  let file_len = file.seek(SeekFrom::End(0))?;
  if file_len != len {
    return Err(io_error(path, "failed to lock memory for page"));
  }

  let mmap = unsafe { Mmap::map(&file)? };
  mmap.advise(Advice::Random)?;
  mmap.lock()?;
  Ok((mmap))
}

#[inline(always)]
pub fn repr_off_as<T>(ptr: *const u8, offset: usize) -> &'static T {
  unsafe {
    &*(ptr.add(offset) as *const T)
  }
}

#[inline(always)]
pub fn repr_off_as_mut<T>(ptr: *mut u8, offset: usize) -> &'static mut T {
  unsafe {
    &mut *(ptr.add(offset) as *mut T)
  }
}

#[inline(always)]
fn io_error(path: &str, msg: &str) -> JournalError {
  JournalError::OpenIOError(PathBuf::from_str(path).unwrap(), msg.to_string(), std::io::Error::last_os_error())
}
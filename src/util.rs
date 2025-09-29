use std::fmt;

pub const MB: usize = 1024 * 1024;

#[inline(always)]
pub fn ref_mut<'a, T>(ptr: *mut T) -> &'a mut T {
  unsafe {
    &mut *ptr
  }
}

#[inline(always)]
pub fn ref_im<'a, T>(ptr: *mut T) -> &'a T {
  unsafe {
    & *ptr
  }
}

#[inline(always)]
pub(crate) fn p<T>(ptr: *mut T) -> PtrInfo {
  PtrInfo(ptr as _)
}

#[derive(Copy, Clone)]
pub(crate) struct PtrInfo(usize);

impl fmt::Debug for PtrInfo {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{:p}", self.0 as *mut u8)
  }
}
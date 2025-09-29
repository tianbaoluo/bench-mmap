use std::fmt;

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
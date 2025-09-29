use std::ptr;
use std::ptr::slice_from_raw_parts;
use std::sync::atomic::{AtomicU32, Ordering};
use zerocopy_derive::{FromBytes, IntoBytes, KnownLayout};
use crate::util::{ref_im, ref_mut};

pub const MASTER_JSON: u32 = 1;
pub(crate) const PAGE_END: u32 = 10000;
pub(crate) const FRAME_HEADER_SIZE: u32 = size_of::<FrameHeader>() as _;

#[derive(KnownLayout, FromBytes, IntoBytes)]
#[repr(C)]
pub struct FrameHeader {
  // total frame length (including header and data body)
  pub length: u32,
  // msg type of the data in frame
  pub msg_type: u32,
  // trigger time for this frame, use for latency stats
  pub trigger_time: i64,
}

impl FrameHeader {
  #[inline(always)]
  pub fn has_data(&self) -> bool {
    unsafe {
      // (ptr::read_volatile(&self.msg_type) > 0) & (ptr::read_volatile(&self.length) > 0)
      // ptr::read_volatile(&self.length) > 0
      ptr::read_volatile(&self.msg_type) > 0
    }
    // (self.msg_type > 0) & (self.length > 0)
    // self.length > 0
  }

  #[inline(always)]
  pub fn send(&mut self, msg_type: u32, len: u32) {
    self.length = len;
    // self.msg_type = msg_type;
    unsafe {
      ptr::write_volatile(&mut self.msg_type, msg_type);
      // ptr::write_volatile(&mut self.length, len);
    }
  }
}

// impl FrameHeader {
//   #[inline(always)]
//   pub(crate) fn length(&self) -> u32 {
//     self.length.load(Ordering::Relaxed)
//   }
//
//   #[inline(always)]
//   pub(crate) fn msg_type(&self) -> u32 {
//     self.msg_type.load(Ordering::Acquire)
//   }
// }

#[repr(transparent)]
pub struct Frame {
  pub(crate) header: *mut FrameHeader,
}

impl Frame {
  pub fn new_uninit() -> Self {
    Frame {
      header: ptr::null_mut(),
    }
  }

  #[inline(always)]
  pub(crate) fn header(&self) -> &FrameHeader {
    unsafe { &(*self.header) }
  }

  #[inline(always)]
  pub(crate) fn header_mut(&mut self) -> &mut FrameHeader {
    ref_mut(self.header)
  }

  #[inline(always)]
  pub fn has_data(&self) -> bool {
    let header = self.header();
    header.length > 0 && header.msg_type > 0
  }

  #[inline(always)]
  fn address(&self) -> *mut u8 {
    self.header as *mut u8
  }

  #[inline(always)]
  pub fn read_raw(&self) -> &[u8] {
    let length = self.header().length - FRAME_HEADER_SIZE;
    unsafe {
      let data_address = (self.header as *const u8).add(FRAME_HEADER_SIZE as _);
      &(*slice_from_raw_parts(data_address, length as _))
    }
  }

  #[inline(always)]
  pub fn read<T>(&self) -> &T {
    unsafe {
      let data_address = (self.header as *const u8).add(FRAME_HEADER_SIZE as _) as *const T;
      &(*data_address)
    }
  }

  #[inline(always)]
  pub fn read_slice<T>(&self, offset: usize, len: usize) -> &[T] {
    unsafe {
      let data_address = (self.header as *const u8).add(offset + FRAME_HEADER_SIZE as usize) as *const T;
      &*slice_from_raw_parts(data_address, len)
    }
  }

  #[inline(always)]
  pub(crate) fn data_address(&self) -> *mut u8 {
    unsafe {
      (self.header as *mut u8).add(FRAME_HEADER_SIZE as _)
    }
  }

  #[inline(always)]
  pub(crate) fn copy_data<T>(&mut self, data_len: usize, data: &T) {
    unsafe {
      let data_address = (self.header as *mut u8).add(FRAME_HEADER_SIZE as _);
      ptr::copy_nonoverlapping(data as *const T as *const u8, data_address, data_len);
    }
  }

  #[inline(always)]
  pub(crate) fn copy_data_ext<H, T>(&mut self, header_len: usize, header: &H, slice_len: usize, data_slice: &[T]) {
    unsafe {
      let data_address = (self.header as *mut u8).add(FRAME_HEADER_SIZE as _);
      ptr::copy_nonoverlapping(header as *const H as *const u8, data_address, header_len);
      ptr::copy_nonoverlapping(data_slice.as_ptr() as *const u8, data_address.add(header_len), slice_len);
    }
  }

  #[inline(always)]
  pub(crate) fn copy_raw(&mut self, data_len: usize, data: &[u8]) {
    unsafe {
      let data_address = (self.header as *mut u8).add(FRAME_HEADER_SIZE as _);
      ptr::copy_nonoverlapping(data.as_ptr(), data_address, data_len);
    }
  }

  #[inline(always)]
  pub(crate) fn move_to_next(&mut self) {
    let frame_length = ref_im(self.header).length;
    // println!("move_to_next: frame-length: {}", frame_length);
    unsafe {
      self.header = (self.header as *mut u8).add(frame_length as _) as _;
    }
  }

  #[inline(always)]
  pub(crate) fn reset(&mut self) {
    unsafe {
      libc::memset(self.header as _, 0, FRAME_HEADER_SIZE as _);
    }
  }
}
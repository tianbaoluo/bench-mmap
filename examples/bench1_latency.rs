use std::env;
use std::hint::spin_loop;
use std::sync::{atomic, Arc};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;
use core_affinity::CoreId;
use event_listener::{Event, Listener};
use iceoryx2::prelude::{ipc, NodeBuilder, ZeroCopySend};
use spdlog::{info, Level, LevelFilter, Logger};
use spdlog::sink::{StdStreamSink, AsyncPoolSink};
use zerocopy_derive::{FromBytes, Immutable, IntoBytes, KnownLayout};
use bench_mmap::latency_stat::{LatencyData, LatencyStat};
use bench_mmap::{now_ns, now_us, pause};
use bench_mmap::frame::FrameHeader;
use bench_mmap::mmap::{RMMap, WMMap};
use bench_mmap::util::MB;

#[derive(Debug, KnownLayout, Immutable, FromBytes, IntoBytes)]
#[repr(C, packed)]
struct Test {
  t: i128,
  a: [f64; 3],
  b: [f64; 3],
}

#[derive(KnownLayout, FromBytes, IntoBytes)]
#[repr(C)]
struct Sample {
  header: FrameHeader,
  frame: Test,
}

const SAMPLE_LEN: usize = size_of::<Sample>();

unsafe impl ZeroCopySend for Test {
  unsafe fn type_name() -> &'static str {
   "test"
  }
}

const ROUND: usize = 100_000;

const PING_PATH: &'static str = ".data/ping";
const PONG_PATH: &'static str = ".data/pong";
const PAGE_SIZE: usize = 128 * MB;

#[repr(C)]
struct PageHeader {
  position: AtomicU64,
  _pad: [u64; 7],
}

impl PageHeader {
  #[inline(always)]
  fn update_pos(&self, pos: usize) {
    self.position.store(pos as _, Ordering::Release);
  }

  #[inline(always)]
  fn get_pos(&self) -> usize {
    self.position.load(Ordering::Acquire) as usize
  }
}

const PAGE_LEN: usize = size_of::<PageHeader>();

fn main() -> anyhow::Result<()> {
  let console_sink = Arc::new(StdStreamSink::builder().stdout().build()?);

  // AsyncPoolSink is a combined sink which wraps other sinks
  let async_pool_sink = Arc::new(AsyncPoolSink::builder().sink(console_sink).build()?);

  let async_logger = Arc::new(
    Logger::builder()
      .sink(async_pool_sink)
      .flush_level_filter(LevelFilter::MoreSevereEqual(Level::Info))
      .build()?,
  );
  spdlog::set_default_logger(async_logger);

  let ping_wmem = WMMap::load_mmap_buffer(PING_PATH, PAGE_SIZE)?;
  let pong_wmem = WMMap::load_mmap_buffer(PONG_PATH, PAGE_SIZE)?;

  let start_signal = Arc::new(Event::new());

  let ping_task = {
    let flight_ping_wmem = ping_wmem.to_flight();
    let start_signal = start_signal.listen();
    std::thread::spawn(move || {
      let res = core_affinity::set_for_current( CoreId { id: 6 });

      let mut latency_stat = LatencyStat::with_max(1000_000);
      let mut latency_data = LatencyData::new();

      let ping_wmem = WMMap::from_flight(flight_ping_wmem);
      let pong_rmem = RMMap::load_mmap_buffer(PONG_PATH, PAGE_SIZE).unwrap();
      let mut ping_pos = PAGE_LEN;
      let mut pong_pos = 0;
      // ping_wmem.repr_as::<PageHeader>().update_pos(ping_pos);

      // wait writer
      info!("[ping] wait start");
      start_signal.wait();


      let mut num = 0;
      while num < ROUND {
        let curr_ns = now_ns();
        unsafe {
          let curr_us = (curr_ns / 1000) as i64;
          let sample = ping_wmem.repr_off_as::<Sample>(ping_pos);
          let data = &mut sample.frame;
          data.t = curr_ns;
          data.a[0] = 0.1;
          data.b[0] = 1.1;

          let header = &mut sample.header;
          header.gen_time = curr_us;
          header.trigger_time = curr_us;
          header.length.store(SAMPLE_LEN as u32, Ordering::Relaxed);
          header.msg_type.store(1, Ordering::Release);
          ping_wmem.repr_off_as::<PageHeader>(0).update_pos(ping_pos);
          ping_pos += SAMPLE_LEN;
        }

        let pong_header = pong_rmem.repr_as::<PageHeader>();
        while pong_header.get_pos() <= pong_pos {
          spin_loop();
        }
        pong_pos = pong_header.get_pos();

        let pong_frame = pong_rmem.repr_off_as::<Sample>(pong_pos);
        if num >= 100 {
          let curr_ns = now_ns();
          let latency_us = curr_ns - pong_frame.frame.t;
          latency_stat.record_latency(latency_us as _);
        }

        num += 1;

        spin_loop();
      }

      latency_stat.evaluate(&mut latency_data);
      info!("ping-task bind cpu: {}\n{}", res, latency_data);
    })
  };

  let pong_task = {
    let flight_pong_wmem = pong_wmem.to_flight();
    let start_signal = start_signal.listen();
    std::thread::spawn(move || {
      let res = core_affinity::set_for_current( CoreId { id: 7 });

      let pong_wmem = WMMap::from_flight(flight_pong_wmem);
      let ping_rmem = RMMap::load_mmap_buffer(PING_PATH, PAGE_SIZE).unwrap();
      let mut ping_pos = 0;
      let mut pong_pos = PAGE_LEN;

      // pong_wmem.repr_as::<PageHeader>().update_pos(pong_pos);

      // wait writer
      info!("[pong] wait start");
      start_signal.wait();

      let mut num = 0;
      while num < ROUND {
        let ping_header = ping_rmem.repr_as::<PageHeader>();
        while ping_header.get_pos() <= ping_pos {
          spin_loop();
        }
        ping_pos = ping_header.get_pos();
        // println!("got ping-pos={}", ping_pos);

        let ping_frame = ping_rmem.repr_off_as::<Sample>(ping_pos);
        // while ping_frame.header.msg_type.load(Ordering::Acquire) == 0 {
        //   spin_loop();
        // }
        let ping_data = &ping_frame.frame;
        // println!("got ping-pos={} ping-data={:?}", ping_pos, ping_data);
        let curr_us = now_us();
        // write pong
        let sample = pong_wmem.repr_off_as::<Sample>(pong_pos);
        let data = &mut sample.frame;
        data.t = ping_data.t;
        data.a[0] = 0.1;
        data.b[0] = 1.1;

        let header = &mut sample.header;
        header.gen_time = curr_us;
        header.trigger_time = curr_us;
        header.length.store(SAMPLE_LEN as u32, Ordering::Relaxed);
        header.msg_type.store(1, Ordering::Release);
        pong_wmem.repr_as::<PageHeader>().update_pos(pong_pos);
        pong_pos += SAMPLE_LEN;

        num += 1;

        spin_loop();
      }
    })
  };

  std::thread::sleep(Duration::from_secs(2));
  start_signal.notify(10);

  ping_task.join().unwrap();
  pong_task.join().unwrap();

  Ok(())
}
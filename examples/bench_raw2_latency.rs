use std::sync::{atomic, Arc};
use std::sync::atomic::Ordering;
use std::time::Duration;
use core_affinity::CoreId;
use event_listener::{Event, Listener};
use iceoryx2::prelude::{ipc, NodeBuilder, ZeroCopySend};
use memmap2::MmapRaw;
use spdlog::{info, Level, LevelFilter, Logger};
use spdlog::sink::{StdStreamSink, AsyncPoolSink};
use zerocopy_derive::{FromBytes, Immutable, IntoBytes, KnownLayout};
use bench_mmap::latency_stat::{LatencyData, LatencyStat};
use bench_mmap::{now_ns, now_us, pause};
use bench_mmap::frame::FrameHeader;
use bench_mmap::mmap::{RMMap, WMMap};
use bench_mmap::mmap2::{load_mmap, load_mmap_mut, repr_off_as, repr_off_as_mut};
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

const PING_PATH: &'static str = ".data/ping2";
const PONG_PATH: &'static str = ".data/pong2";
const PAGE_SIZE: u64 = 128 * MB as u64;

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

  let mut ping_wmem = MmapRaw::from(load_mmap_mut(PING_PATH, PAGE_SIZE)?);
  let mut pong_wmem = MmapRaw::from(load_mmap_mut(PONG_PATH, PAGE_SIZE)?);

  let start_signal = Arc::new(Event::new());

  let ping_task = {
    let start_signal = start_signal.listen();
    std::thread::spawn(move || {
      let res = core_affinity::set_for_current( CoreId { id: 6 });

      let mut latency_stat = LatencyStat::with_max(1000_000);
      let mut latency_data = LatencyData::new();

      let pong_rmem = MmapRaw::from(load_mmap(PONG_PATH, PAGE_SIZE).unwrap());
      let mut ping_pos = 0;
      let  mut pong_pos = 0;

      // wait writer
      atomic::compiler_fence(Ordering::Release);
      info!("[ping] wait start");
      start_signal.wait();

      let ping_ptr = ping_wmem.as_mut_ptr();
      let pong_ptr = pong_rmem.as_ptr();

      let mut num = 0;
      while num < ROUND {
        let curr_ns = now_ns();
        unsafe {
          let curr_us = (curr_ns / 1000) as i64;
          let sample = repr_off_as_mut::<Sample>(ping_ptr, ping_pos);
          let data = &mut sample.frame;
          data.t = curr_ns;
          data.a[0] = 0.1;
          data.b[0] = 1.1;

          let header = &mut sample.header;
          header.gen_time = curr_us;
          header.trigger_time = curr_us;
          header.length.store(SAMPLE_LEN as u32, Ordering::Relaxed);
          header.msg_type.store(1, Ordering::Release);
          ping_pos += SAMPLE_LEN;
        }

        let pong_frame = repr_off_as::<Sample>(pong_ptr, pong_pos);
        loop {
          if pong_frame.header.msg_type.load(Ordering::Acquire) == 1 {
            if num >= 100 {
              let curr_ns = now_ns();
              let latency_us = curr_ns - pong_frame.frame.t;
              latency_stat.record_latency(latency_us as _);
            }

            num += 1;
            pong_pos += SAMPLE_LEN;
            break;
          }
        }

        pause();
      }

      latency_stat.evaluate(&mut latency_data);
      info!("ping-task bind cpu: {}\n{}", res, latency_data);
    })
  };

  let pong_task = {
    let start_signal = start_signal.listen();
    std::thread::spawn(move || {
      let res = core_affinity::set_for_current( CoreId { id: 7 });

      let ping_rmem = MmapRaw::from(load_mmap(PING_PATH, PAGE_SIZE).unwrap());
      let mut ping_pos = 0;
      let  mut pong_pos = 0;

      // wait writer
      atomic::compiler_fence(Ordering::Release);
      info!("[pong] wait start");
      start_signal.wait();

      let ping_ptr = ping_rmem.as_ptr();
      let pong_ptr = pong_wmem.as_mut_ptr();

      let mut num = 0;
      while num < ROUND {
        let ping_frame = repr_off_as::<Sample>(ping_ptr, ping_pos);
        loop {
          if ping_frame.header.msg_type.load(Ordering::Acquire) == 1 {
            let ping_data = &ping_frame.frame;
            let curr_us = now_us();
            // write pong
            let sample = repr_off_as_mut::<Sample>(pong_ptr, pong_pos);
            let data = &mut sample.frame;
            data.t = ping_data.t;
            data.a[0] = 0.1;
            data.b[0] = 1.1;

            let header = &mut sample.header;
            header.gen_time = curr_us;
            header.trigger_time = curr_us;
            header.length.store(SAMPLE_LEN as u32, Ordering::Relaxed);
            header.msg_type.store(1, Ordering::Release);
            pong_pos += SAMPLE_LEN;


            num += 1;
            ping_pos += SAMPLE_LEN;
            break;
          }

          pause();
        }
      }
    })
  };

  std::thread::sleep(Duration::from_secs(2));
  start_signal.notify(10);

  ping_task.join().unwrap();
  pong_task.join().unwrap();

  Ok(())
}
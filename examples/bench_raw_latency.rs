use std::ptr;
use std::sync::{atomic, Arc};
use std::sync::atomic::Ordering;
use std::time::Duration;
use core_affinity::CoreId;
use event_listener::{Event, Listener};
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
const SAMPLE_LEN_U32: u32 = SAMPLE_LEN as u32;

const ROUND: usize = 100_000;

const PING_PATH: &'static str = ".data/ping";
const PONG_PATH: &'static str = ".data/pong";
const PAGE_SIZE: usize = 128 * MB;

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
      let mut ping_pos = 0;
      let  mut pong_pos = 0;

      // wait writer
      info!("[ping] wait start");
      start_signal.wait();


      let mut num = 0;
      while num < ROUND {
        let curr_ns = now_ns();
        unsafe {
          let curr_us = (curr_ns / 1000) as i64;
          {
            let sample = ping_wmem.repr_off_as::<Sample>(ping_pos);
            let data = &mut sample.frame;
            data.t = curr_ns;
            data.a[0] = 0.1;
            data.b[0] = 1.1;

            let header = &mut sample.header;
            header.trigger_time = curr_us;
            header.send(1, SAMPLE_LEN_U32);
            // header.length = SAMPLE_LEN as u32;
            // header.msg_type = 1;
          }
          // atomic::fence(Ordering::Release);
          atomic::compiler_fence(Ordering::Release);

          ping_pos += SAMPLE_LEN;
        }

        let pong_frame = pong_rmem.repr_off_as::<Sample>(pong_pos);
        loop {
          // atomic::fence(Ordering::Acquire);
          atomic::compiler_fence(Ordering::Acquire);
          if pong_frame.header.has_data() {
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
    let flight_pong_wmem = pong_wmem.to_flight();
    let start_signal = start_signal.listen();
    std::thread::spawn(move || {
      let res = core_affinity::set_for_current( CoreId { id: 7 });

      let pong_wmem = WMMap::from_flight(flight_pong_wmem);
      let ping_rmem = RMMap::load_mmap_buffer(PING_PATH, PAGE_SIZE).unwrap();
      let mut ping_pos = 0;
      let  mut pong_pos = 0;

      // wait writer
      info!("[pong] wait start");
      start_signal.wait();

      let mut num = 0;
      while num < ROUND {
        let ping_frame = ping_rmem.repr_off_as::<Sample>(ping_pos);
        loop {
          // atomic::fence(Ordering::Acquire);
          atomic::compiler_fence(Ordering::Acquire);
          if ping_frame.header.has_data() {
            let ping_data = &ping_frame.frame;
            let curr_us = now_us();

            {
              // write pong
              let sample = pong_wmem.repr_off_as::<Sample>(pong_pos);
              let data = &mut sample.frame;
              data.t = ping_data.t;
              data.a[0] = 0.1;
              data.b[0] = 1.1;

              let header = &mut sample.header;
              header.trigger_time = curr_us;
              header.send(1, SAMPLE_LEN_U32);
              // header.length = SAMPLE_LEN as u32;
              // header.msg_type = 1;
            }
            // atomic::fence(Ordering::Release);
            atomic::compiler_fence(Ordering::Release);
            pong_pos += SAMPLE_LEN;

            num += 1;
            ping_pos += SAMPLE_LEN;
            break;
          }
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
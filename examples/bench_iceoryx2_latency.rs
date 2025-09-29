use std::env;
use std::sync::Arc;
use std::time::Duration;
use core_affinity::CoreId;
use event_listener::{Event, Listener};
use iceoryx2::prelude::{ipc, NodeBuilder, ZeroCopySend};
use spdlog::{info, Level, LevelFilter, Logger};
use spdlog::sink::{StdStreamSink, AsyncPoolSink};
use zerocopy_derive::{FromBytes, Immutable, IntoBytes, KnownLayout};
use bench_mmap::latency_stat::{LatencyData, LatencyStat};
use bench_mmap::{now_ns, pause};

#[derive(Debug, KnownLayout, Immutable, FromBytes, IntoBytes)]
#[repr(C, packed)]
struct Test {
  t: i128,
  a: [f64; 3],
  b: [f64; 3],
}

unsafe impl ZeroCopySend for Test {
  unsafe fn type_name() -> &'static str {
   "test"
  }
}

const ROUND: usize = 100_000;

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

  let start_signal = Arc::new(Event::new());

  let ping_task = {
    let start_signal = start_signal.listen();
    std::thread::spawn(move || {
      let res = core_affinity::set_for_current( CoreId { id: 6 });

      let mut latency_stat = LatencyStat::with_max(1000_000);
      let mut latency_data = LatencyData::new();

      let ping_node = NodeBuilder::new().create::<ipc::Service>().unwrap();
      let ping_ps = ping_node.service_builder(&"ping".try_into().unwrap())
        .publish_subscribe::<Test>()
        .open_or_create().unwrap();
      let ping_pub = ping_ps.publisher_builder().create().unwrap();

      let pong_node = NodeBuilder::new().create::<ipc::Service>().unwrap();
      let pong_ps = pong_node.service_builder(&"pong".try_into().unwrap())
        .publish_subscribe::<Test>()
        .open_or_create().unwrap();

      let pong_sub = pong_ps.subscriber_builder().create().unwrap();

      // wait writer
      info!("[ping] wait start");
      start_signal.wait();


      let mut num = 0;
      while num < ROUND {
        let curr_ns = now_ns();
        unsafe {
          let curr_us = (curr_ns / 1000) as i64;
          let mut sample = ping_pub.loan_uninit().unwrap().assume_init();
          sample.t = curr_ns;
          sample.a[0] = 0.1;
          sample.b[0] = 1.1;
          sample.send().unwrap();
        }
        loop {
          if let Some(sample) = pong_sub.receive().unwrap() {
            if num >= 100 {
              let curr_ns = now_ns();
              let latency_us = curr_ns - sample.t;
              latency_stat.record_latency(latency_us as _);
            }

            num += 1;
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

      let ping_node = NodeBuilder::new().create::<ipc::Service>().unwrap();
      let ping_ps = ping_node.service_builder(&"ping".try_into().unwrap())
        .publish_subscribe::<Test>()
        .open_or_create().unwrap();
      let ping_sub = ping_ps.subscriber_builder().create().unwrap();

      let pong_node = NodeBuilder::new().create::<ipc::Service>().unwrap();
      let pong_ps = pong_node.service_builder(&"pong".try_into().unwrap())
        .publish_subscribe::<Test>()
        .open_or_create().unwrap();

      let pong_pub = pong_ps.publisher_builder().create().unwrap();

      // wait writer
      info!("[pong] wait start");
      start_signal.wait();

      let mut num = 0;
      while num < ROUND {
        if let Some(frame) = ping_sub.receive().unwrap() {
          unsafe {
            let mut sample = pong_pub.loan_uninit().unwrap().assume_init();
            sample.t = frame.t;
            sample.a[0] = 0.1;
            sample.b[0] = 1.1;
            sample.send().unwrap();
          }
          num += 1;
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
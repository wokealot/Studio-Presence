//! Isolated, single-threaded benchmark of authenticated activity routing.
//! Run with cargo run --release --example route_bench.
//! Allocation totals count requested bytes, not resident memory.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use studio_presence::app::Core;
use studio_presence::config::{Config, Paths};
use studio_presence::http::Request;
use studio_presence::server::route;

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
// SAFETY: forwards every request unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(size, Relaxed);
        unsafe { System.realloc(ptr, layout, size) }
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;

fn main() {
    let config = Config { enabled: true, setup_complete: true, ..Config::default() };
    let token = "a".repeat(64);
    let auth = format!("Bearer {token}");
    let core = Core::new(Paths::in_dir(&std::env::temp_dir().join("studio-route-bench")), config, Some(token));
    let headers = [("Host", "localhost:47821"), ("Authorization", &auth), ("Content-Type", "application/json")];
    let connect = Request::new(
        "POST",
        "/v1/session/connect",
        &headers,
        br#"{"protocol":1,"plugin_version":"0.2.6","place":{"place_id":1,"place_name":"Example"}}"#,
    );
    let now = Instant::now();
    let response = route(&core, &connect, now);
    assert_eq!(response.status, 200);
    let body: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    let id = body["session_id"].as_str().unwrap();
    let body = format!(
        r#"{{"session_id":"{id}","activity":{{"kind":"script","active":true,"script":{{"name":"Example","class":"ModuleScript","line":30,"column":12,"total_lines":100,"editing":true}}}}}}"#
    );
    let request = Request::new("POST", "/v1/session/activity", &headers, body.as_bytes());
    let mut step = 1;
    for _ in 0..5 {
        let before_allocs = ALLOCS.load(Relaxed);
        let before_bytes = BYTES.load(Relaxed);
        let start = Instant::now();
        for _ in 0..10000 {
            let response = route(&core, &request, now + Duration::from_millis(step * 100));
            assert_eq!(response.status, 200);
            std::hint::black_box(response);
            step += 1;
        }
        let elapsed = start.elapsed();
        println!(
            "allocations/request: {:.2}; allocation bytes/request: {:.2}; ns/request: {:.2}",
            (ALLOCS.load(Relaxed) - before_allocs) as f64 / 10000.0,
            (BYTES.load(Relaxed) - before_bytes) as f64 / 10000.0,
            elapsed.as_nanos() as f64 / 10000.0
        );
    }
}

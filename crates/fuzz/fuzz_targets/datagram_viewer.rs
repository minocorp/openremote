#![no_main]

#[path = "../harness/datagram_viewer.rs"]
mod harness;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    harness::run(data);
});

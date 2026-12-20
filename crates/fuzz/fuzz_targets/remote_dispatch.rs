#![no_main]

#[path = "../harness/remote_dispatch.rs"]
mod harness;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    harness::run(data);
});

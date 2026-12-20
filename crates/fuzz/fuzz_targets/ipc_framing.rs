#![no_main]

#[path = "../harness/ipc_framing.rs"]
mod harness;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    harness::run(data);
});

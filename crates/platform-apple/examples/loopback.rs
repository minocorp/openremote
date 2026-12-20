#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    use std::{io::Write, time::Duration};

    use openremote_platform_apple::bench::{self, LoopbackSettings, Source, Spread};

    let mut out = std::io::stdout().lock();
    let display = bench::main_display();
    let sources = if bench::screen_permission() {
        vec![Source::Screen, Source::Synthetic]
    } else {
        writeln!(
            out,
            "Screen Recording permission is missing: measuring synthetic IOSurface frames only"
        )?;
        vec![Source::Synthetic]
    };
    let row = |spread: Spread| format!("{:>6} {:>6}", spread.p50_us, spread.p95_us);
    writeln!(
        out,
        "{:<9} {:<5} {:<7} {:<10} {:>6} {:<11} {:>13} {:>13} {:>13} {:>13}",
        "source",
        "codec",
        "request",
        "size",
        "frames",
        "actual",
        "cap->enc p50/p95",
        "encode",
        "decode",
        "present"
    )?;
    for source in sources {
        for (codec, chroma, bit_depth) in bench::ladder() {
            let settings = LoopbackSettings {
                display,
                codec,
                chroma,
                bit_depth,
                fps: 60,
                bitrate: 40_000_000,
                duration: Duration::from_secs(10),
                source,
            };
            match bench::loopback(&settings) {
                Ok(report) => writeln!(
                    out,
                    "{:<9} {:<5} {:<7} {:<10} {:>6} {:<11} {} {} {} {}",
                    format!("{source:?}"),
                    format!("{codec:?}"),
                    format!("{chroma:?}/{bit_depth}"),
                    format!("{}x{}", report.size.w, report.size.h),
                    report.frames,
                    format!("{:?}/{}", report.chroma, report.bit_depth.unwrap_or(0)),
                    row(report.capture_to_encoded),
                    row(report.encode),
                    row(report.decode),
                    row(report.present),
                )?,
                Err(error) => writeln!(out, "{source:?} {codec:?} {chroma:?}/{bit_depth}: {error}")?,
            }
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}

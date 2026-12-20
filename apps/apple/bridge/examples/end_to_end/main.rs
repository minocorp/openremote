#[cfg(target_os = "macos")]
mod daemon;
#[cfg(target_os = "macos")]
mod network;
#[cfg(target_os = "macos")]
mod run;
#[cfg(target_os = "macos")]
mod window;

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    run::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {}

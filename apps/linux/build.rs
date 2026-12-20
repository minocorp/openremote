use std::{env, error::Error, fs, io::Write, path::PathBuf};

const ROOT: &str = "openremote/ui/v1/ui.proto";

fn main() -> Result<(), Box<dyn Error>> {
    let protos = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../proto");
    writeln!(std::io::stdout(), "cargo:rerun-if-changed={}", protos.display())?;
    let mut compiler = protox::Compiler::new([&protos])?;
    compiler.include_imports(true);
    compiler.open_file(ROOT)?;
    let out = PathBuf::from(env::var("OUT_DIR")?).join("ui.bin");
    fs::write(out, compiler.encode_file_descriptor_set())?;
    Ok(())
}

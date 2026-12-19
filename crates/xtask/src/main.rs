use std::{env, path::PathBuf, process::Command};

mod dev;
mod package;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    match env::args().nth(1).as_deref() {
        Some("dev") => dev::watch(&root)?,
        Some("package") if cfg!(windows) => package::run(&root)?,
        Some("package") => return Err("Windows packaging requires the Windows toolchain".into()),
        _ => return Err("usage: cargo xtask <dev|package>".into()),
    }
    Ok(())
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

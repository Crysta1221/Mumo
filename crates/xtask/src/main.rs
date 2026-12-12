use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

mod dev;

const WORKER_TARGET: &str = "i686-pc-windows-msvc";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    match env::args().nth(1).as_deref() {
        Some("dev") => dev::watch(&root)?,
        Some("worker") if cfg!(windows) => build_worker(&root, &root.join("target/debug/tts"))?,
        Some("package") if cfg!(windows) => package(&root)?,
        Some("worker" | "package") => return Err("Windows packaging requires the Windows toolchain".into()),
        _ => return Err("usage: cargo xtask <dev|worker|package>".into()),
    }
    Ok(())
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

fn build_worker(root: &Path, tts: &Path) -> io::Result<()> {
    run(cargo().current_dir(root).args([
        "build", "--locked", "--release", "-p", "mumo-tts-com", "--target", WORKER_TARGET,
    ]).arg("--target-dir").arg(root.join("target")))?;
    fs::create_dir_all(tts)?;
    fs::copy(root.join("target").join(WORKER_TARGET).join("release/mumo-tts-com.exe"), tts.join("mumo-tts-com-x86.exe"))?;
    Ok(())
}

fn package(root: &Path) -> io::Result<()> {
    if !cfg!(target_arch = "x86_64") {
        return Err(io::Error::other("Mumo Setup requires an x64 Windows host"));
    }
    run(cargo().current_dir(root).args(["build", "--locked", "--release", "-p", "mumo-app", "--target-dir"]).arg(root.join("target")))?;
    let stage = root.join("target/release");
    build_worker(root, &stage.join("tts"))?;
    let version = env!("CARGO_PKG_VERSION");
    let setup = "installer/Mumo.Setup";
    run(Command::new("dotnet").current_dir(root).args(["restore", setup, "--locked-mode"]))?;
    // WiX's XML reader cannot parse verbatim Windows paths from canonicalize().
    run(Command::new("dotnet")
        .current_dir(root)
        .args(["run", "--project", setup, "--no-restore", "--configuration", "Release", "--"])
        .args(["--app-exe", "target/release/mumo.exe"])
        .args(["--version", version, "--output"])
        .arg(format!("installer/output/Mumo_{version}_x64-setup.exe")))
}

fn run(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("{} failed with {status}", command.get_program().to_string_lossy()))) }
}

use std::{
    env, io,
    path::{Path, PathBuf},
    process::Command,
};

mod dev;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    match env::args().nth(1).as_deref() {
        Some("dev") => dev::watch(&root)?,
        Some("package") if cfg!(windows) => package(&root)?,
        Some("package") => return Err("Windows packaging requires the Windows toolchain".into()),
        _ => return Err("usage: cargo xtask <dev|package>".into()),
    }
    Ok(())
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

fn package(root: &Path) -> io::Result<()> {
    if !cfg!(target_arch = "x86_64") {
        return Err(io::Error::other("Mumo Setup requires an x64 Windows host"));
    }
    run(cargo()
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "mumo-app",
            "--target-dir",
        ])
        .arg(root.join("target")))?;
    let version = env!("CARGO_PKG_VERSION");
    let setup = "installer/Mumo.Setup";
    run(Command::new("dotnet")
        .current_dir(root)
        .args(["restore", setup, "--locked-mode"]))?;
    // WiX's XML reader cannot parse verbatim Windows paths from canonicalize().
    run(Command::new("dotnet")
        .current_dir(root)
        .args([
            "run",
            "--project",
            setup,
            "--no-restore",
            "--configuration",
            "Release",
            "--",
        ])
        .args(["--app-exe", "target/release/mumo.exe"])
        .args(["--version", version, "--output"])
        .arg(format!("installer/output/Mumo_{version}_x64-setup.exe")))
}

fn run(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} failed with {status}",
            command.get_program().to_string_lossy()
        )))
    }
}

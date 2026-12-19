use std::{io, path::Path, process::Command};

pub(super) fn run(root: &Path) -> io::Result<()> {
    if !cfg!(target_arch = "x86_64") {
        return Err(io::Error::other("Mumo Setup requires an x64 Windows host"));
    }
    run_command(
        super::cargo()
            .current_dir(root)
            .args([
                "build",
                "--locked",
                "--release",
                "-p",
                "mumo-app",
                "--target-dir",
            ])
            .arg(root.join("target")),
    )?;
    let version = env!("CARGO_PKG_VERSION");
    let setup = "installer/Mumo.Setup";
    run_command(Command::new("dotnet").current_dir(root).args([
        "restore",
        setup,
        "--locked-mode",
    ]))?;
    // WiX's XML reader cannot parse verbatim Windows paths from canonicalize().
    run_command(
        Command::new("dotnet")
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
            .arg(format!("installer/output/Mumo_{version}_x64-setup.exe")),
    )
}

fn run_command(command: &mut Command) -> io::Result<()> {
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

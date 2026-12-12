use std::{
    fs,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use notify::{Event, RecursiveMode, Watcher};
use serde_json::Value;

const SAVE_DEBOUNCE: Duration = Duration::from_millis(250);

pub(super) fn watch(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let (changed, changes) = mpsc::sync_channel(1);
    let workspace = root.to_owned();
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<Event>| match event {
            Ok(event) if affects_build(&workspace, &event) => {
                let _ = changed.try_send(());
            }
            Ok(_) => {}
            Err(error) => eprintln!("File watcher: {error}"),
        })?;
    watcher.watch(root, RecursiveMode::NonRecursive)?;
    for directory in ["crates", "assets", ".cargo"] {
        watcher.watch(&root.join(directory), RecursiveMode::Recursive)?;
    }

    eprintln!("Watching Mumo sources. Press Ctrl+C to stop.");
    let mut app = RunningApp::default();
    loop {
        if let Some(executable) = build(root)? {
            app.restart(root, &executable)?;
        }
        changes.recv()?;
        while changes.recv_timeout(SAVE_DEBOUNCE).is_ok() {}
    }
}

fn affects_build(root: &Path, event: &Event) -> bool {
    event.need_rescan()
        || (!event.kind.is_access()
            && event.paths.iter().any(|path| {
                let Ok(relative) = path.strip_prefix(root) else {
                    return false;
                };
                if relative.starts_with("assets/branding") {
                    return false;
                }
                let mut parts = relative.iter();
                match parts.next().and_then(|part| part.to_str()) {
                    Some("crates" | "assets" | ".cargo") => {
                        !parts.any(|part| part == "target" || part == ".git")
                    }
                    Some(
                        "Cargo.toml" | "Cargo.lock" | "rust-toolchain.toml" | "rust-toolchain",
                    ) => parts.next().is_none(),
                    _ => false,
                }
            }))
}

fn build(root: &Path) -> io::Result<Option<PathBuf>> {
    let mut cargo = super::cargo()
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "-p",
            "mumo-app",
            "--message-format=json-render-diagnostics",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut executable = None;
    let stdout = cargo.stdout.take().expect("Cargo stdout is piped");
    let result = BufReader::new(stdout).lines().try_for_each(|line| {
        let line = line?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            eprintln!("{line}");
            return Ok::<_, io::Error>(());
        };
        match message["reason"].as_str() {
            Some("compiler-artifact") if message["target"]["name"] == "mumo" => {
                executable = message["executable"].as_str().map(PathBuf::from);
            }
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    eprint!("{rendered}");
                }
            }
            _ => {}
        }
        Ok(())
    });
    let status = cargo.wait()?;
    result?;
    if !status.success() {
        eprintln!("Build failed. Waiting for another save.");
        return Ok(None);
    }
    executable
        .map(Some)
        .ok_or_else(|| io::Error::other("Cargo did not report the Mumo executable"))
}

#[derive(Default)]
struct RunningApp(Option<Child>);

impl RunningApp {
    fn restart(&mut self, root: &Path, executable: &Path) -> io::Result<()> {
        self.stop()?;
        // The running copy leaves Cargo's executable writable during the next build on Windows.
        let dev_executable =
            executable.with_file_name(format!("mumo-dev{}", std::env::consts::EXE_SUFFIX));
        fs::copy(executable, &dev_executable)?;
        self.0 = Some(Command::new(dev_executable).current_dir(root).spawn()?);
        Ok(())
    }

    fn stop(&mut self) -> io::Result<()> {
        if let Some(child) = self.0.as_mut() {
            if child.try_wait()?.is_none() {
                let killed = child.kill();
                if killed.is_err() && child.try_wait()?.is_none() {
                    killed?;
                }
                child.wait()?;
            }
            self.0 = None;
        }
        Ok(())
    }
}

impl Drop for RunningApp {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_setup_and_branding_but_keeps_app_inputs() {
        let root = Path::new("workspace");
        let triggers_build =
            |path: &str| affects_build(root, &Event::default().add_path(root.join(path)));

        assert!(!triggers_build("installer/locales/ja/installer.json"));
        assert!(!triggers_build("assets/branding"));
        assert!(!triggers_build("assets/branding/installer-background.png"));
        assert!(!triggers_build("assets/branding/readme-translation.svg"));
        assert!(triggers_build("assets/icons/app-128.png"));
        assert!(triggers_build("crates/mumo-ui/locales/ja/common.json"));
    }

    #[test]
    fn moving_a_file_out_of_branding_can_affect_the_app() {
        let root = Path::new("workspace");
        let event = Event::default()
            .add_path(root.join("assets/branding/icon.png"))
            .add_path(root.join("assets/icons/app-128.png"));
        assert!(affects_build(root, &event));
    }
}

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
    let _ctrl_guard = platform::CtrlGuard::install(changed.clone());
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
        if platform::stop_requested() {
            break;
        }
        if let Some(executable) = build(root)? {
            if platform::stop_requested() {
                break;
            }
            app.restart(root, &executable)?;
        }
        if platform::stop_requested() || changes.recv().is_err() || platform::stop_requested() {
            break;
        }
        while changes.recv_timeout(SAVE_DEBOUNCE).is_ok() {
            if platform::stop_requested() {
                break;
            }
        }
    }
    app.stop()?;
    Ok(())
}

fn affects_build(root: &Path, event: &Event) -> bool {
    event.need_rescan()
        || (!event.kind.is_access()
            && event.paths.iter().any(|path| {
                let Ok(relative) = path.strip_prefix(root) else {
                    return false;
                };
                if relative.starts_with("assets/branding") || relative.starts_with("crates/xtask") {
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
        if !platform::stop_requested() {
            eprintln!("Build failed. Waiting for another save.");
        }
        return Ok(None);
    }
    executable
        .map(Some)
        .ok_or_else(|| io::Error::other("Cargo did not report the Mumo executable"))
}

#[derive(Default)]
struct RunningApp {
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<platform::ChildJob>,
}

impl RunningApp {
    fn restart(&mut self, root: &Path, executable: &Path) -> io::Result<()> {
        self.stop()?;
        // The running copy leaves Cargo's executable writable during the next build on Windows.
        let dev_executable =
            executable.with_file_name(format!("mumo-dev{}", std::env::consts::EXE_SUFFIX));
        fs::copy(executable, &dev_executable)?;
        let child = Command::new(dev_executable).current_dir(root).spawn()?;
        #[cfg(windows)]
        {
            if self.job.is_none() {
                self.job = platform::ChildJob::new();
            }
            if let Some(job) = self.job.as_ref() {
                job.assign(&child);
            }
        }
        self.child = Some(child);
        Ok(())
    }

    fn stop(&mut self) -> io::Result<()> {
        if let Some(child) = self.child.as_mut() {
            if child.try_wait()?.is_none() {
                let killed = child.kill();
                if killed.is_err() && child.try_wait()?.is_none() {
                    killed?;
                }
                child.wait()?;
            }
            self.child = None;
        }
        Ok(())
    }
}

impl Drop for RunningApp {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

#[cfg(not(windows))]
mod fallback;
#[cfg(not(windows))]
use fallback as platform;

#[cfg(test)]
mod tests;

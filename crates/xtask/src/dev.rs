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
mod platform {
    use std::{
        ffi::c_void,
        mem::{size_of, zeroed},
        os::windows::io::AsRawHandle,
        process::Child,
        ptr,
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
    };

    const CTRL_C_EVENT: u32 = 0;
    const CTRL_BREAK_EVENT: u32 = 1;
    const CTRL_CLOSE_EVENT: u32 = 2;
    const CTRL_LOGOFF_EVENT: u32 = 5;
    const CTRL_SHUTDOWN_EVENT: u32 = 6;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    type HandlerRoutine = unsafe extern "system" fn(ctrl_type: u32) -> i32;

    #[repr(C)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<HandlerRoutine>, add: i32) -> i32;
        fn CreateJobObjectW(job_attributes: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: u32,
            info: *const c_void,
            info_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(object: *mut c_void) -> i32;
    }

    static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
    static WAKE_TX: Mutex<Option<mpsc::SyncSender<()>>> = Mutex::new(None);

    unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> i32 {
        match ctrl_type {
            CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT
            | CTRL_SHUTDOWN_EVENT => {
                STOP_REQUESTED.store(true, Ordering::SeqCst);
                if let Ok(guard) = WAKE_TX.lock()
                    && let Some(tx) = guard.as_ref()
                {
                    let _ = tx.try_send(());
                }
                1
            }
            _ => 0,
        }
    }

    pub(super) fn stop_requested() -> bool {
        STOP_REQUESTED.load(Ordering::SeqCst)
    }

    pub(super) struct CtrlGuard {
        installed: bool,
    }

    impl CtrlGuard {
        pub(super) fn install(wake: mpsc::SyncSender<()>) -> Self {
            STOP_REQUESTED.store(false, Ordering::SeqCst);
            if let Ok(mut guard) = WAKE_TX.lock() {
                *guard = Some(wake);
            }
            let installed = unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), 1) } != 0;
            Self { installed }
        }
    }

    impl Drop for CtrlGuard {
        fn drop(&mut self) {
            if self.installed {
                unsafe {
                    SetConsoleCtrlHandler(Some(ctrl_handler), 0);
                }
            }
            if let Ok(mut guard) = WAKE_TX.lock() {
                *guard = None;
            }
        }
    }

    pub(super) struct ChildJob {
        handle: *mut c_void,
    }

    impl ChildJob {
        pub(super) fn new() -> Option<Self> {
            let handle = unsafe { CreateJobObjectW(ptr::null_mut(), ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let mut info: JobObjectExtendedLimitInformation = unsafe { zeroed() };
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast::<c_void>(),
                    size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if ok == 0 {
                unsafe {
                    CloseHandle(handle);
                }
                return None;
            }
            Some(Self { handle })
        }

        pub(super) fn assign(&self, child: &Child) {
            unsafe {
                AssignProcessToJobObject(self.handle, child.as_raw_handle());
            }
        }
    }

    impl Drop for ChildJob {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use std::sync::mpsc;

    pub(super) fn stop_requested() -> bool {
        false
    }

    pub(super) struct CtrlGuard;

    impl CtrlGuard {
        pub(super) fn install(_wake: mpsc::SyncSender<()>) -> Self {
            Self
        }
    }
}

#[cfg(test)]
mod tests;

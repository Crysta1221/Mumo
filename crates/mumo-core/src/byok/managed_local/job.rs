//! Starts the managed server inside its job so even a crash during launch cannot orphan it.

use std::{
    ffi::{OsStr, OsString},
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    process::Command,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_TIMEOUT},
        System::{
            JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
                DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, INFINITE,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTUPINFOEXW,
                UpdateProcThreadAttribute, WaitForSingleObject,
            },
        },
    },
    core::{PCWSTR, PWSTR, Result},
};

pub(super) struct ServerProcess {
    job: OwnedHandle,
    process: OwnedHandle,
}

// The attribute list must remain aligned and allocated until CreateProcessW returns.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new(job: &HANDLE) -> Result<Self> {
        let mut size = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
            let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), 1, None, &mut size)?;
            let attrs = Self(storage);
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                Some(std::ptr::from_ref(job).cast()),
                size_of::<HANDLE>(),
                None,
                None,
            )?;
            Ok(attrs)
        }
    }

    fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
    }
}

fn command_line(command: &Command) -> Vec<u16> {
    let mut line = Vec::new();
    for arg in std::iter::once(command.get_program()).chain(command.get_args()) {
        if !line.is_empty() {
            line.push(u16::from(b' '));
        }
        line.push(u16::from(b'"'));
        let mut slashes = 0;
        for ch in arg.encode_wide() {
            if ch == u16::from(b'\\') {
                slashes += 1;
                continue;
            }
            let count = if ch == u16::from(b'"') {
                slashes * 2 + 1
            } else {
                slashes
            };
            line.extend(std::iter::repeat_n(u16::from(b'\\'), count));
            line.push(ch);
            slashes = 0;
        }
        line.extend(std::iter::repeat_n(u16::from(b'\\'), slashes * 2));
        line.push(u16::from(b'"'));
    }
    line.push(0);
    line
}

fn environment(key: &str) -> Vec<u16> {
    let mut vars: Vec<_> = std::env::vars_os()
        .filter(|(name, _)| {
            !name
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("LLAMA_")
        })
        .collect();
    vars.push((OsString::from("LLAMA_API_KEY"), OsString::from(key)));
    vars.sort_by_cached_key(|(name, _)| name.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

impl ServerProcess {
    pub(super) fn launch(command: &Command, key: &str) -> Result<Self> {
        let program: Vec<_> = OsStr::encode_wide(command.get_program())
            .chain([0])
            .collect();
        let mut line = command_line(command);
        let env = environment(key);
        unsafe {
            let handle = CreateJobObjectW(None, None)?;
            let job = OwnedHandle::from_raw_handle(handle.0);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            let mut attrs = Attributes::new(&handle)?;
            let mut startup = STARTUPINFOEXW::default();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup.lpAttributeList = attrs.as_ptr();
            let mut info = PROCESS_INFORMATION::default();
            CreateProcessW(
                PCWSTR(program.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
                Some(env.as_ptr().cast()),
                None,
                &startup.StartupInfo,
                &mut info,
            )?;
            drop(OwnedHandle::from_raw_handle(info.hThread.0));
            Ok(Self {
                job,
                process: OwnedHandle::from_raw_handle(info.hProcess.0),
            })
        }
    }

    pub(super) fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), 0) == WAIT_TIMEOUT }
    }

    pub(super) fn stop(&self) {
        unsafe {
            if TerminateJobObject(HANDLE(self.job.as_raw_handle()), 1).is_ok() {
                WaitForSingleObject(HANDLE(self.process.as_raw_handle()), INFINITE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::io::AsHandle, time::Duration};
    use windows::Win32::Foundation::WAIT_OBJECT_0;

    #[test]
    fn closing_the_job_ends_the_child_process() {
        let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32/ping.exe");
        let mut command = Command::new(shell);
        command.args(["-n", "90", "127.0.0.1"]);
        let owner = ServerProcess::launch(&command, "fixture").unwrap();
        let process = owner.process.as_handle().try_clone_to_owned().unwrap();
        assert!(owner.alive());
        drop(owner);
        assert_eq!(
            unsafe {
                WaitForSingleObject(
                    HANDLE(process.as_raw_handle()),
                    Duration::from_secs(5).as_millis() as u32,
                )
            },
            WAIT_OBJECT_0
        );
    }
}

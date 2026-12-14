use super::*;
use std::{os::windows::io::AsHandle, time::Duration};
use windows::Win32::Foundation::WAIT_OBJECT_0;

#[test]
fn closing_the_job_ends_the_child_process() {
    let shell =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/ping.exe");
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

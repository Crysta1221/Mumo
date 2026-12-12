use std::{
    env,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::tts::Connection;
use crate::tts::engine::Engine;

pub(in crate::tts) fn cli_path(connection: &Connection) -> Result<PathBuf, String> {
    let product = CliProduct::for_kind(connection.kind)?;
    if let Some(path) = connection
        .executable
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        return product.validate(PathBuf::from(path));
    }
    product
        .detect()
        .ok_or_else(|| format!("{} の実行ファイルを選択してください。", product.name))
}

pub(in crate::tts) struct CliProduct {
    pub(in crate::tts) name: &'static str,
    filename: &'static str,
}

impl CliProduct {
    pub(in crate::tts) fn for_kind(kind: Engine) -> Result<Self, String> {
        let (name, filename) = match kind {
            Engine::Voicepeak => ("VOICEPEAK", "voicepeak.exe"),
            Engine::Softalk => ("SofTalk", "SofTalk.exe"),
            _ => return Err("このエンジンには実行ファイルの指定がありません。".into()),
        };
        Ok(Self { name, filename })
    }

    pub(in crate::tts) fn detect(&self) -> Option<PathBuf> {
        ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(env::var_os)
            .map(PathBuf::from)
            .chain(env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Programs")))
            .map(|dir| dir.join(self.name).join(self.filename))
            .find(|path| path.is_absolute() && path.is_file())
    }

    pub(in crate::tts) fn validate(&self, path: PathBuf) -> Result<PathBuf, String> {
        if path.is_absolute() && executable_named(&path, self.filename) && path.is_file() {
            Ok(path)
        } else {
            Err(format!(
                "{} の {} を選択してください。",
                self.name, self.filename
            ))
        }
    }
}

pub(super) fn executable_named(path: &Path, filename: &str) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(filename))
}

pub(in crate::tts) fn command_for(path: &Path) -> Command {
    let mut command = Command::new(path);
    if let Some(parent) = path.parent() {
        command.current_dir(parent);
    }
    command
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null());
    command
}

pub(in crate::tts) struct CliProcess(pub(in crate::tts) Child);

impl Drop for CliProcess {
    fn drop(&mut self) {
        // A timeout or dropped request must only terminate the child owned by this job.
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

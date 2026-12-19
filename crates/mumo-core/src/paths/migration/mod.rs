use std::{
    fs,
    io::ErrorKind,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};

use anyhow::{Context as _, Result, bail};
use windows::{
    Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    },
    core::PCWSTR,
};

use super::{APP_DIR, APP_IDENTIFIER, LOCAL_MODELS_DIR, MODELS_DEV_CACHE_FILE, OAUTH_DIR};

pub(super) fn migrate(destination: &Path) -> Result<()> {
    migrate_with(destination, move_no_replace)
}

fn migrate_with(
    destination: &Path,
    mut move_entry: impl FnMut(&Path, &Path) -> Result<()>,
) -> Result<()> {
    // Resolve the common parent first so all moves remain within the same local data directory.
    let base = destination
        .parent()
        .context("Mumo local data directory has no parent")?
        .canonicalize()
        .context("Resolve the Windows local data directory")?;
    let legacy = base.join(APP_IDENTIFIER);
    let destination = base.join(APP_DIR);
    if !exists_as(&legacy, true)? {
        return Ok(());
    }

    let mut moves = Vec::new();
    for (name, directory) in [
        (OAUTH_DIR, true),
        (LOCAL_MODELS_DIR, true),
        (MODELS_DEV_CACHE_FILE, false),
    ] {
        let source = legacy.join(name);
        if exists_as(&source, directory)? {
            moves.push((source, destination.join(name)));
        }
    }
    if moves.is_empty() {
        return Ok(());
    }

    // Refuse all known conflicts before moving anything. Unrelated legacy data stays in place.
    let destination_exists = exists_as(&destination, true)?;
    for (source, target) in &moves {
        if metadata(target)?.is_some() {
            bail!(
                "Both {} and {} exist. Back up both locations and resolve the conflict before restarting.",
                source.display(),
                target.display()
            );
        }
    }
    if !destination_exists {
        fs::create_dir(&destination)
            .with_context(|| format!("Create the Mumo data directory {}", destination.display()))?;
    }
    for (source, target) in &moves {
        // A failed move stops startup rather than letting the app use an incomplete migration.
        // The next startup skips entries already moved and retries the remaining entries.
        move_entry(source, target)
            .with_context(|| format!("Move {} to {}", source.display(), target.display()))?;
    }
    Ok(())
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Inspect {}", path.display())),
    }
}

fn exists_as(path: &Path, directory: bool) -> Result<bool> {
    let Some(info) = metadata(path)? else {
        return Ok(false);
    };
    if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || if directory {
            !info.is_dir()
        } else {
            !info.is_file()
        }
    {
        bail!("Unexpected file type at {}", path.display());
    }
    Ok(true)
}

fn move_no_replace(source: &Path, target: &Path) -> Result<()> {
    fn terminated(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }
    let source = terminated(source);
    let target = terminated(target);
    // Neither replacing a target nor copying across volumes is allowed.
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(target.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }?;
    Ok(())
}

#[cfg(test)]
mod tests;

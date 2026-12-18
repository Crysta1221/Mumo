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
mod tests {
    use super::*;
    use crate::paths::AppPaths;

    fn fixture() -> (tempfile::TempDir, AppPaths, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("Local");
        fs::create_dir(&base).unwrap();
        let roaming = temp.path().join("Roaming");
        let paths = AppPaths::from_base_dirs(&roaming, &base);
        assert_eq!(paths.config_dir, roaming.join(APP_DIR));
        assert_eq!(paths.local_data_dir, base.join(APP_DIR));
        let legacy = base.join(APP_IDENTIFIER);
        (temp, paths, legacy)
    }

    fn put(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn moves_native_data_without_moving_webview_or_roaming() {
        let (_temp, paths, legacy) = fixture();
        put(&legacy.join("oauth/fixture.dpapi"), b"opaque bytes");
        put(&legacy.join("local-models/runtime/llama.exe"), b"runtime");
        put(&legacy.join(MODELS_DEV_CACHE_FILE), b"metadata");
        put(&legacy.join("EBWebView/fixture"), b"old browser");
        put(&legacy.join("other"), b"unrelated");
        put(&paths.settings_file(), b"roaming");

        migrate(&paths.local_data_dir).unwrap();
        migrate(&paths.local_data_dir).unwrap();

        assert_eq!(
            fs::read(paths.oauth_dir().join("fixture.dpapi")).unwrap(),
            b"opaque bytes"
        );
        assert_eq!(
            fs::read(paths.local_models_dir().join("runtime/llama.exe")).unwrap(),
            b"runtime"
        );
        assert_eq!(fs::read(paths.models_dev_cache()).unwrap(), b"metadata");
        assert_eq!(fs::read(paths.settings_file()).unwrap(), b"roaming");
        assert_eq!(
            fs::read(legacy.join("EBWebView/fixture")).unwrap(),
            b"old browser"
        );
        assert_eq!(fs::read(legacy.join("other")).unwrap(), b"unrelated");
        for name in [OAUTH_DIR, LOCAL_MODELS_DIR, MODELS_DEV_CACHE_FILE] {
            assert!(!legacy.join(name).exists());
        }
        assert!(!paths.local_data_dir.join("EBWebView").exists());
    }

    #[test]
    fn detects_conflicts_before_moving_unrelated_entries() {
        let (_temp, paths, legacy) = fixture();
        let source_cache = legacy.join(MODELS_DEV_CACHE_FILE);
        let source_oauth = legacy.join("oauth/fixture.dpapi");
        put(&source_oauth, b"legacy OAuth");
        put(&source_cache, b"legacy cache");
        put(&paths.models_dev_cache(), b"current cache");

        let error = migrate(&paths.local_data_dir).unwrap_err();
        assert!(error.to_string().contains("Both "));
        assert_eq!(fs::read(source_oauth).unwrap(), b"legacy OAuth");
        assert_eq!(fs::read(source_cache).unwrap(), b"legacy cache");
        assert_eq!(
            fs::read(paths.models_dev_cache()).unwrap(),
            b"current cache"
        );
        assert!(!paths.oauth_dir().exists());
    }

    #[test]
    fn interruption_keeps_each_entry_and_retry_finishes_migration() {
        let (_temp, paths, legacy) = fixture();
        put(&legacy.join("oauth/fixture.dpapi"), b"opaque bytes");
        put(&legacy.join(MODELS_DEV_CACHE_FILE), b"metadata");
        let failure = migrate_with(&paths.local_data_dir, |source, target| {
            if source.ends_with(MODELS_DEV_CACHE_FILE) {
                return Err(std::io::Error::other("simulated locked file").into());
            }
            move_no_replace(source, target)
        });
        assert!(failure.is_err());
        assert_eq!(
            fs::read(paths.oauth_dir().join("fixture.dpapi")).unwrap(),
            b"opaque bytes"
        );
        assert_eq!(
            fs::read(legacy.join(MODELS_DEV_CACHE_FILE)).unwrap(),
            b"metadata"
        );
        assert!(!paths.models_dev_cache().exists());

        migrate(&paths.local_data_dir).unwrap();
        assert_eq!(fs::read(paths.models_dev_cache()).unwrap(), b"metadata");
        assert!(!legacy.join(MODELS_DEV_CACHE_FILE).exists());
    }

    #[test]
    fn never_replaces_a_file_even_if_it_appears_after_preflight() {
        let (_temp, paths, legacy) = fixture();
        let source = legacy.join(MODELS_DEV_CACHE_FILE);
        put(&source, b"legacy cache");
        let failure = migrate_with(&paths.local_data_dir, |source, target| {
            put(target, b"new cache");
            move_no_replace(source, target)
        });
        assert!(failure.is_err());
        assert_eq!(fs::read(source).unwrap(), b"legacy cache");
        assert_eq!(fs::read(paths.models_dev_cache()).unwrap(), b"new cache");
    }

    #[test]
    fn non_native_legacy_data_alone_does_not_create_a_destination() {
        let (_temp, paths, legacy) = fixture();
        migrate(&paths.local_data_dir).unwrap();
        assert!(!paths.local_data_dir.exists());
        put(&legacy.join("EBWebView/fixture"), b"old browser");
        migrate(&paths.local_data_dir).unwrap();
        assert!(!paths.local_data_dir.exists());
    }

    #[test]
    fn rejects_unexpected_file_types() {
        let (_temp, paths, legacy) = fixture();
        let source = legacy.join(OAUTH_DIR);
        put(&source, b"not a directory");
        assert!(migrate(&paths.local_data_dir).is_err());
        assert_eq!(fs::read(source).unwrap(), b"not a directory");
        assert!(!paths.local_data_dir.exists());
    }
}

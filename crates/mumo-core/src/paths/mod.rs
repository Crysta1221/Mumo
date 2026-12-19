use std::path::PathBuf;

#[cfg(windows)]
mod migration;

pub const APP_IDENTIFIER: &str = "dev.crystaworld.mumo";

const APP_DIR: &str = "Mumo";
const LOCAL_MODELS_DIR: &str = "local-models";
const MODELS_DEV_CACHE_FILE: &str = "models-dev-v1.json";
#[cfg(windows)]
const OAUTH_DIR: &str = "oauth";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub local_data_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Option<Self> {
        let base = directories::BaseDirs::new()?;
        Some(Self::from_base_dirs(
            base.config_dir(),
            base.data_local_dir(),
        ))
    }

    /// Use only at startup, after acquiring the single-instance lock.
    pub fn discover_for_startup() -> anyhow::Result<Self> {
        let paths = Self::discover()
            .ok_or_else(|| anyhow::anyhow!("Could not locate the Mumo data directories"))?;
        #[cfg(windows)]
        migration::migrate(&paths.local_data_dir)?;
        Ok(paths)
    }

    fn from_base_dirs(config_base: &std::path::Path, local_base: &std::path::Path) -> Self {
        Self::new(
            config_base.join(APP_DIR),
            local_base.join(if cfg!(windows) {
                APP_DIR
            } else {
                APP_IDENTIFIER
            }),
        )
    }

    pub fn new(config_dir: impl Into<PathBuf>, local_data_dir: impl Into<PathBuf>) -> Self {
        Self {
            config_dir: config_dir.into(),
            local_data_dir: local_data_dir.into(),
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    pub fn providers_dir(&self) -> PathBuf {
        self.config_dir.join("providers")
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.config_dir.join("sessions")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.config_dir.join("models")
    }

    pub fn ocr_dir(&self) -> PathBuf {
        self.config_dir.join("ocr")
    }

    pub fn local_models_dir(&self) -> PathBuf {
        self.local_data_dir.join(LOCAL_MODELS_DIR)
    }

    pub(crate) fn models_dev_cache(&self) -> PathBuf {
        self.local_data_dir.join(MODELS_DEV_CACHE_FILE)
    }

    #[cfg(windows)]
    pub(crate) fn oauth_dir(&self) -> PathBuf {
        self.local_data_dir.join(OAUTH_DIR)
    }
}

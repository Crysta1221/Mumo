use std::path::PathBuf;

pub const APP_IDENTIFIER: &str = "dev.crystaworld.mumo";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub local_data_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Option<Self> {
        let base = directories::BaseDirs::new()?;
        Some(Self::new(
            base.config_dir().join("Mumo"),
            base.data_local_dir().join(APP_IDENTIFIER),
        ))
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
        self.local_data_dir.join("local-models")
    }
}

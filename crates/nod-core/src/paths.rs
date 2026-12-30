use anyhow::anyhow;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    config_dir: PathBuf,
    data_dir: PathBuf,
}

impl Paths {
    pub fn from_env() -> anyhow::Result<Self> {
        if let Some(home) = std::env::var_os("NOD_HOME") {
            return Ok(Self::in_dir(Path::new(&home)));
        }
        let roaming = std::env::var_os("APPDATA").ok_or_else(|| anyhow!("APPDATA is not set"))?;
        let local = std::env::var_os("LOCALAPPDATA").ok_or_else(|| anyhow!("LOCALAPPDATA is not set"))?;
        Ok(Self { config_dir: PathBuf::from(roaming).join("Nod"), data_dir: PathBuf::from(local).join("Nod") })
    }

    pub fn in_dir(root: &Path) -> Self {
        Self { config_dir: root.to_path_buf(), data_dir: root.to_path_buf() }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }

    pub fn devices_file(&self) -> PathBuf {
        self.config_dir.join("devices.toml")
    }

    pub fn install_file(&self) -> PathBuf {
        self.config_dir.join("install.toml")
    }

    pub fn signing_key_file(&self) -> PathBuf {
        self.config_dir.join("signing.pub")
    }

    pub fn allowed_signers_file(&self) -> PathBuf {
        self.config_dir.join("allowed_signers")
    }

    pub fn activity_file(&self) -> PathBuf {
        self.data_dir.join("activity.jsonl")
    }

    pub fn old_activity_file(&self) -> PathBuf {
        self.data_dir.join("activity.old.jsonl")
    }

    pub fn batch_file(&self) -> PathBuf {
        self.data_dir.join("batches.json")
    }

    // Push addresses made ahead of time, so that a request does not wait for one.
    pub fn spare_file(&self) -> PathBuf {
        self.data_dir.join("spare.json")
    }

    pub fn update_dir(&self) -> PathBuf {
        self.data_dir.join("update")
    }

    pub fn asked_dir(&self) -> PathBuf {
        self.data_dir.join("asked")
    }
}

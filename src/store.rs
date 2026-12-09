//! Profile storage: an in-memory map, optionally mirrored to a JSON file.
//!
//! One file is enough for a single-user service. Writes go to a temporary file first and
//! are renamed into place, so a crash never leaves half a file behind.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use tokio::sync::RwLock;
use uuid::Uuid;

use crate::profile::Profile;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("could not read or write {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("stored data in {path} is not valid: {source}")]
    Corrupt {
        path: PathBuf,
        source: serde_json::Error,
    },
}

#[derive(Clone, Default)]
pub struct Store {
    profiles: Arc<RwLock<HashMap<Uuid, Profile>>>,
    file: Option<PathBuf>,
}

impl Store {
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Load profiles from `file` if it exists, and save there after every change.
    pub async fn open(file: PathBuf) -> Result<Self, StoreError> {
        let profiles = match tokio::fs::read(&file).await {
            Ok(bytes) => {
                let list: Vec<Profile> =
                    serde_json::from_slice(&bytes).map_err(|source| StoreError::Corrupt {
                        path: file.clone(),
                        source,
                    })?;
                list.into_iter().map(|p| (p.id, p)).collect()
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
            Err(source) => return Err(StoreError::Io { path: file, source }),
        };
        Ok(Self {
            profiles: Arc::new(RwLock::new(profiles)),
            file: Some(file),
        })
    }

    pub async fn get(&self, id: Uuid) -> Option<Profile> {
        self.profiles.read().await.get(&id).cloned()
    }

    pub async fn list(&self) -> Vec<Profile> {
        let mut list: Vec<_> = self.profiles.read().await.values().cloned().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub async fn insert(&self, profile: Profile) -> Result<(), StoreError> {
        let mut profiles = self.profiles.write().await;
        profiles.insert(profile.id, profile);
        self.persist(&profiles).await
    }

    /// Apply `change` to a stored profile and save it. `None` if there is no such profile.
    pub async fn update<T>(
        &self,
        id: Uuid,
        change: impl FnOnce(&mut Profile) -> T,
    ) -> Result<Option<T>, StoreError> {
        let mut profiles = self.profiles.write().await;
        let Some(profile) = profiles.get_mut(&id) else {
            return Ok(None);
        };
        let result = change(profile);
        self.persist(&profiles).await?;
        Ok(Some(result))
    }

    pub async fn remove(&self, id: Uuid) -> Result<bool, StoreError> {
        let mut profiles = self.profiles.write().await;
        let removed = profiles.remove(&id).is_some();
        if removed {
            self.persist(&profiles).await?;
        }
        Ok(removed)
    }

    async fn persist(&self, profiles: &HashMap<Uuid, Profile>) -> Result<(), StoreError> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let io_error = |source| StoreError::Io {
            path: file.clone(),
            source,
        };
        let list: Vec<&Profile> = profiles.values().collect();
        let bytes = serde_json::to_vec_pretty(&list).map_err(|source| StoreError::Corrupt {
            path: file.clone(),
            source,
        })?;
        if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(dir).await.map_err(io_error)?;
        }
        let tmp = file.with_extension("json.tmp");
        tokio::fs::write(&tmp, bytes).await.map_err(io_error)?;
        tokio::fs::rename(&tmp, file).await.map_err(io_error)
    }
}

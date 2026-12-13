//! Where the application keeps its files.

use std::path::{Path, PathBuf};

use directories::ProjectDirs;

/// Per-user directories of the application, so storage code does not depend
/// on one platform's conventions.
pub trait AppDirs {
    /// Durable user data, such as the database.
    fn data_dir(&self) -> &Path;
    fn config_dir(&self) -> &Path;
    /// Data that can be deleted at any time.
    fn cache_dir(&self) -> &Path;
}

/// The platform's standard directories: XDG base directories on Linux.
#[derive(Debug, Clone)]
pub struct PlatformDirs(ProjectDirs);

impl PlatformDirs {
    /// Returns `None` when the user has no home directory to place them in.
    #[must_use]
    pub fn new() -> Option<Self> {
        ProjectDirs::from("net", "joker1007", "bookwall").map(Self)
    }
}

impl AppDirs for PlatformDirs {
    fn data_dir(&self) -> &Path {
        self.0.data_dir()
    }

    fn config_dir(&self) -> &Path {
        self.0.config_dir()
    }

    fn cache_dir(&self) -> &Path {
        self.0.cache_dir()
    }
}

/// All directories under one root, for tests and portable setups.
#[derive(Debug, Clone)]
pub struct RootedDirs {
    data: PathBuf,
    config: PathBuf,
    cache: PathBuf,
}

impl RootedDirs {
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            data: root.join("data"),
            config: root.join("config"),
            cache: root.join("cache"),
        }
    }
}

impl AppDirs for RootedDirs {
    fn data_dir(&self) -> &Path {
        &self.data
    }

    fn config_dir(&self) -> &Path {
        &self.config
    }

    fn cache_dir(&self) -> &Path {
        &self.cache
    }
}

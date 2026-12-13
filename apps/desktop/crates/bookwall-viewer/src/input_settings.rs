//! The input configuration shared by every window.

use std::cell::Cell;
use std::collections::BTreeMap;

use bookwall_core::config::{Config, ConfigFile};
use bookwall_core::reader::ClickZoneConfig;

/// Click zones and keyboard shortcuts, loaded from the configuration file
/// and written back when changed in a window.
#[derive(Debug, Default)]
pub struct InputSettings {
    file: Option<ConfigFile>,
    click_zones: Cell<ClickZoneConfig>,
    keys: BTreeMap<String, Vec<String>>,
}

impl InputSettings {
    /// Reads `file`. A file that cannot be used is reported and ignored, so
    /// a typo does not keep the viewer from starting.
    #[must_use]
    pub fn load(file: ConfigFile) -> Self {
        let config = file.load().unwrap_or_else(|error| {
            let path = file.path().display();
            tracing::warn!(%path, error = %describe(&error), "ignoring the configuration file");
            Config::default()
        });
        Self {
            file: Some(file),
            click_zones: Cell::new(config.click_zones),
            keys: config.keys,
        }
    }

    #[must_use]
    pub fn click_zones(&self) -> ClickZoneConfig {
        self.click_zones.get()
    }

    /// Changes the click zones for every window and stores them.
    pub fn set_click_zones(&self, zones: ClickZoneConfig) {
        if self.click_zones.replace(zones) == zones {
            return;
        }
        let Some(file) = &self.file else {
            return;
        };
        if let Err(error) = file.save_click_zones(zones) {
            tracing::warn!(error = %describe(&error), "cannot save the click zones");
        }
    }

    /// The shortcuts the user gave an action, if any.
    #[must_use]
    pub fn keys_for(&self, action: &str) -> Option<&[String]> {
        self.keys.get(action).map(Vec::as_slice)
    }

    pub fn configured_actions(&self) -> impl Iterator<Item = &str> {
        self.keys.keys().map(String::as_str)
    }
}

fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

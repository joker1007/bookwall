//! The user's configuration file: click zones, keyboard shortcuts and the cache size.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{fs, str::FromStr};

use thiserror::Error;
use toml_edit::{DocumentMut, Item, Table, value};

use crate::reader::{ClickZoneConfig, ReaderAction};

const CLICK_ZONES: &str = "click_zones";
const KEYS: &str = "keys";
const CACHE: &str = "cache";

/// The disk space for what is fetched from servers, in GiB, unless configured.
pub const DEFAULT_CACHE_GIB: u64 = 10;

/// What the configuration file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub click_zones: ClickZoneConfig,
    /// Keyboard shortcuts by action name, replacing that action's defaults.
    /// An empty list leaves the action without a shortcut.
    pub keys: BTreeMap<String, Vec<String>>,
    /// The disk space for pages, covers and books fetched from servers, in GiB.
    pub cache_gib: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            click_zones: ClickZoneConfig::default(),
            keys: BTreeMap::new(),
            cache_gib: DEFAULT_CACHE_GIB,
        }
    }
}

impl Config {
    /// The disk space for what is fetched from servers, in bytes.
    #[must_use]
    pub fn cache_capacity(&self) -> u64 {
        self.cache_gib.saturating_mul(1 << 30)
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot access {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid TOML")]
    Syntax(#[from] toml_edit::TomlError),
    #[error("invalid value for {key}: {reason}")]
    Invalid { key: String, reason: String },
}

impl FromStr for Config {
    type Err = ConfigError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let document: DocumentMut = text.parse()?;
        let mut config = Self::default();
        if let Some(zones) = section(&document, CLICK_ZONES)? {
            for (side, item) in zones.iter() {
                let key = format!("{CLICK_ZONES}.{side}");
                let slot = match side {
                    "left" => &mut config.click_zones.left,
                    "right" => &mut config.click_zones.right,
                    _ => return Err(invalid(key, "the zones are left and right")),
                };
                let name = item
                    .as_str()
                    .ok_or_else(|| invalid(key.clone(), "expected an action name"))?;
                *slot = name
                    .parse()
                    .ok()
                    .filter(|action| ReaderAction::ASSIGNABLE.contains(action))
                    .ok_or_else(|| invalid(key, format!("no click action is called {name:?}")))?;
            }
        }
        if let Some(keys) = section(&document, KEYS)? {
            for (action, item) in keys.iter() {
                let shortcuts = shortcuts(item).ok_or_else(|| {
                    invalid(format!("{KEYS}.{action}"), "expected a list of keys")
                })?;
                config.keys.insert(action.to_owned(), shortcuts);
            }
        }
        if let Some(cache) = section(&document, CACHE)? {
            for (name, item) in cache.iter() {
                let key = format!("{CACHE}.{name}");
                if name != "size_gib" {
                    return Err(invalid(key, "the cache takes size_gib"));
                }
                config.cache_gib = item
                    .as_integer()
                    .and_then(|gib| u64::try_from(gib).ok())
                    .filter(|gib| *gib > 0)
                    .ok_or_else(|| invalid(key, "expected a whole number of GiB above 0"))?;
            }
        }
        Ok(config)
    }
}

fn section<'doc>(
    document: &'doc DocumentMut,
    name: &str,
) -> Result<Option<&'doc dyn toml_edit::TableLike>, ConfigError> {
    match document.get(name) {
        None => Ok(None),
        Some(item) => item
            .as_table_like()
            .map(Some)
            .ok_or_else(|| invalid(name.to_owned(), "expected a table")),
    }
}

/// One key or a list of them.
fn shortcuts(item: &Item) -> Option<Vec<String>> {
    if let Some(single) = item.as_str() {
        return Some(vec![single.to_owned()]);
    }
    let keys = item.as_array()?.iter();
    keys.map(|key| key.as_str().map(str::to_owned)).collect()
}

fn invalid(key: String, reason: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        key,
        reason: reason.into(),
    }
}

/// The configuration file on disk.
#[derive(Debug, Clone)]
pub struct ConfigFile {
    path: PathBuf,
}

impl ConfigFile {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the configuration; a file that does not exist yet is all defaults.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read or does not make sense.
    pub fn load(&self) -> Result<Config, ConfigError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => text.parse(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
            Err(source) => Err(self.io_error(source)),
        }
    }

    /// Stores the click zones, leaving the rest of the file — the user's
    /// comments included — as it is.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be written, or holds invalid TOML that
    /// rewriting would destroy.
    pub fn save_click_zones(&self, zones: ClickZoneConfig) -> Result<(), ConfigError> {
        let mut document: DocumentMut = match fs::read_to_string(&self.path) {
            Ok(text) => text.parse()?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => DocumentMut::new(),
            Err(source) => return Err(self.io_error(source)),
        };
        let section = document
            .entry(CLICK_ZONES)
            .or_insert_with(|| Item::Table(Table::new()));
        if !section.is_table_like() {
            *section = Item::Table(Table::new());
        }
        section["left"] = value(zones.left.as_str());
        section["right"] = value(zones.right.as_str());
        self.write(&document.to_string())
            .map_err(|source| self.io_error(source))
    }

    /// Replaces the file in one step, so a crash never leaves half of it.
    fn write(&self, text: &str) -> io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        staged.write_all(text.as_bytes())?;
        staged.persist(&self.path)?;
        Ok(())
    }

    fn io_error(&self, source: io::Error) -> ConfigError {
        ConfigError::Io {
            path: self.path.clone(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones(left: ReaderAction, right: ReaderAction) -> ClickZoneConfig {
        ClickZoneConfig { left, right }
    }

    #[test]
    fn an_empty_file_is_all_defaults() {
        assert_eq!("".parse::<Config>().expect("parses"), Config::default());
    }

    #[test]
    fn click_zones_and_keys_are_read() {
        let text = r#"
            [click_zones]
            left = "next-single"
            right = "none"

            [keys]
            next-page = ["j", "space"]
            previous-page = "k"
            toggle-menu = []
        "#;
        let config: Config = text.parse().expect("parses");
        assert_eq!(
            config.click_zones,
            zones(ReaderAction::NextSingle, ReaderAction::None)
        );
        let keys: Vec<(&str, Vec<&str>)> = config
            .keys
            .iter()
            .map(|(action, keys)| (action.as_str(), keys.iter().map(String::as_str).collect()))
            .collect();
        assert_eq!(
            keys,
            [
                ("next-page", vec!["j", "space"]),
                ("previous-page", vec!["k"]),
                ("toggle-menu", vec![]),
            ]
        );
    }

    #[test]
    fn the_cache_size_is_read_in_gib() {
        assert_eq!(Config::default().cache_capacity(), 10 << 30);
        let config: Config = "[cache]\nsize_gib = 25".parse().expect("parses");
        assert_eq!(config.cache_gib, 25);
        assert_eq!(config.cache_capacity(), 25 << 30);
    }

    #[test]
    fn one_zone_alone_keeps_the_other_default() {
        let config: Config = "click_zones = { left = \"toggle-menu\" }"
            .parse()
            .expect("parses");
        assert_eq!(
            config.click_zones,
            zones(ReaderAction::ToggleMenu, ReaderAction::Next)
        );
    }

    #[test]
    fn mistakes_name_the_key() {
        for (text, key) in [
            ("[click_zones]\nleft = \"sideways\"", "click_zones.left"),
            ("[click_zones]\nleft = \"first\"", "click_zones.left"),
            ("[click_zones]\nmiddle = \"next\"", "click_zones.middle"),
            ("[click_zones]\nright = 3", "click_zones.right"),
            ("click_zones = 1", "click_zones"),
            ("[keys]\nnext-page = [1]", "keys.next-page"),
            ("[cache]\nsize_gib = 0", "cache.size_gib"),
            ("[cache]\nsize_gib = \"big\"", "cache.size_gib"),
            ("[cache]\nsize = 3", "cache.size"),
        ] {
            match text.parse::<Config>() {
                Err(ConfigError::Invalid { key: actual, .. }) => assert_eq!(actual, key, "{text}"),
                other => panic!("{text:?} should be invalid, got {other:?}"),
            }
        }
        assert!(matches!(
            "[keys".parse::<Config>(),
            Err(ConfigError::Syntax(_))
        ));
    }

    #[test]
    fn a_missing_file_loads_defaults_and_is_created_on_save() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = ConfigFile::new(dir.path().join("nested/config.toml"));
        assert_eq!(file.load().expect("loads"), Config::default());

        let chosen = zones(
            ReaderAction::NextContinuous,
            ReaderAction::PreviousContinuous,
        );
        file.save_click_zones(chosen).expect("saves");
        assert_eq!(file.load().expect("loads").click_zones, chosen);
    }

    #[test]
    fn saving_keeps_the_rest_of_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = ConfigFile::new(dir.path().join("config.toml"));
        let original =
            "# my keys\n[keys]\nnext-page = [\"j\"] # vi\n\n[click_zones]\nleft = \"none\"\n";
        fs::write(file.path(), original).expect("writable");

        let chosen = zones(ReaderAction::Next, ReaderAction::Previous);
        file.save_click_zones(chosen).expect("saves");

        let text = fs::read_to_string(file.path()).expect("readable");
        assert!(text.contains("# my keys"), "{text}");
        assert!(text.contains("next-page = [\"j\"] # vi"), "{text}");
        let config = file.load().expect("loads");
        assert_eq!(config.click_zones, chosen);
        assert_eq!(config.keys["next-page"], ["j"]);
    }

    #[test]
    fn a_broken_file_is_not_overwritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = ConfigFile::new(dir.path().join("config.toml"));
        fs::write(file.path(), "[keys").expect("writable");
        let result = file.save_click_zones(ClickZoneConfig::default());
        assert!(matches!(result, Err(ConfigError::Syntax(_))), "{result:?}");
        assert_eq!(fs::read_to_string(file.path()).expect("readable"), "[keys");
    }
}

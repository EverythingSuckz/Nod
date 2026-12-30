use crate::audit::AuditLog;
use crate::fsutil;
use crate::paths::Paths;
use anyhow::{bail, ensure, Context, Result};
use nod_protocol::nostr::{relay_address, DEFAULT_RELAYS, MAX_RELAYS};
use serde::{Deserialize, Serialize};

pub const LIMIT_DEFAULT: u64 = 110;
pub const LIMIT_RANGE: std::ops::RangeInclusive<u64> = 30..=600;
pub const AWAY_SECS: u64 = 120;

macro_rules! choice {
    ($name:ident { $first:ident = $first_word:literal $(, $other:ident = $word:literal)* $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            #[default]
            #[serde(rename = $first_word)]
            $first,
            $(#[serde(rename = $word)] $other,)*
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$name::$first $(, $name::$other)*];

            pub fn word(self) -> &'static str {
                match self {
                    $name::$first => $first_word,
                    $($name::$other => $word,)*
                }
            }

            pub fn from_word(name: &str, word: &str) -> Result<Self> {
                Self::ALL.iter().copied().find(|one| one.word() == word).with_context(|| {
                    let all: Vec<_> = Self::ALL.iter().map(|one| one.word()).collect();
                    format!("{name} must be one of: {}", all.join(", "))
                })
            }
        }
    };
}

choice!(Ring { Always = "always", Away = "away" });
choice!(DarkMode { System = "system", On = "on", Off = "off" });

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub limit_secs: u64,
    pub ring: Ring,
    pub dark_mode: DarkMode,
    // Empty means the ones Nod ships with, so a release can change them.
    pub relays: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { limit_secs: LIMIT_DEFAULT, ring: Ring::default(), dark_mode: DarkMode::default(), relays: Vec::new() }
    }
}

pub fn relay_list(text: &str) -> Result<Vec<String>> {
    let mut relays: Vec<String> = Vec::new();
    for part in text.split(|c: char| c == ',' || c.is_whitespace()).filter(|part| !part.is_empty()) {
        let relay = relay_address(part)?;
        if !relays.contains(&relay) {
            relays.push(relay);
        }
    }
    ensure!(relays.len() <= MAX_RELAYS, "at most {MAX_RELAYS} relays can be used at once");
    Ok(relays)
}

impl Settings {
    pub fn load(paths: &Paths) -> Result<Self> {
        let settings: Self = fsutil::load_toml(&paths.settings_file())?;
        let file = paths.settings_file();
        ensure!(
            LIMIT_RANGE.contains(&settings.limit_secs),
            "limit_secs in {} must be between {} and {}",
            file.display(),
            LIMIT_RANGE.start(),
            LIMIT_RANGE.end()
        );
        relay_list(&settings.relays.join(",")).with_context(|| format!("relays in {}", file.display()))?;
        Ok(settings)
    }

    pub fn relays(&self) -> Vec<String> {
        match self.relays.is_empty() {
            true => DEFAULT_RELAYS.map(String::from).to_vec(),
            false => self.relays.clone(),
        }
    }

    pub fn get(&self, name: &str) -> Result<String> {
        Ok(match name {
            "limit_secs" => self.limit_secs.to_string(),
            "ring" => self.ring.word().into(),
            "dark_mode" => self.dark_mode.word().into(),
            "relays" => self.relays.join(", "),
            _ => bail!("unknown setting `{name}`"),
        })
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<()> {
        match name {
            "limit_secs" => {
                let secs = value.parse().with_context(|| format!("`{value}` is not a number of seconds"))?;
                ensure!(
                    LIMIT_RANGE.contains(&secs),
                    "limit_secs must be between {} and {}",
                    LIMIT_RANGE.start(),
                    LIMIT_RANGE.end()
                );
                self.limit_secs = secs;
            }
            "ring" => self.ring = Ring::from_word(name, value)?,
            "dark_mode" => self.dark_mode = DarkMode::from_word(name, value)?,
            "relays" => self.relays = relay_list(value)?,
            _ => bail!("unknown setting `{name}`"),
        }
        Ok(())
    }
}

pub fn change(paths: &Paths, now: u64, name: &str, value: &str) -> Result<()> {
    let (from, to) = fsutil::change_toml(&paths.settings_file(), |settings: &mut Settings| {
        let from = settings.get(name)?;
        settings.set(name, value)?;
        Ok((from, settings.get(name)?))
    })?;
    if from != to {
        AuditLog::new(paths).setting(now, name, &from, &to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        (dir, paths)
    }

    #[test]
    fn a_missing_file_is_the_defaults_and_every_setting_goes_there_and_back() {
        let (_dir, paths) = paths();
        assert_eq!(Settings::load(&paths).unwrap(), Settings::default());
        for (name, value) in [
            ("limit_secs", "300"),
            ("ring", "away"),
            ("dark_mode", "on"),
            ("relays", "wss://a.example.com, wss://b.example.com"),
        ] {
            change(&paths, 100, name, value).unwrap();
            assert_eq!(Settings::load(&paths).unwrap().get(name).unwrap(), value, "{name}");
        }
        assert_eq!(AuditLog::new(&paths).recent(50).len(), 4);
        change(&paths, 101, "ring", "away").unwrap();
        assert_eq!(AuditLog::new(&paths).recent(50).len(), 4, "no change, nothing to note");
    }

    #[test]
    fn values_that_make_no_sense_are_refused_and_change_nothing() {
        let (_dir, paths) = paths();
        for (name, value) in [
            ("limit_secs", "29"),
            ("limit_secs", "601"),
            ("limit_secs", "soon"),
            ("ring", "sometimes"),
            ("relays", "http://relay.example.com"),
            ("nonsense", "1"),
        ] {
            assert!(change(&paths, 100, name, value).is_err(), "{name} = {value}");
        }
        assert_eq!(Settings::load(&paths).unwrap(), Settings::default());
    }

    #[test]
    fn a_file_edited_to_an_impossible_value_is_an_error_that_names_it() {
        let (_dir, paths) = paths();
        std::fs::write(paths.settings_file(), "limit_secs = 5\n").unwrap();
        assert!(format!("{:#}", Settings::load(&paths).unwrap_err()).contains("settings.toml"));
        std::fs::write(paths.settings_file(), "dark_mode = \"plaid\"\n").unwrap();
        assert!(format!("{:#}", Settings::load(&paths).unwrap_err()).contains("settings.toml"));
    }

    #[test]
    fn a_setting_nod_no_longer_has_is_passed_over() {
        let (_dir, paths) = paths();
        std::fs::write(paths.settings_file(), "accent = \"teal\"\ntheme = \"win95\"\n").unwrap();
        assert_eq!(Settings::load(&paths).unwrap(), Settings::default());
        change(&paths, 100, "ring", "away").unwrap();
        assert_eq!(Settings::load(&paths).unwrap().ring, Ring::Away);
    }

    #[test]
    fn relays_default_to_the_shipped_ones_until_the_owner_says_otherwise() {
        let mut settings = Settings::default();
        assert_eq!(settings.relays().len(), 5);
        settings.set("relays", "relay.example.com relay.example.com/").unwrap();
        assert_eq!(settings.relays(), ["wss://relay.example.com"]);
        settings.set("relays", "").unwrap();
        assert_eq!(settings.relays().len(), 5);
        let nine: Vec<String> = (0..9).map(|n| format!("r{n}.example.com")).collect();
        assert!(settings.set("relays", &nine.join(" ")).is_err());
    }
}

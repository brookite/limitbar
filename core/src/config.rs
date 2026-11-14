//! User-edited startup options in `limitbar.toml`.
//!
//! This file is distinct from [`crate::settings`]: the widget rewrites
//! `settings.json`, while this file is only ever read. A missing or unreadable
//! file means the defaults — every agent is checked, and closing the window
//! quits the process.
//!
//! The file lives directly in the home directory: `~/limitbar.toml` on Unix,
//! and `%USERPROFILE%\limitbar.toml` (the Windows user folder) on Windows.
//! `%USERPROFILE%` outranks `HOME`, matching credential lookup.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::providers::creds::home_dir;

/// Agent ids accepted by `disable_limit_tracking`, in display order.
pub const KNOWN_PROVIDER_IDS: &[&str] = &[
    "claude",
    "codex",
    "cursor",
    "gemini",
    "antigravity",
    "opencode",
];

const FILE_NAME: &str = "limitbar.toml";

/// What the Close button and a system close request do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnClose {
    /// Save window geometry and quit. This is the default.
    #[default]
    Exit,
    /// Hide the window and keep running in the tray.
    Tray,
}

/// Options from `limitbar.toml`. Ids in `disable_limit_tracking` are lowercase.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub disable_limit_tracking: BTreeSet<String>,
    pub on_close: OnClose,
}

impl Config {
    /// Whether this agent should be discovered and queried.
    pub fn allows(&self, provider_id: &str) -> bool {
        !self
            .disable_limit_tracking
            .contains(&provider_id.to_ascii_lowercase())
    }
}

#[derive(Debug)]
pub(crate) struct Parsed {
    pub(crate) config: Config,
    pub(crate) warnings: Vec<String>,
}

/// `~/limitbar.toml`, or `%USERPROFILE%\limitbar.toml` on Windows.
pub fn config_path() -> Option<PathBuf> {
    home_dir().map(|home| config_file_in(&home))
}

pub(crate) fn config_file_in(home: &Path) -> PathBuf {
    home.join(FILE_NAME)
}

/// Loads the home-directory file. Warnings go to stderr; startup still succeeds.
pub fn load() -> Config {
    let Some(path) = config_path() else {
        return Config::default();
    };
    let parsed = load_path(&path);
    for warning in &parsed.warnings {
        eprintln!("limitbar: {warning}");
    }
    parsed.config
}

pub(crate) fn load_path(path: &Path) -> Parsed {
    if !path.is_file() {
        return Parsed {
            config: Config::default(),
            warnings: Vec::new(),
        };
    }
    match std::fs::read_to_string(path) {
        Ok(raw) => parse(&raw),
        Err(err) => Parsed {
            config: Config::default(),
            warnings: vec![format!("could not read {}: {err}", path.display())],
        },
    }
}

pub(crate) fn parse(raw: &str) -> Parsed {
    let value: toml::Value = match toml::from_str(raw) {
        Ok(value) => value,
        Err(err) => {
            return Parsed {
                config: Config::default(),
                warnings: vec![format!("ignored invalid limitbar.toml: {err}")],
            };
        }
    };
    let Some(table) = value.as_table() else {
        return Parsed {
            config: Config::default(),
            warnings: vec!["ignored invalid limitbar.toml: expected a table".into()],
        };
    };

    let mut warnings = Vec::new();
    for key in table.keys() {
        if key != "disable_limit_tracking" && key != "on_close" {
            warnings.push(format!(
                "unknown setting {key:?}; expected disable_limit_tracking or on_close"
            ));
        }
    }

    Parsed {
        config: Config {
            disable_limit_tracking: parse_disabled(
                table.get("disable_limit_tracking"),
                &mut warnings,
            ),
            on_close: parse_on_close(table.get("on_close"), &mut warnings),
        },
        warnings,
    }
}

fn parse_disabled(value: Option<&toml::Value>, warnings: &mut Vec<String>) -> BTreeSet<String> {
    let Some(value) = value else {
        return BTreeSet::new();
    };
    let entries: Vec<String> = match value {
        toml::Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                toml::Value::String(id) => Some(id.clone()),
                other => {
                    warnings.push(format!(
                        "ignored non-string entry {other} in disable_limit_tracking"
                    ));
                    None
                }
            })
            .collect(),
        toml::Value::String(id) => vec![id.clone()],
        other => {
            warnings.push(format!(
                "disable_limit_tracking must be a list of agent ids, not {other}"
            ));
            return BTreeSet::new();
        }
    };

    let mut ids = BTreeSet::new();
    for id in entries {
        let id = id.trim().to_ascii_lowercase();
        if id.is_empty() {
            continue;
        }
        if !KNOWN_PROVIDER_IDS.contains(&id.as_str()) {
            warnings.push(format!(
                "unknown agent {id:?} in disable_limit_tracking; known agents are {}",
                KNOWN_PROVIDER_IDS.join(", ")
            ));
            continue;
        }
        ids.insert(id);
    }
    ids
}

fn parse_on_close(value: Option<&toml::Value>, warnings: &mut Vec<String>) -> OnClose {
    let Some(value) = value else {
        return OnClose::Exit;
    };
    let toml::Value::String(raw) = value else {
        warnings.push(format!(
            "on_close must be \"exit\" or \"tray\", not {value}; using \"exit\""
        ));
        return OnClose::Exit;
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "exit" => OnClose::Exit,
        "tray" => OnClose::Tray,
        other => {
            warnings.push(format!(
                "unknown on_close {other:?}; using \"exit\". Expected \"exit\" or \"tray\""
            ));
            OnClose::Exit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_file_is_named_limitbar_toml_in_the_home_directory() {
        let home = Path::new("home");
        assert_eq!(config_file_in(home), home.join("limitbar.toml"));
    }

    #[test]
    fn an_empty_file_tracks_every_agent_and_exits_on_close() {
        let parsed = parse("");
        assert_eq!(parsed.config, Config::default());
        assert!(parsed.warnings.is_empty());
        assert_eq!(parsed.config.on_close, OnClose::Exit);
        for id in KNOWN_PROVIDER_IDS {
            assert!(parsed.config.allows(id));
        }
    }

    #[test]
    fn disabled_agents_are_case_insensitive_and_a_single_id_is_accepted() {
        let parsed = parse("disable_limit_tracking = [\" Claude \", \"codex\", \"codex\", \"\"]\n");
        assert!(!parsed.config.allows("claude"));
        assert!(!parsed.config.allows("CODEX"));
        assert!(parsed.config.allows("cursor"));
        assert!(parsed.warnings.is_empty());

        let single = parse("disable_limit_tracking = \"Gemini\"\n");
        assert!(!single.config.allows("gemini"));
        assert!(single.warnings.is_empty());
    }

    #[test]
    fn on_close_accepts_tray_or_exit() {
        assert_eq!(
            parse("on_close = \"tray\"\n").config.on_close,
            OnClose::Tray
        );
        assert_eq!(
            parse("on_close = \"EXIT\"\n").config.on_close,
            OnClose::Exit
        );
        assert_eq!(parse("on_close = \"\"\n").config.on_close, OnClose::Exit);
    }

    #[test]
    fn unknown_names_and_a_bad_close_action_do_not_drop_the_rest() {
        let parsed = parse(
            "disable_limit_tracking = [\"cursor\", \"grok\", 1]\non_close = \"minimize\"\nextra = true\n",
        );
        assert!(!parsed.config.allows("cursor"));
        assert!(parsed.config.allows("claude"));
        assert_eq!(parsed.config.on_close, OnClose::Exit);
        let warnings = parsed.warnings.join("\n");
        assert!(warnings.contains("grok"), "{warnings}");
        assert!(warnings.contains("on_close"), "{warnings}");
        assert!(warnings.contains("extra"), "{warnings}");
        assert!(warnings.contains("non-string"), "{warnings}");
    }

    #[test]
    fn a_corrupt_file_falls_back_to_defaults() {
        let parsed = parse("disable_limit_tracking = [\n");
        assert_eq!(parsed.config, Config::default());
        assert_eq!(parsed.warnings.len(), 1);
    }

    #[test]
    fn a_missing_file_is_the_default_and_a_real_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("limitbar.toml");
        let missing = load_path(&path);
        assert_eq!(missing.config, Config::default());
        assert!(missing.warnings.is_empty());

        std::fs::write(
            &path,
            "disable_limit_tracking = [\"opencode\"]\non_close = \"tray\"\n",
        )
        .unwrap();
        let loaded = load_path(&path);
        assert!(!loaded.config.allows("opencode"));
        assert_eq!(loaded.config.on_close, OnClose::Tray);
        assert!(loaded.warnings.is_empty());

        std::fs::write(&path, "[\n").unwrap();
        let broken = load_path(&path);
        assert_eq!(broken.config, Config::default());
        assert!(!broken.warnings.is_empty());
    }
}

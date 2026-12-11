use std::{collections::BTreeMap, ffi::CStr, path::PathBuf};

use anyhow::Context;

use crate::keybindings::{self, Keys};

const DEFAULT_SESSIONS_DIR: &str = "~/path/to/my/repositories";
const DEFAULT_POPUP_COMMAND: &str = "lazygit";
const FALLBACK_SHELL: &str = "/bin/sh";
#[cfg(target_os = "macos")]
const DEFAULT_FONT_FAMILY: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
const DEFAULT_FONT_FAMILY: &str = "DejaVu Sans Mono";

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Config {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    pub sessions_dir: String,
    pub popup_command: String,
    pub font: FontConfig,
    pub keys: BTreeMap<String, Keys>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shell: None,
            sessions_dir: DEFAULT_SESSIONS_DIR.to_string(),
            popup_command: DEFAULT_POPUP_COMMAND.to_string(),
            font: FontConfig::default(),
            keys: keybindings::defaults(),
        }
    }
}

impl gpui::Global for Config {}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct FontConfig {
    pub family: String,
    pub size: u8,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            family: DEFAULT_FONT_FAMILY.to_string(),
            size: 14,
        }
    }
}

impl Config {
    pub fn shell(&self) -> String {
        self.shell.clone().unwrap_or_else(login_shell)
    }

    pub fn sessions_dir(&self) -> PathBuf {
        match self.sessions_dir.strip_prefix("~/") {
            Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
            None => PathBuf::from(&self.sessions_dir),
        }
    }

    pub fn new() -> anyhow::Result<Self> {
        let config_dir = std::env::home_dir()
            .ok_or(anyhow::anyhow!("Failed to find home dir"))?
            .join(".config/pitty");

        let config_path = config_dir.join("config.toml");

        std::fs::create_dir_all(&config_dir).context("Failed to create config directory")?;

        let conf = if std::fs::exists(&config_path)? {
            let conf_str = &std::fs::read_to_string(&config_path)?;
            toml::from_str(conf_str)?
        } else {
            let default_config = Config::default();
            std::fs::write(config_path, &toml::to_string(&default_config)?)?;
            default_config
        };

        Ok(conf)
    }
}

fn login_shell() -> String {
    let entry = unsafe { libc::getpwuid(libc::getuid()) };
    if entry.is_null() {
        return FALLBACK_SHELL.to_string();
    }
    let shell = unsafe { CStr::from_ptr((*entry).pw_shell) };
    match shell.to_str() {
        Ok(shell) if !shell.is_empty() => shell.to_string(),
        _ => FALLBACK_SHELL.to_string(),
    }
}

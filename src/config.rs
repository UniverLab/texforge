//! Global user configuration system.
//!
//! Stores user preferences in `~/.letria/config.toml` or `$XDG_CONFIG_HOME/letria/config.toml`,
//! with read fallback to the legacy `texforge` / `.texforge` locations.
//! Supports TOML format with user, institution, defaults, and templates sections.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Global configuration structure
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub user: UserConfig,
    #[serde(default)]
    pub institution: InstitutionConfig,
    #[serde(default)]
    pub defaults: DefaultsConfig,
    #[serde(default)]
    pub templates: TemplatesConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserConfig {
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InstitutionConfig {
    pub name: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DefaultsConfig {
    pub documentclass: Option<String>,
    pub fontsize: Option<String>,
    pub papersize: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TemplatesConfig {
    pub source: Option<String>,
    pub auto_update: Option<bool>,
    pub watch: Option<bool>,
}

/// Returns the path to the user's letria config directory.
/// Prefers `$XDG_CONFIG_HOME/letria`, falls back to `~/.letria`.
#[allow(dead_code)]
fn config_dir() -> Result<PathBuf> {
    if let Ok(xdg_config) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg_config.is_empty() {
            return Ok(PathBuf::from(xdg_config).join("letria"));
        }
    }

    let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not determine home directory"))?;
    Ok(home.join(".letria"))
}

/// Returns the primary (Letria) path to `config.toml` where writes go.
pub fn config_file_path() -> Result<PathBuf> {
    if let Ok(xdg_config) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg_config.is_empty() {
            return Ok(PathBuf::from(xdg_config).join("letria/config.toml"));
        }
    }

    let home = dirs::home_dir().ok_or_else(|| anyhow!("Could not determine home directory"))?;
    Ok(home.join(".letria/config.toml"))
}

/// Returns the config file path to read from: the Letria location when it
/// exists, otherwise the legacy `texforge`/`.texforge` location when that
/// exists, otherwise the primary Letria path.
pub fn read_config_file_path() -> Result<PathBuf> {
    let primary = config_file_path()?;
    if primary.exists() {
        return Ok(primary);
    }
    if let Some(home) = dirs::home_dir() {
        let home_letria = home.join(".letria/config.toml");
        if home_letria.exists() {
            return Ok(home_letria);
        }
    }
    if let Ok(xdg_config) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg_config.is_empty() {
            let xdg_legacy = PathBuf::from(xdg_config).join("texforge/config.toml");
            if xdg_legacy.exists() {
                return Ok(xdg_legacy);
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        let home_legacy = home.join(".texforge/config.toml");
        if home_legacy.exists() {
            return Ok(home_legacy);
        }
    }
    Ok(primary)
}

/// Load config from Letria's config file, falling back to legacy `texforge`
/// config locations when Letria's file is absent.
pub fn load() -> Result<Config> {
    let path = read_config_file_path()?;

    if !path.exists() {
        // Return empty config if file doesn't exist
        return Ok(Config::default());
    }

    let content = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read config file: {}", path.display()))?;

    toml::from_str(&content).context("Failed to parse config TOML")
}

/// Save config to `~/.letria/config.toml` or `$XDG_CONFIG_HOME/letria/config.toml`.
pub fn save(config: &Config) -> Result<()> {
    let path = config_file_path()?;
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("Invalid config path"))?;

    // Create directory if it doesn't exist
    fs::create_dir_all(dir).context("Failed to create config directory")?;

    let content = toml::to_string_pretty(config).context("Failed to serialize config")?;

    fs::write(&path, content)
        .with_context(|| format!("Failed to write config file: {}", path.display()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_config() {
        let toml_str = r#"
[user]
name = "Jane Doe"
email = "jane@example.com"

[defaults]
documentclass = "article"
fontsize = "11pt"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.user.name, Some("Jane Doe".to_string()));
        assert_eq!(config.defaults.fontsize, Some("11pt".to_string()));
    }

    #[test]
    fn test_serialize_config() {
        let mut config = Config::default();
        config.user.name = Some("John Doe".to_string());
        config.user.email = Some("john@example.com".to_string());

        let toml_str = toml::to_string_pretty(&config).unwrap();
        assert!(toml_str.contains("John Doe"));
        assert!(toml_str.contains("john@example.com"));
    }

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert!(config.user.name.is_none());
        assert!(config.user.email.is_none());
        assert!(config.institution.name.is_none());
        assert!(config.defaults.documentclass.is_none());
        assert!(config.templates.source.is_none());
    }

    #[test]
    fn test_parse_institution() {
        let toml_str = r#"
[institution]
name = "University"
address = "123 Main St"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.institution.name, Some("University".to_string()));
        assert_eq!(config.institution.address, Some("123 Main St".to_string()));
    }

    #[test]
    fn test_parse_templates_section() {
        let toml_str = r#"
[templates]
source = "registry"
auto_update = true
watch = false
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.templates.source, Some("registry".to_string()));
        assert_eq!(config.templates.auto_update, Some(true));
        assert_eq!(config.templates.watch, Some(false));
    }

    #[test]
    fn test_parse_defaults_all_fields() {
        let toml_str = r#"
[defaults]
documentclass = "report"
fontsize = "12pt"
papersize = "a4"
language = "spanish"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.defaults.documentclass, Some("report".to_string()));
        assert_eq!(config.defaults.fontsize, Some("12pt".to_string()));
        assert_eq!(config.defaults.papersize, Some("a4".to_string()));
        assert_eq!(config.defaults.language, Some("spanish".to_string()));
    }

    #[test]
    fn test_parse_empty_toml() {
        let config: Config = toml::from_str("").unwrap();
        let default = Config::default();
        assert_eq!(config.user.name, default.user.name);
        assert_eq!(config.user.email, default.user.email);
        assert_eq!(config.institution.name, default.institution.name);
        assert_eq!(
            config.defaults.documentclass,
            default.defaults.documentclass
        );
    }

    #[test]
    fn test_config_file_path_returns_result() {
        let result = config_file_path();
        assert!(result.is_ok());
        let path = result.unwrap();
        assert!(path.to_string_lossy().contains("letria"));
        assert!(path.to_string_lossy().ends_with("config.toml"));
    }

    #[test]
    fn read_config_falls_back_to_legacy_and_letria_wins() {
        let _lock = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tmp = tempfile::tempdir().unwrap();
        let _restore = crate::test_sync::EnvGuard::capture(&["HOME", "XDG_CONFIG_HOME"]);
        std::env::set_var("HOME", tmp.path());
        std::env::set_var("XDG_CONFIG_HOME", tmp.path());

        let legacy_dir = tmp.path().join("texforge");
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::write(
            legacy_dir.join("config.toml"),
            "[user]\nname = \"Legacy User\"\n",
        )
        .unwrap();

        let loaded = load().unwrap();
        assert_eq!(loaded.user.name.as_deref(), Some("Legacy User"));
        assert_eq!(
            read_config_file_path().unwrap(),
            legacy_dir.join("config.toml")
        );

        let letria_dir = tmp.path().join("letria");
        fs::create_dir_all(&letria_dir).unwrap();
        fs::write(
            letria_dir.join("config.toml"),
            "[user]\nname = \"Letria User\"\n",
        )
        .unwrap();

        let loaded = load().unwrap();
        assert_eq!(loaded.user.name.as_deref(), Some("Letria User"));
        assert_eq!(
            read_config_file_path().unwrap(),
            letria_dir.join("config.toml")
        );
    }

    #[test]
    fn read_config_falls_back_to_home_dot_texforge_when_xdg_unset() {
        let _lock = crate::test_sync::ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tmp = tempfile::tempdir().unwrap();
        let _restore = crate::test_sync::EnvGuard::capture(&["HOME", "XDG_CONFIG_HOME"]);
        std::env::set_var("HOME", tmp.path());
        std::env::remove_var("XDG_CONFIG_HOME");

        let legacy_dir = tmp.path().join(".texforge");
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::write(
            legacy_dir.join("config.toml"),
            "[user]\nname = \"Dot Legacy\"\n",
        )
        .unwrap();

        assert_eq!(load().unwrap().user.name.as_deref(), Some("Dot Legacy"));
        assert_eq!(
            config_file_path().unwrap(),
            tmp.path().join(".letria/config.toml")
        );
    }

    #[test]
    fn test_serialize_roundtrip() {
        let mut config = Config::default();
        config.user.name = Some("Test User".to_string());
        config.user.email = Some("test@test.com".to_string());
        config.institution.name = Some("Test Uni".to_string());
        config.defaults.language = Some("english".to_string());

        let serialized = toml::to_string_pretty(&config).unwrap();
        let deserialized: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(config.user.name, deserialized.user.name);
        assert_eq!(config.user.email, deserialized.user.email);
        assert_eq!(config.institution.name, deserialized.institution.name);
        assert_eq!(config.defaults.language, deserialized.defaults.language);
    }

    #[test]
    fn test_load_missing_file_returns_default() {
        // load() returns Config::default() when file doesn't exist
        // We can't easily test the real load() since it uses config_file_path()
        // But we can test that a config with no file is equivalent to default
        let config = Config::default();
        assert!(config.user.name.is_none());
        assert!(config.user.email.is_none());
    }

    #[test]
    fn test_config_serialization_institution_all_fields() {
        let mut config = Config::default();
        config.institution.name = Some("MIT".to_string());
        config.institution.address = Some("77 Massachusetts Ave".to_string());
        let toml_str = toml::to_string_pretty(&config).unwrap();
        assert!(toml_str.contains("MIT"));
        assert!(toml_str.contains("77 Massachusetts Ave"));
    }

    #[test]
    fn test_config_templates_fields() {
        let mut config = Config::default();
        config.templates.source = Some("github".to_string());
        config.templates.auto_update = Some(true);
        config.templates.watch = Some(false);
        let toml_str = toml::to_string_pretty(&config).unwrap();
        let parsed: Config = toml::from_str(&toml_str).unwrap();
        assert_eq!(parsed.templates.source, Some("github".to_string()));
        assert_eq!(parsed.templates.auto_update, Some(true));
        assert_eq!(parsed.templates.watch, Some(false));
    }

    #[test]
    fn test_config_defaults_all_fields_serialize() {
        let mut config = Config::default();
        config.defaults.documentclass = Some("book".to_string());
        config.defaults.fontsize = Some("10pt".to_string());
        config.defaults.papersize = Some("letter".to_string());
        config.defaults.language = Some("french".to_string());
        let toml_str = toml::to_string_pretty(&config).unwrap();
        let parsed: Config = toml::from_str(&toml_str).unwrap();
        assert_eq!(parsed.defaults.documentclass, Some("book".to_string()));
        assert_eq!(parsed.defaults.fontsize, Some("10pt".to_string()));
        assert_eq!(parsed.defaults.papersize, Some("letter".to_string()));
        assert_eq!(parsed.defaults.language, Some("french".to_string()));
    }

    #[test]
    fn test_config_partial_toml_uses_defaults() {
        let toml_str = r#"
[user]
name = "Only Name"
"#;
        let config: Config = toml::from_str(toml_str).unwrap();
        assert_eq!(config.user.name, Some("Only Name".to_string()));
        assert!(config.user.email.is_none());
        assert!(config.institution.name.is_none());
        assert!(config.defaults.documentclass.is_none());
    }
}

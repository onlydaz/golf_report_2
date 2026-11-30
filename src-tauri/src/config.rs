//! Application settings read from `config.toml` (see `config.example.toml`).
//!
//! Lookup order: current working directory, then the directory of the executable.
//! Missing file or missing keys fall back to the defaults below.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "config.toml";
/// Folder name under `~/.config` and `/etc` for installed builds.
const APP_DIR: &str = "golf-report-v2";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub database: DbConfig,
    pub measurement: MeasurementConfig,
    pub recipe_transfer: crate::recipe::transfer::TransferConfig,
}

/// Reference bend limits only; measured values and OK/NG come from the PLC.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all(serialize = "camelCase"))]
pub struct MeasurementConfig {
    #[serde(default = "StationSettings::reference_limits")]
    pub butt: StationSettings,
    #[serde(default = "StationSettings::reference_limits")]
    pub tip: StationSettings,
}

impl Default for MeasurementConfig {
    fn default() -> Self {
        Self { butt: StationSettings::reference_limits(), tip: StationSettings::reference_limits() }
    }
}

/// A station table given in the file replaces the defaults as a whole: keys left
/// out are shown as "not configured".
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
// Ignore obsolete measurement keys in existing TOML files.
#[serde(default, rename_all(serialize = "camelCase"))]
pub struct StationSettings {
    pub bend_min_mm: Option<f32>,
    pub bend_max_mm: Option<f32>,
}

impl StationSettings {
    fn reference_limits() -> Self {
        Self { bend_min_mm: Some(50.0), bend_max_mm: Some(200.0) }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DbConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Written as-is, no URL encoding needed.
    pub password: String,
    /// Created at startup if missing.
    pub dbname: String,
    pub max_connections: u32,
}

impl Default for DbConfig {
    fn default() -> Self {
        Self {
            host: "localhost".into(),
            port: 5432,
            user: "postgres".into(),
            password: "postgres".into(),
            dbname: "golf_report".into(),
            max_connections: 5,
        }
    }
}

impl AppConfig {
    /// Load `config.toml`; on a missing or invalid file, log and use the defaults.
    pub fn load() -> Self {
        let Some(path) = find_file() else {
            crate::logging::Entry::new("WARN", "Ứng dụng", "config_missing", "Không tìm thấy config.toml; sử dụng cấu hình mặc định").send();
            return Self::default();
        };
        match std::fs::read_to_string(&path)
            .map_err(|e| {
                crate::logging::Entry::new("ERROR", "Ứng dụng", "config_read_failed", "Không đọc được config.toml; sử dụng cấu hình mặc định")
                    .detail(format!("I/O={:?}", e.kind())).send();
                e.to_string()
            })
            .and_then(|s| toml::from_str(&s).map_err(|e| {
                // Never include TOML source lines: they can contain the database password.
                crate::logging::Entry::new("ERROR", "Ứng dụng", "config_parse_failed", "Cấu hình config.toml không hợp lệ; sử dụng cấu hình mặc định")
                    .detail(format!("byte_range={:?}", e.span())).send();
                e.to_string()
            }))
        {
            Ok(cfg) => {
                crate::logging::Entry::new("INFO", "Ứng dụng", "config_loaded", "Đã đọc cấu hình config.toml").send();
                cfg
            }
            Err(_) => {
                Self::default()
            }
        }
    }
}

fn find_file() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok().map(|d| d.join(FILE_NAME));
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(FILE_NAME)));
    // Installed builds (.deb/AppImage): the exe sits in /usr/bin or a temp mount,
    // so also look in the per-user and system config directories.
    let user = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|d| d.join(APP_DIR).join(FILE_NAME));
    let system = Some(PathBuf::from("/etc").join(APP_DIR).join(FILE_NAME));
    [cwd, exe, user, system].into_iter().flatten().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_file_keeps_defaults() {
        let cfg: AppConfig = toml::from_str("[database]\npassword = \"p@ss:/#?\"\n").unwrap();
        assert_eq!(cfg.database.password, "p@ss:/#?");
        assert_eq!(cfg.database.host, "localhost");
        assert_eq!(cfg.database.max_connections, 5);
        let empty: AppConfig = toml::from_str("").unwrap();
        assert_eq!(empty.database.dbname, DbConfig::default().dbname);
        // Old `url` key is rejected instead of silently ignored.
        assert!(toml::from_str::<AppConfig>("[database]\nurl = \"x\"\n").is_err());
    }

    #[test]
    fn measurement_defaults_and_override() {
        let cfg: AppConfig = toml::from_str("").unwrap();
        assert_eq!(cfg.measurement.butt.bend_min_mm, Some(50.0));
        assert_eq!(cfg.measurement.tip.bend_max_mm, Some(200.0));
        let cfg: AppConfig =
            toml::from_str("[measurement.tip]\nbend_max_mm = 180.0\nload_kg = 2.5\npush_dist_mm = 8.0\npositions_mm = [75.0]\n").unwrap();
        assert_eq!(cfg.measurement.tip.bend_max_mm, Some(180.0));
        assert_eq!(cfg.measurement.tip.bend_min_mm, None);
        assert_eq!(cfg.measurement.butt.bend_min_mm, Some(50.0));
    }
}

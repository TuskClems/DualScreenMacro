use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const DEFAULT_SECONDARY_URL: &str = "https://endangered-according-proof-copy.trycloudflare.com";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WebConfig {
    pub url: String,
    /// "auto" (Chrome -> Edge) | "chrome" | "edge"
    pub browser: String,
    /// Legacy boolean kept for backward compatibility.
    /// If `window_style` is empty, `true` maps to `"kiosk"` and `false` maps to `"fullscreen_app"`.
    pub kiosk_mode: bool,
    /// "fullscreen_app" | "kiosk" | "maximized"
    pub window_style: String,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            url: DEFAULT_SECONDARY_URL.to_string(),
            browser: "auto".to_string(),
            kiosk_mode: false,
            window_style: "fullscreen_app".to_string(),
        }
    }
}

impl WebConfig {
    pub fn effective_window_style(&self) -> &str {
        let s = self.window_style.trim();
        if s.eq_ignore_ascii_case("kiosk") {
            "kiosk"
        } else if s.eq_ignore_ascii_case("maximized") {
            "maximized"
        } else if s.eq_ignore_ascii_case("fullscreen_app") {
            "fullscreen_app"
        } else if self.kiosk_mode {
            "kiosk"
        } else {
            "fullscreen_app"
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PrimaryScreenConfig {
    pub enabled: bool,
    /// "web" | "desktop"
    pub mode: String,
    pub web: WebConfig,
    pub desktop: DesktopConfig,
}

impl Default for PrimaryScreenConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: "web".to_string(),
            web: WebConfig {
                url: String::new(),
                browser: "auto".to_string(),
                kiosk_mode: false,
                window_style: "maximized".to_string(),
            },
            desktop: DesktopConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DesktopConfig {
    pub app_path: String,
    pub app_args: String,
    pub process_name: String,
    pub window_title_contains: String,
    /// "maximize" | "borderless_fullscreen" | "fit_work_area"
    pub placement_mode: String,
    pub launch_if_not_running: bool,
    pub launch_timeout_secs: u64,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            app_path: String::new(),
            app_args: String::new(),
            process_name: String::new(),
            window_title_contains: String::new(),
            placement_mode: "maximize".to_string(),
            launch_if_not_running: true,
            launch_timeout_secs: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfig {
    /// "web" | "desktop"
    pub mode: String,
    /// "auto" (first non-primary display) or exact device name e.g. "\\\\.\\DISPLAY2"
    pub target_monitor: String,
    pub extend_wait_ms: u64,
    pub auto_close_runner_ms: u64,
    pub swap_screens: bool,
    pub pinned_staff_hw_id: String,
    pub pinned_customer_hw_id: String,
    pub primary: PrimaryScreenConfig,
    pub web: WebConfig,
    pub desktop: DesktopConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            mode: "web".to_string(),
            target_monitor: "auto".to_string(),
            extend_wait_ms: 1500,
            auto_close_runner_ms: 2500,
            swap_screens: false,
            pinned_staff_hw_id: String::new(),
            pinned_customer_hw_id: String::new(),
            primary: PrimaryScreenConfig::default(),
            web: WebConfig::default(),
            desktop: DesktopConfig::default(),
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("QueueDisplayMacro")
    } else if let Ok(exe) = std::env::current_exe() {
        exe.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        PathBuf::from(".")
    }
}

/// Portable-first config resolution:
/// If `config.json` exists next to the executable, use it.
/// Otherwise use `%APPDATA%\QueueDisplayMacro\config.json`.
pub fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let portable = dir.join("config.json");
            if portable.exists() {
                return portable;
            }
        }
    }
    app_data_dir().join("config.json")
}

pub fn browser_profile_dir() -> PathBuf {
    browser_profile_dir_for("secondary")
}

pub fn browser_profile_dir_for(slot: &str) -> PathBuf {
    let safe = match slot {
        "primary" => "primary",
        _ => "secondary",
    };
    app_data_dir().join(format!("browser-profile-{safe}"))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SlotRecord {
    pub hwnd: isize,
    pub pid: u32,
    pub url: String,
    pub style: String,
    pub process_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct ManagedSession {
    pub primary: Option<SlotRecord>,
    pub secondary: Option<SlotRecord>,
}

pub fn session_path() -> PathBuf {
    app_data_dir().join("session.json")
}

pub fn load_session() -> ManagedSession {
    let Ok(raw) = fs::read_to_string(session_path()) else {
        return ManagedSession::default();
    };
    serde_json::from_str::<ManagedSession>(&raw).unwrap_or_default()
}

pub fn save_session(session: &ManagedSession) -> Result<(), String> {
    let path = session_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create session directory {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(session)
        .map_err(|e| format!("Failed to serialize session: {e}"))?;
    fs::write(&path, json)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    Ok(())
}

pub fn update_session_slot(slot: &str, record: Option<SlotRecord>) {
    let mut session = load_session();
    if slot == "primary" {
        session.primary = record;
    } else {
        session.secondary = record;
    }
    let _ = save_session(&session);
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    serde_json::from_str::<AppConfig>(&raw).unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) -> Result<PathBuf, String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config directory {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize configuration: {e}"))?;
    fs::write(&path, json)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_values() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.mode, "web");
        assert_eq!(cfg.target_monitor, "auto");
        assert_eq!(cfg.extend_wait_ms, 1500);
        assert_eq!(cfg.auto_close_runner_ms, 2500);
        assert!(!cfg.swap_screens);
        assert_eq!(cfg.pinned_staff_hw_id, "");
        assert_eq!(cfg.pinned_customer_hw_id, "");
        assert_eq!(cfg.web.url, DEFAULT_SECONDARY_URL);
        assert_eq!(cfg.web.browser, "auto");
        assert!(!cfg.web.kiosk_mode);
        assert_eq!(cfg.web.effective_window_style(), "fullscreen_app");
        assert!(cfg.primary.enabled);
        assert_eq!(cfg.primary.mode, "web");
        assert_eq!(cfg.primary.web.url, "");
        assert_eq!(cfg.primary.web.effective_window_style(), "maximized");
        assert_eq!(cfg.desktop.placement_mode, "maximize");
        assert!(cfg.desktop.launch_if_not_running);
        assert_eq!(cfg.desktop.launch_timeout_secs, 10);
    }

    #[test]
    fn config_round_trip_json() {
        let mut cfg = AppConfig::default();
        cfg.mode = "desktop".to_string();
        cfg.target_monitor = "\\\\.\\DISPLAY2".to_string();
        cfg.swap_screens = true;
        cfg.pinned_staff_hw_id = "\\\\?\\DISPLAY#LEN40BA#1".to_string();
        cfg.pinned_customer_hw_id = "\\\\?\\DISPLAY#DELA123#2".to_string();
        cfg.desktop.app_path = "C:\\Queue\\QueueBoard.exe".to_string();
        cfg.desktop.process_name = "QueueBoard.exe".to_string();
        cfg.desktop.placement_mode = "borderless_fullscreen".to_string();

        let json = serde_json::to_string(&cfg).expect("serialize");
        let parsed: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn partial_json_uses_defaults() {
        let raw = r#"{ "mode": "desktop", "web": { "url": "https://example.com" } }"#;
        let parsed: AppConfig = serde_json::from_str(raw).expect("deserialize partial");
        assert_eq!(parsed.mode, "desktop");
        assert_eq!(parsed.target_monitor, "auto");
        assert_eq!(parsed.web.url, "https://example.com");
        assert_eq!(parsed.web.browser, "auto");
        assert_eq!(parsed.desktop.launch_timeout_secs, 10);
        assert!(parsed.desktop.launch_if_not_running);
        assert!(parsed.primary.enabled);
        assert_eq!(parsed.primary.web.effective_window_style(), "maximized");
    }

    #[test]
    fn managed_session_round_trip_json() {
        let session = ManagedSession {
            primary: Some(SlotRecord {
                hwnd: 1001,
                pid: 4242,
                url: "https://staff.local".to_string(),
                style: "maximized".to_string(),
                process_name: "chrome.exe".to_string(),
            }),
            secondary: Some(SlotRecord {
                hwnd: 2002,
                pid: 5353,
                url: DEFAULT_SECONDARY_URL.to_string(),
                style: "fullscreen_app".to_string(),
                process_name: "chrome.exe".to_string(),
            }),
        };
        let json = serde_json::to_string(&session).expect("serialize session");
        let parsed: ManagedSession = serde_json::from_str(&json).expect("deserialize session");
        assert_eq!(session, parsed);
    }
}

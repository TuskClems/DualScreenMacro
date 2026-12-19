pub mod app_discovery;
pub mod config;
pub mod display;
pub mod shortcut;
pub mod window_mgr;

use serde::{Deserialize, Serialize};
use std::thread;
use std::time::Duration;
use tauri::{LogicalSize, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder};

use config::AppConfig;
use display::MonitorInfo;
use window_mgr::WindowEntry;

pub struct AppState {
    pub runner_mode: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupInfo {
    pub runner_mode: bool,
    pub config_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewRoles {
    pub staff_device: Option<String>,
    pub customer_device: Option<String>,
    pub is_pinned: bool,
    pub is_swapped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepLog {
    pub label: String,
    pub status: String, // "ok" | "error" | "warn"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroResult {
    pub ok: bool,
    pub steps: Vec<StepLog>,
    pub error: Option<String>,
    pub monitors: Vec<MonitorInfo>,
}

fn describe_role_source(cfg: &AppConfig) -> &'static str {
    let pinned = !cfg.pinned_staff_hw_id.trim().is_empty()
        || !cfg.pinned_customer_hw_id.trim().is_empty();
    match (pinned, cfg.swap_screens) {
        (true, true) => "Hardware Pin • Swapped",
        (true, false) => "Hardware Pin",
        (false, true) => "Auto • Swapped",
        (false, false) => "Auto",
    }
}

fn place_screens(
    cfg: &AppConfig,
    monitors: &[MonitorInfo],
    staff_mon: Option<&MonitorInfo>,
    customer_mon: Option<&MonitorInfo>,
    steps: &mut Vec<StepLog>,
) -> Result<(), String> {
    let own_pid = std::process::id();

    // Place Monitor 2 (Customer Screen) first.
    if let Some(target) = customer_mon {
        let secondary_res = if cfg.mode.eq_ignore_ascii_case("desktop") {
            window_mgr::launch_or_move_desktop_app("secondary", &cfg.desktop, target, own_pid)
        } else {
            window_mgr::launch_web_on_monitor(
                "secondary",
                &cfg.web,
                target,
                &config::browser_profile_dir_for("secondary"),
                own_pid,
            )
        };

        let secondary_label = if cfg.mode.eq_ignore_ascii_case("desktop") {
            "Monitor 2 — Desktop Queue App"
        } else {
            "Monitor 2 — Web Queue Display"
        };

        match secondary_res {
            Ok(detail) => {
                steps.push(StepLog {
                    label: secondary_label.to_string(),
                    status: "ok".to_string(),
                    detail,
                });
            }
            Err(err) => {
                steps.push(StepLog {
                    label: secondary_label.to_string(),
                    status: "error".to_string(),
                    detail: err.clone(),
                });
                return Err(err);
            }
        }
    } else {
        let err = "No secondary monitor found to place the queue display on.".to_string();
        steps.push(StepLog {
            label: "Monitor 2 — Queue Display".to_string(),
            status: "error".to_string(),
            detail: err.clone(),
        });
        return Err(err);
    }

    // Place Monitor 1 (Staff Screen) last so focus lands cleanly on the staff screen.
    if cfg.primary.enabled {
        let primary_configured = if cfg.primary.mode.eq_ignore_ascii_case("desktop") {
            !cfg.primary.desktop.app_path.trim().is_empty()
                || !cfg.primary.desktop.process_name.trim().is_empty()
                || !cfg.primary.desktop.window_title_contains.trim().is_empty()
        } else {
            !cfg.primary.web.url.trim().is_empty()
        };

        if !primary_configured {
            steps.push(StepLog {
                label: "Monitor 1 — Main Screen".to_string(),
                status: "warn".to_string(),
                detail: "Skipped — enter a URL or pick an app to open on Monitor 1.".to_string(),
            });
        } else if let Some(primary_mon) = staff_mon {
            let primary_res = if cfg.primary.mode.eq_ignore_ascii_case("desktop") {
                window_mgr::launch_or_move_desktop_app(
                    "primary",
                    &cfg.primary.desktop,
                    primary_mon,
                    own_pid,
                )
            } else {
                window_mgr::launch_web_on_monitor(
                    "primary",
                    &cfg.primary.web,
                    primary_mon,
                    &config::browser_profile_dir_for("primary"),
                    own_pid,
                )
            };

            let primary_label = if cfg.primary.mode.eq_ignore_ascii_case("desktop") {
                "Monitor 1 — Desktop Staff App"
            } else {
                "Monitor 1 — Web Staff Screen"
            };

            match primary_res {
                Ok(detail) => {
                    steps.push(StepLog {
                        label: primary_label.to_string(),
                        status: "ok".to_string(),
                        detail,
                    });
                }
                Err(err) => {
                    steps.push(StepLog {
                        label: primary_label.to_string(),
                        status: "error".to_string(),
                        detail: err.clone(),
                    });
                    return Err(err);
                }
            }
        }
    }

    let _ = monitors;
    Ok(())
}

pub fn execute_macro_pipeline(cfg: &AppConfig) -> MacroResult {
    let mut steps = Vec::new();

    // Step 1: Ensure Extend mode (at least 2 active displays).
    let monitors = match display::ensure_extend_mode(cfg.extend_wait_ms) {
        Ok((did_switch, list)) => {
            steps.push(StepLog {
                label: "Extend Displays".to_string(),
                status: "ok".to_string(),
                detail: if did_switch {
                    format!("Switched to Extend mode ({} monitors active).", list.len())
                } else {
                    format!("Already extended ({} monitors active).", list.len())
                },
            });
            list
        }
        Err(err) => {
            steps.push(StepLog {
                label: "Extend Displays".to_string(),
                status: "error".to_string(),
                detail: err.clone(),
            });
            return MacroResult {
                ok: false,
                steps,
                error: Some(err),
                monitors: display::list_monitors(),
            };
        }
    };

    // Step 2: Resolve Staff & Customer monitors via Hardware ID pin / Auto / Swap.
    let (staff_mon, customer_mon) = display::resolve_monitor_pair(
        &monitors,
        &cfg.target_monitor,
        &cfg.pinned_staff_hw_id,
        &cfg.pinned_customer_hw_id,
        cfg.swap_screens,
    );

    if let Some(c) = &customer_mon {
        let staff_desc = staff_mon
            .as_ref()
            .map(|s| format!("#{} [{}]", s.index, s.hardware_key))
            .unwrap_or_else(|| "None".to_string());
        steps.push(StepLog {
            label: format!("Assign Screens ({})", describe_role_source(cfg)),
            status: "ok".to_string(),
            detail: format!(
                "Staff → {staff_desc} | Customer → #{} [{}] ({}x{}).",
                c.index, c.hardware_key, c.width, c.height
            ),
        });
    } else {
        let err = "No secondary monitor found to place the queue display on.".to_string();
        steps.push(StepLog {
            label: "Assign Screens".to_string(),
            status: "error".to_string(),
            detail: err.clone(),
        });
        return MacroResult {
            ok: false,
            steps,
            error: Some(err),
            monitors,
        };
    }

    match place_screens(
        cfg,
        &monitors,
        staff_mon.as_ref(),
        customer_mon.as_ref(),
        &mut steps,
    ) {
        Ok(()) => MacroResult {
            ok: true,
            steps,
            error: None,
            monitors,
        },
        Err(err) => MacroResult {
            ok: false,
            steps,
            error: Some(err),
            monitors,
        },
    }
}

pub fn execute_stop_pipeline(cfg: &AppConfig) -> MacroResult {
    let own_pid = std::process::id();
    let session = config::load_session();
    let mut steps = Vec::new();

    let sec_desk = if cfg.mode.eq_ignore_ascii_case("desktop") {
        Some(&cfg.desktop)
    } else {
        None
    };
    if let Some(msg) = window_mgr::stop_slot_window(session.secondary.as_ref(), sec_desk, own_pid) {
        steps.push(StepLog {
            label: "Stop Monitor 2".to_string(),
            status: "ok".to_string(),
            detail: msg,
        });
    }

    let pri_desk = if cfg.primary.mode.eq_ignore_ascii_case("desktop") {
        Some(&cfg.primary.desktop)
    } else {
        None
    };
    if let Some(msg) = window_mgr::stop_slot_window(session.primary.as_ref(), pri_desk, own_pid) {
        steps.push(StepLog {
            label: "Stop Monitor 1".to_string(),
            status: "ok".to_string(),
            detail: msg,
        });
    }

    let _ = config::save_session(&config::ManagedSession::default());

    if steps.is_empty() {
        steps.push(StepLog {
            label: "Stop Displays".to_string(),
            status: "warn".to_string(),
            detail: "No managed display windows were running.".to_string(),
        });
    }

    MacroResult {
        ok: true,
        steps,
        error: None,
        monitors: display::list_monitors(),
    }
}

#[tauri::command]
async fn stop_displays(config_override: Option<AppConfig>) -> MacroResult {
    let cfg = config_override.unwrap_or_else(config::load_config);
    tauri::async_runtime::spawn_blocking(move || execute_stop_pipeline(&cfg))
        .await
        .unwrap_or_else(|e| MacroResult {
            ok: false,
            steps: Vec::new(),
            error: Some(format!("Internal task error: {e}")),
            monitors: display::list_monitors(),
        })
}

#[tauri::command]
fn get_startup_info(state: State<'_, AppState>) -> StartupInfo {
    StartupInfo {
        runner_mode: state.runner_mode,
        config_path: config::config_path().to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn get_config() -> AppConfig {
    config::load_config()
}

#[tauri::command]
fn save_config(cfg: AppConfig) -> Result<(), String> {
    config::save_config(&cfg).map(|_| ())
}

#[tauri::command]
fn list_monitors() -> Vec<MonitorInfo> {
    display::list_monitors()
}

#[tauri::command]
fn list_windows() -> Vec<WindowEntry> {
    window_mgr::list_visible_windows(std::process::id())
}

#[tauri::command]
async fn discover_apps() -> Vec<app_discovery::DiscoveredApp> {
    tauri::async_runtime::spawn_blocking(|| {
        let windows = window_mgr::list_visible_windows(std::process::id());
        app_discovery::discover_apps(&windows)
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn scan_folder_exes(folder_path: String) -> Result<Vec<app_discovery::DiscoveredApp>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cleaned = folder_path.trim().trim_matches('"').trim();
        let path = std::path::Path::new(cleaned);
        if !path.is_dir() {
            return Err(format!("\"{cleaned}\" is not a folder."));
        }
        Ok(app_discovery::scan_directory_for_exes(path, 3, "Folder"))
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn pick_app_folder() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Select App Folder (Auto-Detects .exe)")
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
fn open_windows_display_settings() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("cmd.exe")
        .args(["/C", "start", "", "ms-settings:display"])
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| format!("Could not open Windows Display Settings: {e}"))?;
    Ok(())
}

#[tauri::command]
fn resolve_preview_roles(config_override: Option<AppConfig>) -> PreviewRoles {
    let cfg = config_override.unwrap_or_else(config::load_config);
    let monitors = display::list_monitors();
    let (staff, customer) = display::resolve_monitor_pair(
        &monitors,
        &cfg.target_monitor,
        &cfg.pinned_staff_hw_id,
        &cfg.pinned_customer_hw_id,
        cfg.swap_screens,
    );
    let is_pinned = !cfg.pinned_staff_hw_id.trim().is_empty()
        || !cfg.pinned_customer_hw_id.trim().is_empty();
    PreviewRoles {
        staff_device: staff.map(|m| m.device_name),
        customer_device: customer.map(|m| m.device_name),
        is_pinned,
        is_swapped: cfg.swap_screens,
    }
}

#[tauri::command]
fn pin_current_monitors(config_override: Option<AppConfig>) -> Result<AppConfig, String> {
    let mut cfg = config_override.unwrap_or_else(config::load_config);
    let monitors = display::list_monitors();
    if monitors.len() < 2 {
        return Err("Connect and extend at least 2 monitors before pinning by Hardware ID.".to_string());
    }
    let (staff, customer) = display::resolve_monitor_pair(
        &monitors,
        &cfg.target_monitor,
        &cfg.pinned_staff_hw_id,
        &cfg.pinned_customer_hw_id,
        cfg.swap_screens,
    );
    let (Some(s), Some(c)) = (staff, customer) else {
        return Err("Could not resolve 2 distinct monitors to pin.".to_string());
    };
    if s.device_name.eq_ignore_ascii_case(&c.device_name) {
        return Err("Staff and Customer monitors must be 2 distinct displays.".to_string());
    }
    cfg.pinned_staff_hw_id = s.hardware_id;
    cfg.pinned_customer_hw_id = c.hardware_id;
    cfg.swap_screens = false;
    cfg.target_monitor = "auto".to_string();
    config::save_config(&cfg)?;
    Ok(cfg)
}

#[tauri::command]
fn clear_monitor_pins(config_override: Option<AppConfig>) -> Result<AppConfig, String> {
    let mut cfg = config_override.unwrap_or_else(config::load_config);
    cfg.pinned_staff_hw_id.clear();
    cfg.pinned_customer_hw_id.clear();
    cfg.swap_screens = false;
    config::save_config(&cfg)?;
    Ok(cfg)
}

#[tauri::command]
fn swap_screens_config(config_override: Option<AppConfig>) -> Result<AppConfig, String> {
    let mut cfg = config_override.unwrap_or_else(config::load_config);
    let has_pin = !cfg.pinned_staff_hw_id.trim().is_empty()
        || !cfg.pinned_customer_hw_id.trim().is_empty();
    if has_pin {
        std::mem::swap(&mut cfg.pinned_staff_hw_id, &mut cfg.pinned_customer_hw_id);
        cfg.swap_screens = false;
        cfg.target_monitor = "auto".to_string();
    } else {
        cfg.swap_screens = !cfg.swap_screens;
    }
    config::save_config(&cfg)?;
    Ok(cfg)
}

#[tauri::command]
async fn pick_exe_file() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("Select Queue System Executable")
            .add_filter("Executable", &["exe"])
            .pick_file()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

#[tauri::command]
async fn extend_only() -> Result<Vec<MonitorInfo>, String> {
    let wait_ms = config::load_config().extend_wait_ms;
    tauri::async_runtime::spawn_blocking(move || display::ensure_extend_mode(wait_ms).map(|(_, m)| m))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn run_macro(config_override: Option<AppConfig>) -> MacroResult {
    let cfg = config_override.unwrap_or_else(config::load_config);
    if let Err(e) = config::save_config(&cfg) {
        return MacroResult {
            ok: false,
            steps: vec![StepLog {
                label: "Save Config".to_string(),
                status: "error".to_string(),
                detail: e.clone(),
            }],
            error: Some(e),
            monitors: display::list_monitors(),
        };
    }

    tauri::async_runtime::spawn_blocking(move || execute_macro_pipeline(&cfg))
        .await
        .unwrap_or_else(|e| MacroResult {
            ok: false,
            steps: Vec::new(),
            error: Some(format!("Internal task error: {e}")),
            monitors: display::list_monitors(),
        })
}

#[tauri::command]
async fn identify_monitors(app: tauri::AppHandle) -> Result<(), String> {
    let cfg = config::load_config();
    let monitors = display::list_monitors();
    let (staff, customer) = display::resolve_monitor_pair(
        &monitors,
        &cfg.target_monitor,
        &cfg.pinned_staff_hw_id,
        &cfg.pinned_customer_hw_id,
        cfg.swap_screens,
    );
    let cust_dev = customer.map(|m| m.device_name);
    let staff_dev = staff.map(|m| m.device_name);

    let overlay_w = 320i32;
    let overlay_h = 200i32;
    let mut created_labels = Vec::new();

    for m in &monitors {
        let label = format!("identify-{}", m.index);
        if let Some(existing) = app.get_webview_window(&label) {
            let _ = existing.close();
        }
        let role = if cust_dev.as_deref() == Some(m.device_name.as_str()) {
            "Customer"
        } else if staff_dev.as_deref() == Some(m.device_name.as_str()) {
            "Primary"
        } else {
            "Extra"
        };
        let url_str = format!(
            "identify.html?num={}&res={}x{}&role={}",
            m.index, m.width, m.height, role
        );
        let cx = m.x + (m.width - overlay_w) / 2;
        let cy = m.y + (m.height - overlay_h) / 2;

        if let Ok(win) = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url_str.into()))
            .title("Identify Monitor")
            .inner_size(overlay_w as f64, overlay_h as f64)
            .decorations(false)
            .always_on_top(true)
            .resizable(false)
            .skip_taskbar(true)
            .transparent(true)
            .focused(false)
            .build()
        {
            let _ = win.set_position(PhysicalPosition::new(cx, cy));
            created_labels.push(label);
        }
    }

    let app_handle = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(2500));
        for label in created_labels {
            if let Some(win) = app_handle.get_webview_window(&label) {
                let _ = win.close();
            }
        }
    });

    Ok(())
}

#[tauri::command]
async fn create_desktop_shortcut() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| shortcut::create_desktop_shortcut("Setup Queue Display"))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
fn set_runner_window_size(window: tauri::WebviewWindow) -> Result<(), String> {
    let _ = window.set_title("Queue Display Setup");
    window
        .set_size(LogicalSize::new(490.0, 310.0))
        .map_err(|e| e.to_string())?;
    let _ = window.set_min_size(Some(LogicalSize::new(430.0, 260.0)));
    let _ = window.center();
    Ok(())
}

#[tauri::command]
fn switch_to_full_ui(window: tauri::WebviewWindow) -> Result<(), String> {
    let _ = window.set_title("Queue Display Macro");
    let _ = window.set_min_size(Some(LogicalSize::new(660.0, 580.0)));
    window
        .set_size(LogicalSize::new(820.0, 760.0))
        .map_err(|e| e.to_string())?;
    let _ = window.center();
    Ok(())
}

#[tauri::command]
fn close_app(app: tauri::AppHandle) {
    app.exit(0);
}

pub fn run(runner_mode: bool) {
    tauri::Builder::default()
        .manage(AppState { runner_mode })
        .invoke_handler(tauri::generate_handler![
            get_startup_info,
            get_config,
            save_config,
            list_monitors,
            list_windows,
            discover_apps,
            scan_folder_exes,
            pick_app_folder,
            open_windows_display_settings,
            resolve_preview_roles,
            pin_current_monitors,
            clear_monitor_pins,
            swap_screens_config,
            pick_exe_file,
            extend_only,
            run_macro,
            stop_displays,
            identify_monitors,
            create_desktop_shortcut,
            set_runner_window_size,
            switch_to_full_ui,
            close_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Queue Display Macro");
}

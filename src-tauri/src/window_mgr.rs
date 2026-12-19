use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ACCESS_DENIED, HWND, LPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SetForegroundWindow,
    SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_MAXIMIZE, SW_RESTORE, SW_SHOW, WM_CLOSE,
    WS_CAPTION, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

use crate::config::{self, DesktopConfig, SlotRecord, WebConfig};
use crate::display::MonitorInfo;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowEntry {
    pub hwnd: isize,
    pub title: String,
    pub process_name: String,
    pub exe_path: String,
    pub pid: u32,
    pub is_maximized: bool,
    pub is_minimized: bool,
}

struct EnumContext {
    exclude_pid: u32,
    windows: Vec<WindowEntry>,
}

fn get_process_info(pid: u32) -> (String, String) {
    if pid == 0 {
        return (String::new(), String::new());
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return (String::new(), String::new());
        }
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 || size == 0 {
            return (String::new(), String::new());
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        let name = Path::new(&full)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| full.clone());
        (name, full)
    }
}

fn is_window_cloaked(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked: u32 = 0;
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        hr == 0 && cloaked != 0
    }
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumContext);

    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }

    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW) != 0 {
        return 1;
    }

    if is_window_cloaked(hwnd) {
        return 1;
    }

    let text_len = GetWindowTextLengthW(hwnd);
    if text_len <= 0 {
        return 1;
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == ctx.exclude_pid {
        return 1;
    }

    let mut title_buf = vec![0u16; (text_len + 1) as usize];
    let copied = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
    if copied <= 0 {
        return 1;
    }
    let title = String::from_utf16_lossy(&title_buf[..copied as usize])
        .trim()
        .to_string();
    if title.is_empty() {
        return 1;
    }

    let (process_name, exe_path) = get_process_info(pid);
    ctx.windows.push(WindowEntry {
        hwnd: hwnd as isize,
        title,
        process_name,
        exe_path,
        pid,
        is_maximized: IsZoomed(hwnd) != 0,
        is_minimized: IsIconic(hwnd) != 0,
    });
    1
}

pub fn list_visible_windows(exclude_pid: u32) -> Vec<WindowEntry> {
    let mut ctx = EnumContext {
        exclude_pid,
        windows: Vec::new(),
    };
    unsafe {
        EnumWindows(
            Some(enum_windows_proc),
            &mut ctx as *mut EnumContext as LPARAM,
        );
    }
    ctx.windows
        .sort_by(|a, b| a.process_name.to_lowercase().cmp(&b.process_name.to_lowercase()).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    ctx.windows
}

fn process_matches(actual: &str, filter: &str) -> bool {
    let a = actual.trim().to_ascii_lowercase();
    let f = filter.trim().to_ascii_lowercase();
    if f.is_empty() {
        return true;
    }
    if a == f {
        return true;
    }
    let a_stem = a.strip_suffix(".exe").unwrap_or(&a);
    let f_stem = f.strip_suffix(".exe").unwrap_or(&f);
    a_stem == f_stem
}

pub fn find_matching_window(
    windows: &[WindowEntry],
    process_name: &str,
    title_contains: &str,
) -> Option<WindowEntry> {
    let proc_f = process_name.trim();
    let title_f = title_contains.trim().to_ascii_lowercase();
    if proc_f.is_empty() && title_f.is_empty() {
        return None;
    }

    windows
        .iter()
        .find(|w| {
            let proc_ok = if proc_f.is_empty() {
                true
            } else {
                process_matches(&w.process_name, proc_f)
            };
            let title_ok = if title_f.is_empty() {
                true
            } else {
                w.title.to_ascii_lowercase().contains(&title_f)
            };
            proc_ok && title_ok
        })
        .cloned()
}

fn check_set_window_pos_error(ok: BOOL, action: &str) -> Result<(), String> {
    if ok != 0 {
        return Ok(());
    }
    let code = unsafe { GetLastError() };
    if code == ERROR_ACCESS_DENIED {
        Err(
            "Access denied moving target window. That app appears to be running as Administrator — please run Queue Display Macro as Administrator too."
                .to_string(),
        )
    } else {
        Err(format!("{action} failed (Win32 error {code})."))
    }
}

/// Moves and sizes a window onto the target monitor using a 2-pass `SetWindowPos`
/// sequence to handle Windows mixed-DPI context transitions reliably.
pub fn place_window_on_monitor(
    hwnd_val: isize,
    monitor: &MonitorInfo,
    placement_mode: &str,
) -> Result<(), String> {
    let hwnd = hwnd_val as HWND;
    unsafe {
        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
            thread::sleep(Duration::from_millis(60));
        }

        match placement_mode {
            "borderless_fullscreen" => {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let border_mask =
                    WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU;
                let new_style = style & !border_mask;
                SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);

                let flags = SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW;
                let ok1 = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    monitor.x,
                    monitor.y,
                    monitor.width,
                    monitor.height,
                    flags,
                );
                check_set_window_pos_error(ok1, "First SetWindowPos (borderless)")?;
                thread::sleep(Duration::from_millis(60));

                let ok2 = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    monitor.x,
                    monitor.y,
                    monitor.width,
                    monitor.height,
                    flags,
                );
                check_set_window_pos_error(ok2, "Second SetWindowPos (borderless)")?;
                SetForegroundWindow(hwnd);
            }
            "fit_work_area" => {
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let ok1 = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    monitor.work_x,
                    monitor.work_y,
                    monitor.work_width,
                    monitor.work_height,
                    flags,
                );
                check_set_window_pos_error(ok1, "First SetWindowPos (fit work area)")?;
                thread::sleep(Duration::from_millis(60));

                let ok2 = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    monitor.work_x,
                    monitor.work_y,
                    monitor.work_width,
                    monitor.work_height,
                    flags,
                );
                check_set_window_pos_error(ok2, "Second SetWindowPos (fit work area)")?;
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
            // Default: "maximize"
            _ => {
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let ok1 = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    monitor.work_x,
                    monitor.work_y,
                    monitor.work_width,
                    monitor.work_height,
                    flags,
                );
                check_set_window_pos_error(ok1, "First SetWindowPos (maximize)")?;
                thread::sleep(Duration::from_millis(60));

                let ok2 = SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    monitor.work_x,
                    monitor.work_y,
                    monitor.work_width,
                    monitor.work_height,
                    flags,
                );
                check_set_window_pos_error(ok2, "Second SetWindowPos (maximize)")?;
                ShowWindow(hwnd, SW_MAXIMIZE);
                SetForegroundWindow(hwnd);
            }
        }
    }
    Ok(())
}

pub fn find_browser_exe(pref: &str) -> Option<(String, String)> {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string());
    let pfx86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".to_string());
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();

    let edge_candidates = [
        PathBuf::from(&pfx86).join("Microsoft\\Edge\\Application\\msedge.exe"),
        PathBuf::from(&pf).join("Microsoft\\Edge\\Application\\msedge.exe"),
    ];
    let mut chrome_candidates = vec![
        PathBuf::from(&pf).join("Google\\Chrome\\Application\\chrome.exe"),
        PathBuf::from(&pfx86).join("Google\\Chrome\\Application\\chrome.exe"),
    ];
    if !local_app.is_empty() {
        chrome_candidates.push(PathBuf::from(&local_app).join("Google\\Chrome\\Application\\chrome.exe"));
    }

    let find_edge = || {
        edge_candidates
            .iter()
            .find(|p| p.exists())
            .map(|p| ("msedge.exe".to_string(), p.to_string_lossy().to_string()))
    };
    let find_chrome = || {
        chrome_candidates
            .iter()
            .find(|p| p.exists())
            .map(|p| ("chrome.exe".to_string(), p.to_string_lossy().to_string()))
    };

    match pref.trim().to_ascii_lowercase().as_str() {
        "edge" => find_edge().or_else(find_chrome),
        "chrome" => find_chrome().or_else(find_edge),
        // Auto prefers Google Chrome first, then Microsoft Edge.
        _ => find_chrome().or_else(find_edge),
    }
}

pub fn normalize_web_url(raw: &str) -> String {
    let u = raw.trim();
    if u.is_empty() {
        crate::config::DEFAULT_SECONDARY_URL.to_string()
    } else if u.contains("://") {
        u.to_string()
    } else {
        format!("https://{u}")
    }
}

pub fn is_window_alive(hwnd: isize) -> bool {
    hwnd != 0 && unsafe { IsWindow(hwnd as HWND) != 0 }
}

pub fn slot_record_matches(
    rec: &SlotRecord,
    expected_url: &str,
    expected_style: &str,
    expected_browser: &str,
) -> bool {
    process_matches(&rec.process_name, expected_browser)
        && rec.url.eq_ignore_ascii_case(expected_url)
        && rec.style.eq_ignore_ascii_case(expected_style)
}

pub fn is_slot_window_reusable(
    rec: &SlotRecord,
    expected_url: &str,
    expected_style: &str,
    expected_browser: &str,
) -> bool {
    is_window_alive(rec.hwnd)
        && unsafe { IsWindowVisible(rec.hwnd as HWND) != 0 }
        && slot_record_matches(rec, expected_url, expected_style, expected_browser)
}

/// Closes a window gracefully via `WM_CLOSE`, falling back to `taskkill /F /T /PID`
/// if a stubborn kiosk-locked app ignores close requests.
pub fn close_window_graceful_or_force(hwnd: isize, pid: u32) -> bool {
    let mut touched = false;
    if is_window_alive(hwnd) {
        touched = true;
        unsafe {
            PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(800) {
            if !is_window_alive(hwnd) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    if pid != 0 && (touched || is_window_alive(hwnd)) {
        let pid_str = pid.to_string();
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/T", "/PID", &pid_str])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        thread::sleep(Duration::from_millis(200));
        return true;
    }

    touched
}

/// Snaps a browser window onto `monitor` without breaking Chrome/Edge F11 fullscreen or kiosk state.
pub fn snap_browser_window(
    hwnd_val: isize,
    monitor: &MonitorInfo,
    style: &str,
) -> Result<(), String> {
    if style == "maximized" {
        return place_window_on_monitor(hwnd_val, monitor, "maximize");
    }

    // Both "kiosk" and "fullscreen_app": never call SW_MAXIMIZE (which exits F11 fullscreen).
    let hwnd = hwnd_val as HWND;
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
            thread::sleep(Duration::from_millis(60));
        }

        let flags = SWP_NOZORDER | SWP_SHOWWINDOW;
        let ok1 = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            monitor.x,
            monitor.y,
            monitor.width,
            monitor.height,
            flags,
        );
        check_set_window_pos_error(ok1, "First SetWindowPos (fullscreen browser)")?;
        thread::sleep(Duration::from_millis(60));

        let ok2 = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            monitor.x,
            monitor.y,
            monitor.width,
            monitor.height,
            flags,
        );
        check_set_window_pos_error(ok2, "Second SetWindowPos (fullscreen browser)")?;
        SetForegroundWindow(hwnd);
    }
    Ok(())
}

pub fn build_browser_args(
    web_cfg: &WebConfig,
    monitor: &MonitorInfo,
    profile_dir: &Path,
    browser_exe_name: &str,
) -> Vec<String> {
    let url = normalize_web_url(&web_cfg.url);

    let style = web_cfg.effective_window_style();
    let (pos_x, pos_y, size_w, size_h) = if style == "maximized" {
        (monitor.work_x, monitor.work_y, monitor.work_width, monitor.work_height)
    } else {
        (monitor.x, monitor.y, monitor.width, monitor.height)
    };

    let mut args = vec![
        format!("--user-data-dir={}", profile_dir.to_string_lossy()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        format!("--window-position={pos_x},{pos_y}"),
        format!("--window-size={size_w},{size_h}"),
    ];

    match style {
        "kiosk" => {
            args.push("--kiosk".to_string());
            args.push(url);
            if browser_exe_name.eq_ignore_ascii_case("msedge.exe") {
                args.push("--edge-kiosk-type=fullscreen".to_string());
            }
        }
        "maximized" => {
            args.push(format!("--app={url}"));
            args.push("--start-maximized".to_string());
        }
        _ => {
            // "fullscreen_app"
            args.push(format!("--app={url}"));
            args.push("--start-fullscreen".to_string());
        }
    }

    args
}

pub fn launch_web_on_monitor(
    slot: &str,
    web_cfg: &WebConfig,
    monitor: &MonitorInfo,
    profile_dir: &Path,
    own_pid: u32,
) -> Result<String, String> {
    let (browser_name, browser_path) = find_browser_exe(&web_cfg.browser).ok_or_else(|| {
        "Could not find Microsoft Edge or Google Chrome on this PC.".to_string()
    })?;

    let url = normalize_web_url(&web_cfg.url);
    let style = web_cfg.effective_window_style();
    let mode_label = match style {
        "kiosk" => "kiosk fullscreen",
        "maximized" => "maximized app",
        _ => "fullscreen app",
    };

    // Reuse existing browser window for this slot (idempotent repeat clicks / instant Swap Screens).
    let session = config::load_session();
    let prev_rec = if slot == "primary" {
        session.primary.as_ref()
    } else {
        session.secondary.as_ref()
    };

    if let Some(rec) = prev_rec {
        if is_slot_window_reusable(rec, &url, style, &browser_name) {
            snap_browser_window(rec.hwnd, monitor, style)?;
            return Ok(format!(
                "Re-snapped existing {browser_name} ({mode_label}) onto Monitor {} ({}x{}).",
                monitor.index, monitor.width, monitor.height
            ));
        }
        // Old managed window exists for a different URL/style — close it cleanly before relaunching.
        if is_window_alive(rec.hwnd) {
            let _ = close_window_graceful_or_force(rec.hwnd, rec.pid);
        }
    }

    std::fs::create_dir_all(profile_dir)
        .map_err(|e| format!("Failed to create isolated browser profile dir: {e}"))?;

    let existing_hwnds: HashSet<isize> = list_visible_windows(own_pid)
        .into_iter()
        .map(|w| w.hwnd)
        .collect();

    let args = build_browser_args(web_cfg, monitor, profile_dir, &browser_name);
    Command::new(&browser_path)
        .args(&args)
        .spawn()
        .map_err(|e| format!("Failed to launch {browser_name}: {e}"))?;

    // Track the newly spawned browser window and snap it onto target monitor.
    let start = Instant::now();
    let timeout = Duration::from_secs(8);
    let mut found_win: Option<WindowEntry> = None;
    while start.elapsed() < timeout {
        thread::sleep(Duration::from_millis(250));
        let windows = list_visible_windows(own_pid);
        if let Some(win) = windows.into_iter().find(|w| {
            !existing_hwnds.contains(&w.hwnd) && process_matches(&w.process_name, &browser_name)
        }) {
            found_win = Some(win);
            break;
        }
    }

    if let Some(win) = found_win {
        // Give the browser a moment to finish creating its frame.
        thread::sleep(Duration::from_millis(250));
        snap_browser_window(win.hwnd, monitor, style)?;
        config::update_session_slot(
            slot,
            Some(SlotRecord {
                hwnd: win.hwnd,
                pid: win.pid,
                url,
                style: style.to_string(),
                process_name: browser_name.clone(),
            }),
        );
        Ok(format!(
            "Launched {browser_name} ({mode_label}) and snapped it onto Monitor {} ({}x{}).",
            monitor.index, monitor.width, monitor.height
        ))
    } else {
        Ok(format!(
            "Launched {browser_name} ({mode_label}) targeting Monitor {} ({}x{}), though its window handle appeared after the 8s watch window.",
            monitor.index, monitor.width, monitor.height
        ))
    }
}

fn split_args_simple(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

pub fn launch_or_move_desktop_app(
    slot: &str,
    desk_cfg: &DesktopConfig,
    monitor: &MonitorInfo,
    own_pid: u32,
) -> Result<String, String> {
    let inferred_proc = if desk_cfg.process_name.trim().is_empty() && !desk_cfg.app_path.trim().is_empty() {
        Path::new(desk_cfg.app_path.trim())
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        desk_cfg.process_name.trim().to_string()
    };

    let title_filter = desk_cfg.window_title_contains.trim();

    if inferred_proc.is_empty() && title_filter.is_empty() && desk_cfg.app_path.trim().is_empty() {
        return Err(
            "Desktop App mode is not configured yet. Pick a running window or browse to the queue app .exe."
                .to_string(),
        );
    }

    // 1. Check currently running windows first.
    let windows = list_visible_windows(own_pid);
    if let Some(existing) = find_matching_window(&windows, &inferred_proc, title_filter) {
        place_window_on_monitor(existing.hwnd, monitor, &desk_cfg.placement_mode)?;
        config::update_session_slot(
            slot,
            Some(SlotRecord {
                hwnd: existing.hwnd,
                pid: existing.pid,
                url: String::new(),
                style: desk_cfg.placement_mode.clone(),
                process_name: existing.process_name.clone(),
            }),
        );
        return Ok(format!(
            "Moved \"{}\" ({}) to Monitor {} ({}x{}, {}).",
            existing.title,
            existing.process_name,
            monitor.index,
            monitor.width,
            monitor.height,
            desk_cfg.placement_mode
        ));
    }

    // 2. If not running, optionally launch app_path and wait for its window.
    if !desk_cfg.launch_if_not_running {
        return Err(
            "Target desktop window is not running, and \"Launch if not running\" is disabled."
                .to_string(),
        );
    }

    let app_path_raw = desk_cfg.app_path.trim();
    if app_path_raw.is_empty() {
        return Err(
            "Target desktop window is not running, and no .exe path is configured to launch it."
                .to_string(),
        );
    }

    // Automatically resolve a pasted directory path to its main .exe when possible.
    let resolved_exe = crate::app_discovery::resolve_exe_from_path(app_path_raw)?;
    let resolved_str = resolved_exe.to_string_lossy().to_string();
    let launch_proc = if inferred_proc.is_empty() {
        resolved_exe
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        inferred_proc.clone()
    };

    let mut cmd = Command::new(&resolved_exe);
    if !desk_cfg.app_args.trim().is_empty() {
        cmd.args(split_args_simple(&desk_cfg.app_args));
    }
    if let Some(parent) = resolved_exe.parent() {
        if parent.exists() {
            cmd.current_dir(parent);
        }
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch \"{resolved_str}\": {e}"))?;
    let spawned_pid = child.id();

    let timeout = Duration::from_secs(desk_cfg.launch_timeout_secs.max(2));
    let start = Instant::now();
    while start.elapsed() < timeout {
        thread::sleep(Duration::from_millis(300));
        let now_windows = list_visible_windows(own_pid);

        let matched = find_matching_window(&now_windows, &launch_proc, title_filter)
            .or_else(|| now_windows.into_iter().find(|w| w.pid == spawned_pid));

        if let Some(win) = matched {
            thread::sleep(Duration::from_millis(200));
            place_window_on_monitor(win.hwnd, monitor, &desk_cfg.placement_mode)?;
            config::update_session_slot(
                slot,
                Some(SlotRecord {
                    hwnd: win.hwnd,
                    pid: win.pid,
                    url: String::new(),
                    style: desk_cfg.placement_mode.clone(),
                    process_name: win.process_name.clone(),
                }),
            );
            return Ok(format!(
                "Launched and moved \"{}\" ({}) to Monitor {} ({}x{}, {}).",
                win.title,
                win.process_name,
                monitor.index,
                monitor.width,
                monitor.height,
                desk_cfg.placement_mode
            ));
        }
    }

    Err(format!(
        "Launched \"{resolved_str}\", but no matching visible window appeared within {}s.",
        desk_cfg.launch_timeout_secs.max(2)
    ))
}

/// Closes a managed slot window (tracked in `session.json` and/or matching `desk_cfg`).
/// Uses graceful `WM_CLOSE`, falling back to `taskkill /F /T /PID` for stubborn kiosk-locked apps.
pub fn stop_slot_window(
    slot_rec: Option<&SlotRecord>,
    desk_cfg: Option<&DesktopConfig>,
    own_pid: u32,
) -> Option<String> {
    let mut closed = Vec::new();

    if let Some(rec) = slot_rec {
        if close_window_graceful_or_force(rec.hwnd, rec.pid) {
            let label = if !rec.process_name.is_empty() {
                rec.process_name.clone()
            } else {
                format!("PID {}", rec.pid)
            };
            closed.push(label);
        }
    }

    if let Some(d) = desk_cfg {
        let inferred_proc = if d.process_name.trim().is_empty() && !d.app_path.trim().is_empty() {
            Path::new(d.app_path.trim())
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            d.process_name.trim().to_string()
        };
        let title_f = d.window_title_contains.trim();
        if !inferred_proc.is_empty() || !title_f.is_empty() {
            let windows = list_visible_windows(own_pid);
            if let Some(win) = find_matching_window(&windows, &inferred_proc, title_f) {
                if close_window_graceful_or_force(win.hwnd, win.pid) {
                    closed.push(format!("\"{}\" ({})", win.title, win.process_name));
                }
            }
        }
    }

    if closed.is_empty() {
        None
    } else {
        Some(format!("Closed {}.", closed.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_window(hwnd: isize, proc_name: &str, title: &str) -> WindowEntry {
        WindowEntry {
            hwnd,
            title: title.to_string(),
            process_name: proc_name.to_string(),
            exe_path: String::new(),
            pid: hwnd as u32 * 10,
            is_maximized: false,
            is_minimized: false,
        }
    }

    #[test]
    fn find_window_matches_process_with_or_without_exe() {
        let windows = vec![
            sample_window(1, "notepad.exe", "notes.txt - Notepad"),
            sample_window(2, "QueueBoard.exe", "Lobby Queue Display"),
        ];
        let by_stem = find_matching_window(&windows, "queueboard", "").expect("stem match");
        assert_eq!(by_stem.hwnd, 2);

        let by_full = find_matching_window(&windows, "QueueBoard.exe", "lobby").expect("both");
        assert_eq!(by_full.hwnd, 2);

        let by_title_only = find_matching_window(&windows, "", "Queue Display").expect("title");
        assert_eq!(by_title_only.hwnd, 2);

        assert!(find_matching_window(&windows, "QueueBoard.exe", "missing").is_none());
        assert!(find_matching_window(&windows, "", "").is_none());
    }

    #[test]
    fn browser_args_include_isolated_profile_and_position() {
        let monitor = MonitorInfo {
            index: 2,
            device_name: "\\\\.\\DISPLAY2".to_string(),
            friendly_name: "Tablet".to_string(),
            hardware_id: String::new(),
            hardware_key: String::new(),
            x: 1920,
            y: 0,
            width: 2560,
            height: 1600,
            work_x: 1920,
            work_y: 0,
            work_width: 2560,
            work_height: 1552,
            is_primary: false,
        };
        let web_cfg = WebConfig {
            url: "queue.local:8080".to_string(),
            browser: "edge".to_string(),
            kiosk_mode: false,
            window_style: "fullscreen_app".to_string(),
        };
        let args = build_browser_args(
            &web_cfg,
            &monitor,
            Path::new("C:\\Data\\browser-profile"),
            "msedge.exe",
        );
        assert!(args.contains(&"--user-data-dir=C:\\Data\\browser-profile".to_string()));
        assert!(args.contains(&"--window-position=1920,0".to_string()));
        assert!(args.contains(&"--window-size=2560,1600".to_string()));
        assert!(args.contains(&"--app=https://queue.local:8080".to_string()));
        assert!(args.contains(&"--start-fullscreen".to_string()));
    }

    #[test]
    fn browser_args_kiosk_mode_for_edge() {
        let monitor = MonitorInfo {
            index: 2,
            device_name: "\\\\.\\DISPLAY2".to_string(),
            friendly_name: "TV".to_string(),
            hardware_id: String::new(),
            hardware_key: String::new(),
            x: 1920,
            y: 0,
            width: 1920,
            height: 1080,
            work_x: 1920,
            work_y: 0,
            work_width: 1920,
            work_height: 1040,
            is_primary: false,
        };
        let web_cfg = WebConfig {
            url: "https://example.com/queue".to_string(),
            browser: "edge".to_string(),
            kiosk_mode: true,
            window_style: String::new(),
        };
        let args = build_browser_args(
            &web_cfg,
            &monitor,
            Path::new("C:\\Data\\profile"),
            "msedge.exe",
        );
        assert!(args.contains(&"--kiosk".to_string()));
        assert!(args.contains(&"https://example.com/queue".to_string()));
        assert!(args.contains(&"--edge-kiosk-type=fullscreen".to_string()));
    }

    #[test]
    fn browser_args_maximized_mode_uses_work_area() {
        let monitor = MonitorInfo {
            index: 1,
            device_name: "\\\\.\\DISPLAY1".to_string(),
            friendly_name: "Laptop".to_string(),
            hardware_id: String::new(),
            hardware_key: String::new(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            work_x: 0,
            work_y: 0,
            work_width: 1920,
            work_height: 1032,
            is_primary: true,
        };
        let web_cfg = WebConfig {
            url: "https://staff.local/teller".to_string(),
            browser: "chrome".to_string(),
            kiosk_mode: false,
            window_style: "maximized".to_string(),
        };
        let args = build_browser_args(
            &web_cfg,
            &monitor,
            Path::new("C:\\Data\\profile-primary"),
            "chrome.exe",
        );
        assert!(args.contains(&"--window-position=0,0".to_string()));
        assert!(args.contains(&"--window-size=1920,1032".to_string()));
        assert!(args.contains(&"--app=https://staff.local/teller".to_string()));
        assert!(args.contains(&"--start-maximized".to_string()));
        assert!(!args.contains(&"--start-fullscreen".to_string()));
    }

    #[test]
    fn split_args_handles_quotes() {
        let parts = split_args_simple("--mode \"full screen\" --port 8080");
        assert_eq!(parts, vec!["--mode", "full screen", "--port", "8080"]);
    }

    #[test]
    fn normalize_web_url_prepends_https_and_uses_default_when_blank() {
        assert_eq!(normalize_web_url("example.com/queue"), "https://example.com/queue");
        assert_eq!(normalize_web_url("http://127.0.0.1:5173"), "http://127.0.0.1:5173");
        assert_eq!(normalize_web_url("   "), crate::config::DEFAULT_SECONDARY_URL);
    }

    #[test]
    fn slot_record_matches_checks_browser_url_and_style() {
        let rec = SlotRecord {
            hwnd: 99,
            pid: 1234,
            url: "https://example.com/board".to_string(),
            style: "fullscreen_app".to_string(),
            process_name: "chrome.exe".to_string(),
        };
        assert!(slot_record_matches(&rec, "https://example.com/board", "fullscreen_app", "chrome.exe"));
        assert!(!slot_record_matches(&rec, "https://other.com", "fullscreen_app", "chrome.exe"));
        assert!(!slot_record_matches(&rec, "https://example.com/board", "kiosk", "chrome.exe"));
        assert!(!slot_record_matches(&rec, "https://example.com/board", "fullscreen_app", "msedge.exe"));
    }
}

use serde::{Deserialize, Serialize};
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::Display::{SetDisplayConfig, SDC_APPLY, SDC_TOPOLOGY_EXTEND};
use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR,
    MONITORINFOEXW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 0x0000_0001;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MonitorInfo {
    pub index: usize,
    pub device_name: String,
    pub friendly_name: String,
    pub hardware_id: String,
    pub hardware_key: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: i32,
    pub work_height: i32,
    pub is_primary: bool,
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

/// Extracts a short human-readable EDID/PnP hardware signature:
/// - `\\?\DISPLAY#DELA123#5&...` -> `"DELA123"`
/// - `MONITOR\DELA123\{...}` -> `"DELA123"`
/// - fallback: trimmed input capped at 20 chars
pub fn extract_hardware_key(hardware_id: &str) -> String {
    let s = hardware_id.trim();
    if s.is_empty() {
        return String::new();
    }

    let upper = s.to_ascii_uppercase();
    if let Some(pos) = upper.find("DISPLAY#") {
        let rest = &s[pos + "DISPLAY#".len()..];
        let token = rest.split('#').next().unwrap_or("").trim();
        if !token.is_empty() {
            return token.to_string();
        }
    }

    if let Some(pos) = upper.find("MONITOR\\") {
        let rest = &s[pos + "MONITOR\\".len()..];
        let token = rest.split('\\').next().unwrap_or("").trim();
        if !token.is_empty() {
            return token.to_string();
        }
    }

    s.chars().take(20).collect()
}

fn get_display_identity(device_name_wide: &[u16]) -> (String, String) {
    let dev_str = wide_to_string(device_name_wide);
    unsafe {
        let mut friendly_name = String::new();
        let mut hardware_id = String::new();

        // Preferred stable PnP/EDID interface path.
        let mut iface_dev: DISPLAY_DEVICEW = std::mem::zeroed();
        iface_dev.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if EnumDisplayDevicesW(
            device_name_wide.as_ptr(),
            0,
            &mut iface_dev,
            EDD_GET_DEVICE_INTERFACE_NAME,
        ) != 0
        {
            let id = wide_to_string(&iface_dev.DeviceID);
            if !id.is_empty() {
                hardware_id = id;
            }
            let name = wide_to_string(&iface_dev.DeviceString);
            if !name.is_empty() {
                friendly_name = name;
            }
        }

        // Standard monitor device query (fallback for ID and friendly name).
        let mut monitor_dev: DISPLAY_DEVICEW = std::mem::zeroed();
        monitor_dev.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if EnumDisplayDevicesW(device_name_wide.as_ptr(), 0, &mut monitor_dev, 0) != 0 {
            if hardware_id.is_empty() {
                let id = wide_to_string(&monitor_dev.DeviceID);
                if !id.is_empty() {
                    hardware_id = id;
                }
            }
            let name = wide_to_string(&monitor_dev.DeviceString);
            if !name.is_empty() {
                friendly_name = name;
            }
        }

        // Adapter lookup for richer friendly name when generic, and final ID fallback.
        let mut adapter_name = String::new();
        let mut adapter_id = String::new();
        let mut adapter_dev: DISPLAY_DEVICEW = std::mem::zeroed();
        adapter_dev.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        for idx in 0..16 {
            if EnumDisplayDevicesW(null(), idx, &mut adapter_dev, 0) == 0 {
                break;
            }
            if wide_to_string(&adapter_dev.DeviceName).eq_ignore_ascii_case(&dev_str) {
                adapter_name = wide_to_string(&adapter_dev.DeviceString);
                adapter_id = wide_to_string(&adapter_dev.DeviceID);
                break;
            }
        }

        if friendly_name.is_empty() {
            friendly_name = if !adapter_name.is_empty() {
                adapter_name
            } else {
                dev_str.clone()
            };
        } else if (friendly_name == "Generic PnP Monitor"
            || friendly_name == "Generic Non-PnP Monitor")
            && !adapter_name.is_empty()
        {
            friendly_name = format!("{friendly_name} ({adapter_name})");
        }

        if hardware_id.is_empty() {
            hardware_id = if !adapter_id.is_empty() {
                adapter_id
            } else {
                dev_str
            };
        }

        (friendly_name, hardware_id)
    }
}

unsafe extern "system" fn monitor_enum_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam as *mut Vec<MonitorInfo>);
    let mut info: MONITORINFOEXW = std::mem::zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;

    if GetMonitorInfoW(hmonitor, &mut info as *mut MONITORINFOEXW as *mut _) != 0 {
        let rc = info.monitorInfo.rcMonitor;
        let work = info.monitorInfo.rcWork;
        let device_name = wide_to_string(&info.szDevice);
        let (friendly_name, hardware_id) = get_display_identity(&info.szDevice);
        let hardware_key = extract_hardware_key(&hardware_id);
        let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

        list.push(MonitorInfo {
            index: 0,
            device_name,
            friendly_name,
            hardware_id,
            hardware_key,
            x: rc.left,
            y: rc.top,
            width: rc.right - rc.left,
            height: rc.bottom - rc.top,
            work_x: work.left,
            work_y: work.top,
            work_width: work.right - work.left,
            work_height: work.bottom - work.top,
            is_primary,
        });
    }
    1
}

pub fn list_monitors() -> Vec<MonitorInfo> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            null(),
            Some(monitor_enum_proc),
            &mut monitors as *mut Vec<MonitorInfo> as LPARAM,
        );
    }

    // Sort consistently: Primary first, then remaining left-to-right (x, then y).
    monitors.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.x.cmp(&b.x))
            .then_with(|| a.y.cmp(&b.y))
    });

    for (idx, m) in monitors.iter_mut().enumerate() {
        m.index = idx + 1;
    }

    monitors
}

/// Ensures Windows is in Extend display mode with at least 2 active monitors.
/// Returns `Ok((did_switch, monitors))`.
pub fn ensure_extend_mode(wait_ms: u64) -> Result<(bool, Vec<MonitorInfo>), String> {
    let initial = list_monitors();
    if initial.len() >= 2 {
        return Ok((false, initial));
    }

    // Primary API: SetDisplayConfig(SDC_TOPOLOGY_EXTEND | SDC_APPLY).
    let status = unsafe { SetDisplayConfig(0, null(), 0, null(), SDC_TOPOLOGY_EXTEND | SDC_APPLY) };
    if status != 0 {
        // Fallback: DisplaySwitch.exe /extend
        let _ = Command::new("DisplaySwitch.exe")
            .arg("/extend")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    let timeout = Duration::from_millis(wait_ms.max(5000));
    let start = Instant::now();
    while start.elapsed() < timeout {
        thread::sleep(Duration::from_millis(250));
        let current = list_monitors();
        if current.len() >= 2 {
            // Brief settle pause so Windows finishes DPI/work-area layout updates.
            thread::sleep(Duration::from_millis(400));
            return Ok((true, list_monitors()));
        }
    }

    Err(
        "Only 1 monitor was detected after requesting Extend mode. Check that the second monitor (or virtual/tablet display) is connected and powered on."
            .to_string(),
    )
}

pub fn select_primary_monitor(monitors: &[MonitorInfo]) -> Option<&MonitorInfo> {
    monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
}

pub fn select_target_monitor<'a>(
    monitors: &'a [MonitorInfo],
    target_pref: &str,
) -> Option<&'a MonitorInfo> {
    let trimmed = target_pref.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto") {
        if let Some(matched) = monitors
            .iter()
            .find(|m| m.device_name.eq_ignore_ascii_case(trimmed))
        {
            return Some(matched);
        }
    }
    monitors.iter().find(|m| !m.is_primary)
}

fn find_by_hardware_id<'a>(
    monitors: &'a [MonitorInfo],
    saved_id: &str,
    exclude_device: Option<&str>,
) -> Option<&'a MonitorInfo> {
    let trimmed = saved_id.trim();
    if trimmed.is_empty() {
        return None;
    }

    let eligible = |m: &&MonitorInfo| {
        exclude_device
            .map(|ex| !m.device_name.eq_ignore_ascii_case(ex))
            .unwrap_or(true)
    };

    // Tier 1: Exact case-insensitive hardware_id match.
    if let Some(exact) = monitors
        .iter()
        .filter(eligible)
        .find(|m| m.hardware_id.eq_ignore_ascii_case(trimmed))
    {
        return Some(exact);
    }

    // Tier 2 (port-swap resilience): Match unique hardware_key across connected monitors.
    let key = extract_hardware_key(trimmed);
    if !key.is_empty() {
        let key_matches: Vec<&MonitorInfo> = monitors
            .iter()
            .filter(eligible)
            .filter(|m| m.hardware_key.eq_ignore_ascii_case(&key))
            .collect();
        if key_matches.len() == 1 {
            return Some(key_matches[0]);
        }
    }

    None
}

/// Resolves `(staff_monitor, customer_monitor)` using Hardware ID pinning first,
/// then explicit `target_pref` / Primary fallback, and finally `swap_screens`.
pub fn resolve_monitor_pair(
    monitors: &[MonitorInfo],
    target_pref: &str,
    pinned_staff_hw_id: &str,
    pinned_customer_hw_id: &str,
    swap_screens: bool,
) -> (Option<MonitorInfo>, Option<MonitorInfo>) {
    if monitors.is_empty() {
        return (None, None);
    }

    let mut customer = find_by_hardware_id(monitors, pinned_customer_hw_id, None).cloned();
    let mut staff = find_by_hardware_id(
        monitors,
        pinned_staff_hw_id,
        customer.as_ref().map(|c| c.device_name.as_str()),
    )
    .cloned();

    // Fill unresolved customer monitor.
    if customer.is_none() {
        let staff_dev = staff.as_ref().map(|s| s.device_name.as_str());
        let trimmed = target_pref.trim();
        let pref_match = if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("auto") {
            monitors.iter().find(|m| {
                m.device_name.eq_ignore_ascii_case(trimmed)
                    && staff_dev
                        .map(|ex| !m.device_name.eq_ignore_ascii_case(ex))
                        .unwrap_or(true)
            })
        } else {
            None
        };

        customer = pref_match
            .or_else(|| {
                monitors.iter().find(|m| {
                    !m.is_primary
                        && staff_dev
                            .map(|ex| !m.device_name.eq_ignore_ascii_case(ex))
                            .unwrap_or(true)
                })
            })
            .or_else(|| {
                monitors.iter().find(|m| {
                    staff_dev
                        .map(|ex| !m.device_name.eq_ignore_ascii_case(ex))
                        .unwrap_or(true)
                })
            })
            .cloned();
    }

    // Fill unresolved staff monitor.
    if staff.is_none() {
        let cust_dev = customer.as_ref().map(|c| c.device_name.as_str());
        staff = monitors
            .iter()
            .find(|m| {
                m.is_primary
                    && cust_dev
                        .map(|ex| !m.device_name.eq_ignore_ascii_case(ex))
                        .unwrap_or(true)
            })
            .or_else(|| {
                monitors.iter().find(|m| {
                    cust_dev
                        .map(|ex| !m.device_name.eq_ignore_ascii_case(ex))
                        .unwrap_or(true)
                })
            })
            .or_else(|| monitors.first())
            .cloned();
    }

    if swap_screens {
        if let (Some(s), Some(c)) = (staff.as_ref(), customer.as_ref()) {
            if !s.device_name.eq_ignore_ascii_case(&c.device_name) {
                return (customer, staff);
            }
        }
    }

    (staff, customer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitor(idx: usize, dev: &str, primary: bool, x: i32, hw_id: &str) -> MonitorInfo {
        MonitorInfo {
            index: idx,
            device_name: dev.to_string(),
            friendly_name: format!("Display {idx}"),
            hardware_id: hw_id.to_string(),
            hardware_key: extract_hardware_key(hw_id),
            x,
            y: 0,
            width: 1920,
            height: 1080,
            work_x: x,
            work_y: 0,
            work_width: 1920,
            work_height: 1040,
            is_primary: primary,
        }
    }

    #[test]
    fn extract_hardware_key_parses_edid_and_monitor_paths() {
        assert_eq!(
            extract_hardware_key(r"\\?\DISPLAY#DELA123#5&12ab34&0&UID4356#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"),
            "DELA123"
        );
        assert_eq!(
            extract_hardware_key(r"MONITOR\LEN40BA\{4d36e96e-e325-11ce-bfc1-08002be10318}\0001"),
            "LEN40BA"
        );
        assert_eq!(extract_hardware_key("CUSTOM_DISPLAY_ID_1234567890"), "CUSTOM_DISPLAY_ID_12");
        assert_eq!(extract_hardware_key(""), "");
    }

    #[test]
    fn select_auto_picks_first_non_primary() {
        let monitors = vec![
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#LEN40BA#1"),
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#DELA123#2"),
            sample_monitor(3, "\\\\.\\DISPLAY3", false, 3840, r"\\?\DISPLAY#SAM0999#3"),
        ];
        let picked = select_target_monitor(&monitors, "auto").expect("monitor");
        assert_eq!(picked.device_name, "\\\\.\\DISPLAY2");
    }

    #[test]
    fn select_specific_device_matches_case_insensitive() {
        let monitors = vec![
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#LEN40BA#1"),
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#DELA123#2"),
            sample_monitor(3, "\\\\.\\DISPLAY3", false, 3840, r"\\?\DISPLAY#SAM0999#3"),
        ];
        let picked = select_target_monitor(&monitors, "\\\\.\\display3").expect("monitor");
        assert_eq!(picked.index, 3);
    }

    #[test]
    fn select_auto_returns_none_with_single_primary_monitor() {
        let monitors = vec![sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#LEN40BA#1")];
        assert!(select_target_monitor(&monitors, "auto").is_none());
    }

    #[test]
    fn select_primary_monitor_prefers_primary_flag() {
        let monitors = vec![
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#DELA123#2"),
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#LEN40BA#1"),
        ];
        let p = select_primary_monitor(&monitors).expect("primary");
        assert_eq!(p.device_name, "\\\\.\\DISPLAY1");
    }

    #[test]
    fn resolve_pair_survives_display_renumbering_and_primary_flip() {
        let monitors = vec![
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#DELA123#UID2"),
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#LEN40BA#UID1"),
        ];
        let (staff, customer) = resolve_monitor_pair(
            &monitors,
            "auto",
            r"\\?\DISPLAY#LEN40BA#UID1",
            r"\\?\DISPLAY#DELA123#UID2",
            false,
        );
        assert_eq!(staff.unwrap().hardware_key, "LEN40BA");
        assert_eq!(customer.unwrap().hardware_key, "DELA123");
    }

    #[test]
    fn resolve_pair_matches_unique_hardware_key_after_port_swap() {
        let monitors = vec![
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#LEN40BA#NEW_UID"),
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#DELA123#NEW_PORT_UID"),
        ];
        let (staff, customer) = resolve_monitor_pair(
            &monitors,
            "auto",
            r"\\?\DISPLAY#LEN40BA#OLD_UID",
            r"\\?\DISPLAY#DELA123#OLD_PORT_UID",
            false,
        );
        assert_eq!(staff.unwrap().device_name, "\\\\.\\DISPLAY1");
        assert_eq!(customer.unwrap().device_name, "\\\\.\\DISPLAY2");
    }

    #[test]
    fn resolve_pair_does_not_falsely_match_duplicate_monitor_models() {
        let monitors = vec![
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#SAM1111#PORT_A"),
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#SAM1111#PORT_B"),
        ];
        // Neither UID matches and SAM1111 appears twice -> falls back cleanly without collision.
        let (staff, customer) = resolve_monitor_pair(
            &monitors,
            "auto",
            r"\\?\DISPLAY#SAM1111#OLD_UID",
            "",
            false,
        );
        assert_eq!(staff.unwrap().device_name, "\\\\.\\DISPLAY1");
        assert_eq!(customer.unwrap().device_name, "\\\\.\\DISPLAY2");
    }

    #[test]
    fn resolve_pair_swaps_when_swap_screens_enabled() {
        let monitors = vec![
            sample_monitor(1, "\\\\.\\DISPLAY1", true, 0, r"\\?\DISPLAY#LEN40BA#1"),
            sample_monitor(2, "\\\\.\\DISPLAY2", false, 1920, r"\\?\DISPLAY#DELA123#2"),
        ];
        let (staff, customer) = resolve_monitor_pair(&monitors, "auto", "", "", true);
        assert_eq!(staff.unwrap().device_name, "\\\\.\\DISPLAY2");
        assert_eq!(customer.unwrap().device_name, "\\\\.\\DISPLAY1");
    }
}

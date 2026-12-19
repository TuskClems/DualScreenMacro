use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::window_mgr::WindowEntry;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiscoveredApp {
    pub name: String,
    pub exe_path: String,
    pub process_name: String,
    pub folder: String,
    /// "Running" | "Installed" | "Folder"
    pub source: String,
    pub window_title: Option<String>,
}

const IGNORED_EXE_SUBSTRINGS: &[&str] = &[
    "unins",
    "uninstall",
    "setup",
    "updater",
    "crashpad",
    "crashreporter",
    "elevate",
    "squirrel",
    "notification_helper",
    "createdump",
    "vc_redist",
    "dxsetup",
    "wow_helper",
    "nacl64",
    "chrome_proxy",
    "pwahelper",
    "vcruntime",
    "webview2",
];

const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "locales",
    "resources",
    "swiftshader",
    "cache",
    "temp",
    "logs",
    "obj",
    "windowsapps",
    "crashpad",
    "dictionaries",
];

pub fn is_ignored_exe(file_name: &str) -> bool {
    let lower = file_name.trim().to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return true;
    }
    if lower == "update.exe" {
        return true;
    }
    IGNORED_EXE_SUBSTRINGS.iter().any(|pat| lower.contains(pat))
}

fn friendly_app_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "App".to_string())
}

fn parent_folder_name(path: &Path) -> String {
    path.parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn collect_exes_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    source: &str,
    out: &mut Vec<(usize, DiscoveredApp)>,
    limit: usize,
) {
    if out.len() >= limit || depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        if out.len() >= limit {
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }

        if meta.is_dir() {
            if depth < max_depth {
                let dir_name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !IGNORED_DIRS.contains(&dir_name.as_str()) {
                    collect_exes_recursive(&path, depth + 1, max_depth, source, out, limit);
                }
            }
        } else if meta.is_file() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            if is_ignored_exe(&file_name) {
                continue;
            }
            let folder = parent_folder_name(&path);
            let name = friendly_app_name(&path);
            out.push((
                depth,
                DiscoveredApp {
                    name,
                    exe_path: path.to_string_lossy().to_string(),
                    process_name: file_name,
                    folder,
                    source: source.to_string(),
                    window_title: None,
                },
            ));
        }
    }
}

pub fn scan_directory_for_exes(dir: &Path, max_depth: usize, source: &str) -> Vec<DiscoveredApp> {
    let mut found = Vec::new();
    collect_exes_recursive(dir, 0, max_depth, source, &mut found, 300);

    // Sort: shallowest first, then exe whose stem matches parent folder name, then alphabetical.
    found.sort_by(|(da, a), (db, b)| {
        let a_match = a.name.eq_ignore_ascii_case(&a.folder);
        let b_match = b.name.eq_ignore_ascii_case(&b.folder);
        da.cmp(db)
            .then_with(|| b_match.cmp(&a_match))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    found.into_iter().map(|(_, app)| app).collect()
}

pub fn discover_apps(running_windows: &[WindowEntry]) -> Vec<DiscoveredApp> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result: Vec<DiscoveredApp> = Vec::new();

    // 1. Running windows first (always highest priority & relevance).
    for win in running_windows {
        let exe_path = win.exe_path.trim();
        if exe_path.is_empty() {
            continue;
        }
        let key = exe_path.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let p = Path::new(exe_path);
        let name = if !win.title.trim().is_empty() {
            friendly_app_name(p)
        } else {
            win.process_name.clone()
        };
        result.push(DiscoveredApp {
            name,
            exe_path: exe_path.to_string(),
            process_name: win.process_name.clone(),
            folder: parent_folder_name(p),
            source: "Running".to_string(),
            window_title: Some(win.title.clone()),
        });
    }

    // 2. Installed apps in common Windows directories.
    let mut scan_roots: Vec<(PathBuf, usize)> = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        scan_roots.push((PathBuf::from(local).join("Programs"), 2));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        scan_roots.push((PathBuf::from(pf), 2));
    }
    if let Ok(pfx86) = std::env::var("ProgramFiles(x86)") {
        scan_roots.push((PathBuf::from(pfx86), 2));
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        scan_roots.push((PathBuf::from(profile).join("Desktop"), 1));
    }
    scan_roots.push((PathBuf::from("C:\\Users\\Public\\Desktop"), 1));

    let mut installed = Vec::new();
    for (root, max_depth) in scan_roots {
        if root.is_dir() {
            for app in scan_directory_for_exes(&root, max_depth, "Installed") {
                let key = app.exe_path.to_ascii_lowercase();
                if seen.insert(key) {
                    installed.push(app);
                    if result.len() + installed.len() >= 500 {
                        break;
                    }
                }
            }
        }
        if result.len() + installed.len() >= 500 {
            break;
        }
    }

    installed.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    result.extend(installed);
    result.truncate(500);
    result
}

/// Resolves either a direct `.exe` path or a directory containing `.exe` file(s).
pub fn resolve_exe_from_path(raw: &str) -> Result<PathBuf, String> {
    let cleaned = raw.trim().trim_matches('"').trim();
    if cleaned.is_empty() {
        return Err("No application path was provided.".to_string());
    }

    let path = PathBuf::from(cleaned);
    if path.is_file() {
        return Ok(path);
    }

    if path.is_dir() {
        let exes = scan_directory_for_exes(&path, 3, "Folder");
        if exes.is_empty() {
            return Err(format!(
                "No application .exe was found inside \"{}\".",
                path.display()
            ));
        }
        if exes.len() == 1 {
            return Ok(PathBuf::from(&exes[0].exe_path));
        }

        // Prefer an .exe whose stem matches the folder name (common for Electron/Tauri/.NET apps).
        let folder_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let exact_matches: Vec<&DiscoveredApp> = exes
            .iter()
            .filter(|e| !folder_name.is_empty() && e.name.eq_ignore_ascii_case(&folder_name))
            .collect();
        if exact_matches.len() == 1 {
            return Ok(PathBuf::from(&exact_matches[0].exe_path));
        }

        let names: Vec<String> = exes.iter().take(5).map(|e| e.process_name.clone()).collect();
        return Err(format!(
            "Multiple .exe files found in folder ({}). Pick one from the search list.",
            names.join(", ")
        ));
    }

    Err(format!("Path does not exist: \"{}\".", cleaned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tuskscpry_discovery_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn is_ignored_exe_filters_uninstallers_and_keeps_real_apps() {
        assert!(is_ignored_exe("Uninstall QueueApp.exe"));
        assert!(is_ignored_exe("unins000.exe"));
        assert!(is_ignored_exe("Update.exe"));
        assert!(is_ignored_exe("crashpad_handler.exe"));
        assert!(is_ignored_exe("readme.txt"));
        assert!(!is_ignored_exe("QueueBoard.exe"));
        assert!(!is_ignored_exe("Queuing TV Display Signage.exe"));
    }

    #[test]
    fn scan_directory_and_resolve_folder_finds_single_exe_and_ignores_uninstaller() {
        let dir = make_temp_dir("single");
        fs::write(dir.join("QueueDisplay.exe"), b"").unwrap();
        fs::write(dir.join("unins000.exe"), b"").unwrap();
        fs::write(dir.join("Update.exe"), b"").unwrap();

        let resolved = resolve_exe_from_path(&dir.to_string_lossy()).expect("resolve single exe");
        assert_eq!(resolved.file_name().unwrap().to_string_lossy(), "QueueDisplay.exe");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_exe_from_path_prefers_folder_matching_exe_when_multiple() {
        let base = make_temp_dir("multi");
        let app_dir = base.join("QueueSignage");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("QueueSignage.exe"), b"").unwrap();
        fs::write(app_dir.join("HelperTool.exe"), b"").unwrap();

        let resolved = resolve_exe_from_path(&app_dir.to_string_lossy()).expect("match folder");
        assert_eq!(resolved.file_name().unwrap().to_string_lossy(), "QueueSignage.exe");

        // When no exe matches folder name, returns clear multi-exe error.
        let ambig_dir = base.join("MyFolder");
        fs::create_dir_all(&ambig_dir).unwrap();
        fs::write(ambig_dir.join("Alpha.exe"), b"").unwrap();
        fs::write(ambig_dir.join("Beta.exe"), b"").unwrap();
        let err = resolve_exe_from_path(&ambig_dir.to_string_lossy()).unwrap_err();
        assert!(err.contains("Multiple .exe files found"));

        let _ = fs::remove_dir_all(&base);
    }
}

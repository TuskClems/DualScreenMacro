use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

pub fn create_desktop_shortcut(shortcut_name: &str) -> Result<String, String> {
    let exe_path = std::env::current_exe()
        .map_err(|e| format!("Could not resolve current executable path: {e}"))?;
    let exe_str = exe_path.to_string_lossy().to_string();
    let exe_dir = exe_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let safe_name = if shortcut_name.trim().is_empty() {
        "Setup Queue Display"
    } else {
        shortcut_name.trim()
    };

    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $lnkPath = Join-Path ([Environment]::GetFolderPath('Desktop')) '{name}.lnk'; \
         $sc = $ws.CreateShortcut($lnkPath); \
         $sc.TargetPath = '{target}'; \
         $sc.Arguments = '--run'; \
         $sc.WorkingDirectory = '{workdir}'; \
         $sc.IconLocation = '{target},0'; \
         $sc.Description = 'One-click dual monitor setup for Queue Display'; \
         $sc.Save(); \
         Write-Output $lnkPath",
        name = ps_escape(safe_name),
        target = ps_escape(&exe_str),
        workdir = ps_escape(&exe_dir),
    );

    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to invoke PowerShell to create shortcut: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("Shortcut creation failed: {stderr}"));
    }

    let created = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(created)
}

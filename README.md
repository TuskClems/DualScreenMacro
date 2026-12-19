# DualScreenMacro (Queue Display Macro)

Standalone Tauri v2 Windows `.exe` for automating dual-monitor **Extend** setup and launching/placing apps across **Monitor 2 (Customer Display)** and optionally **Monitor 1 (Main / Staff Screen)**.

## Key Features

- **Dual-Screen Setup**: Configure **Monitor 2 (Customer)** and optionally **Monitor 1 (Main / Staff)** independently as either:
  - **Web URL** — Launches Edge/Chrome in separate isolated browser profiles (`browser-profile-secondary` and `browser-profile-primary`) using `Fullscreen App`, `Strict Kiosk`, or `Maximized Window` mode.
  - **Desktop App** — Places an existing Windows application with `Maximize`, `Borderless Fullscreen`, or `Fit Work Area`.
- **Hardware Monitor Pinning & 1-Click Swap**: Pins monitors by EDID/PnP Hardware Monitor ID so swapped cables or reboots keep each screen assigned to the right display. Includes a 1-click **⇄ Swap Screens** button and **Identify Screens** on-screen labels.
- **Searchable App Finder & Folder Auto-Detect**: Search installed Windows apps (Start Menu, Registry, and running windows) or paste/pick a folder path to automatically detect `.exe` executables inside it.
- **One-Click Stop & Escape Hatch**: Includes a **■ Stop Displays** button and `--stop` CLI flag to cleanly close display windows tracked in `session.json`. Defaults to non-locking `Fullscreen App` mode so staff never get trapped.
- **Problem-Friendly Troubleshooting UI**: Plain-English status and troubleshooting cards with 1-click recovery actions (*Try Extend Now*, *Windows Display Settings*, *Swap Screens*, *Refresh*).
- **1-Click Staff Shortcut**: Creates `Setup Queue Display.lnk` on the Desktop, reading the live saved configuration dynamically on every double-click.

## Quick Start

1. **Build the standalone `.exe`**:
   ```powershell
   npm.cmd install
   npm.cmd run build:exe
   ```
   Output: `src-tauri\target\release\queue-display-macro.exe`

2. **Run unit tests**:
   ```powershell
   cd src-tauri
   cargo test
   ```

3. **Configure displays**:
   - Launch `queue-display-macro.exe`.
   - Click **Identify Screens** to confirm which display is Primary (Monitor 1) vs Customer (Monitor 2).
   - Configure **Monitor 2 (Customer)** (and optionally **Monitor 1 (Main / Staff)**) using **Web URL** or **Desktop App**.
   - Click **Run Dual-Monitor Setup** to extend Windows displays if needed and position your windows.
   - Click **Create 1-Click Desktop Shortcut** to give staff a single Desktop icon.

4. **One-Click Staff Usage**:
   - Staff double-click **Setup Queue Display** on the Desktop.
   - It runs with `--run`, displays a compact status card (*"Setting up Dual Monitor…"* → *"Queue Display Ready!"*), and auto-closes on success.
   - If anything needs attention, it shows plain-English guidance with quick recovery actions.

## CLI Flags

- *(no flags)* — Opens the full admin configuration UI.
- `--run` / `--apply` — Opens the compact one-click runner card, executes the macro, and auto-closes on success.
- `--silent` — Headless mode (no window); exits `0` on success or `1` on failure.
- `--stop` — Cleanly stops displays launched by the macro.

## Config Storage

- **Portable mode**: If `config.json` exists next to `queue-display-macro.exe`, it is used automatically.
- **Default**: `%APPDATA%\QueueDisplayMacro\config.json`
- **Session tracking**: `%APPDATA%\QueueDisplayMacro\session.json`
- **Isolated browser profiles**:
  - `%APPDATA%\QueueDisplayMacro\browser-profile-secondary`
  - `%APPDATA%\QueueDisplayMacro\browser-profile-primary`

const { invoke } = window.__TAURI__.core;

const DEFAULT_SECONDARY_URL = "https://endangered-according-proof-copy.trycloudflare.com";

let currentConfig = null;
let activeScreen = "secondary";
let cachedMonitors = [];
let discoveredApps = [];
let folderScanApps = null;
let runnerCloseTimer = null;

function el(id) {
  return document.getElementById(id);
}

function escapeHtml(str) {
  return String(str || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function looksLikePath(str) {
  const s = (str || "").trim().replace(/^"|"$/g, "");
  return /^[a-zA-Z]:[\\/]/.test(s) || s.startsWith("\\\\");
}

function getEffectiveStyle(webCfg, fallbackStyle = "fullscreen_app") {
  const s = (webCfg?.window_style || "").trim();
  if (s === "kiosk" || s === "maximized" || s === "fullscreen_app") return s;
  if (webCfg?.kiosk_mode) return "kiosk";
  return fallbackStyle;
}

function ensureConfigShape(cfg) {
  const c = cfg || {};
  if (!c.web) c.web = { url: DEFAULT_SECONDARY_URL, browser: "auto", kiosk_mode: false, window_style: "fullscreen_app" };
  c.web.window_style = getEffectiveStyle(c.web, "fullscreen_app");
  if (!c.desktop) {
    c.desktop = { app_path: "", app_args: "", process_name: "", window_title_contains: "", placement_mode: "maximize", launch_if_not_running: true, launch_timeout_secs: 10 };
  }
  if (!c.primary) {
    c.primary = {
      enabled: true,
      mode: "web",
      web: { url: "", browser: "auto", kiosk_mode: false, window_style: "maximized" },
      desktop: { app_path: "", app_args: "", process_name: "", window_title_contains: "", placement_mode: "maximize", launch_if_not_running: true, launch_timeout_secs: 10 },
    };
  } else {
    if (!c.primary.web) c.primary.web = { url: "", browser: "auto", kiosk_mode: false, window_style: "maximized" };
    c.primary.web.window_style = getEffectiveStyle(c.primary.web, "maximized");
    if (!c.primary.desktop) {
      c.primary.desktop = { app_path: "", app_args: "", process_name: "", window_title_contains: "", placement_mode: "maximize", launch_if_not_running: true, launch_timeout_secs: 10 };
    }
  }
  c.swap_screens = Boolean(c.swap_screens);
  c.pinned_staff_hw_id = c.pinned_staff_hw_id || "";
  c.pinned_customer_hw_id = c.pinned_customer_hw_id || "";
  return c;
}

function getActiveScreenObj() {
  if (!currentConfig) return null;
  return activeScreen === "primary" ? currentConfig.primary : currentConfig;
}

function saveCurrentScreenFieldsToConfig() {
  if (!currentConfig) return;
  const target = getActiveScreenObj();
  if (!target) return;

  target.mode = el("tab-desktop").classList.contains("active") ? "desktop" : "web";
  const style = el("web-window-style").value || (activeScreen === "primary" ? "maximized" : "fullscreen_app");
  target.web = {
    url: el("web-url").value.trim(),
    browser: el("web-browser").value || "auto",
    kiosk_mode: style === "kiosk",
    window_style: style,
  };
  target.desktop = {
    app_path: el("desktop-app-path").value.trim(),
    app_args: el("desktop-app-args").value.trim(),
    process_name: el("desktop-process-name").value.trim(),
    window_title_contains: el("desktop-title-contains").value.trim(),
    placement_mode: el("desktop-placement").value || "maximize",
    launch_if_not_running: el("desktop-launch").checked,
    launch_timeout_secs: target.desktop?.launch_timeout_secs || 10,
  };

  if (activeScreen === "primary") {
    currentConfig.primary.enabled = el("primary-enabled").checked;
  }

  currentConfig.target_monitor = el("target-monitor").value || "auto";
  currentConfig.extend_wait_ms = Math.max(500, parseInt(el("extend-wait-ms").value, 10) || 1500);
  currentConfig.auto_close_runner_ms = Math.max(0, parseInt(el("auto-close-ms").value, 10) || 2500);
}

function setActiveTab(mode) {
  const isDesktop = mode === "desktop";
  el("tab-web").classList.toggle("active", !isDesktop);
  el("tab-web").setAttribute("aria-selected", String(!isDesktop));
  el("tab-desktop").classList.toggle("active", isDesktop);
  el("tab-desktop").setAttribute("aria-selected", String(isDesktop));
  el("panel-web").classList.toggle("hidden", isDesktop);
  el("panel-desktop").classList.toggle("hidden", !isDesktop);
  const target = getActiveScreenObj();
  if (target) target.mode = isDesktop ? "desktop" : "web";
  updateScreenPillSummaries();
  if (isDesktop && !discoveredApps.length) {
    refreshDiscoveredApps();
  }
}

function loadActiveScreenFieldsFromConfig() {
  if (!currentConfig) return;
  const isPrimary = activeScreen === "primary";
  const target = getActiveScreenObj();

  el("screen-tab-secondary").classList.toggle("active", !isPrimary);
  el("screen-tab-primary").classList.toggle("active", isPrimary);
  el("primary-enable-row").classList.toggle("hidden", !isPrimary);
  el("lbl-web-url").textContent = isPrimary ? "Staff Web URL (Monitor 1)" : "Queue Board URL (Monitor 2)";
  el("web-url").placeholder = isPrimary
    ? "https://... (staff teller page, or leave blank to skip)"
    : DEFAULT_SECONDARY_URL;

  if (isPrimary) {
    el("primary-enabled").checked = currentConfig.primary.enabled !== false;
  }

  setActiveTab(target.mode || "web");
  el("web-url").value = target.web?.url ?? (isPrimary ? "" : DEFAULT_SECONDARY_URL);
  el("web-browser").value = target.web?.browser || "auto";
  el("web-window-style").value = getEffectiveStyle(target.web, isPrimary ? "maximized" : "fullscreen_app");

  el("desktop-app-path").value = target.desktop?.app_path || "";
  el("desktop-app-args").value = target.desktop?.app_args || "";
  el("desktop-process-name").value = target.desktop?.process_name || "";
  el("desktop-title-contains").value = target.desktop?.window_title_contains || "";
  el("desktop-placement").value = target.desktop?.placement_mode || "maximize";
  el("desktop-launch").checked = target.desktop?.launch_if_not_running !== false;

  folderScanApps = null;
  hideDetectBanner();
  renderAppResults();
  updateScreenPillSummaries();
}

function switchScreen(screen) {
  if (screen === activeScreen) return;
  saveCurrentScreenFieldsToConfig();
  activeScreen = screen;
  loadActiveScreenFieldsFromConfig();
}

function updateScreenPillSummaries() {
  if (!currentConfig) return;
  const secStyle = getEffectiveStyle(currentConfig.web, "fullscreen_app");
  const secStyleShort = secStyle === "kiosk" ? "Kiosk" : secStyle === "maximized" ? "Max" : "Full";
  el("pill-summary-secondary").textContent =
    currentConfig.mode === "desktop" ? "App" : `Web • ${secStyleShort}`;

  const p = currentConfig.primary;
  if (!p.enabled) {
    el("pill-summary-primary").textContent = "OFF";
  } else if (p.mode === "desktop") {
    const hasApp = Boolean(p.desktop?.app_path || p.desktop?.process_name || p.desktop?.window_title_contains);
    el("pill-summary-primary").textContent = hasApp ? "ON • App" : "ON • Not set";
  } else {
    el("pill-summary-primary").textContent = p.web?.url?.trim() ? "ON • Web" : "ON • Not set";
  }
}

function readConfigFromForm() {
  saveCurrentScreenFieldsToConfig();
  return JSON.parse(JSON.stringify(currentConfig));
}

function applyConfigToForm(cfg) {
  currentConfig = ensureConfigShape(cfg);
  el("extend-wait-ms").value = currentConfig.extend_wait_ms ?? 1500;
  el("auto-close-ms").value = currentConfig.auto_close_runner_ms ?? 2500;
  populateMonitorSelect(cachedMonitors, currentConfig.target_monitor || "auto");
  loadActiveScreenFieldsFromConfig();
}

/* ---------- Friendly Problem Diagnosis & Status Banner ---------- */

function diagnoseIssue(rawMessage) {
  const msg = String(rawMessage || "");
  const low = msg.toLowerCase();

  if (low.includes("only 1 monitor") || low.includes("no secondary monitor")) {
    return {
      title: "Second monitor isn't active yet",
      hint: "Make sure the second monitor/TV is powered on and plugged in, then click Extend or check Windows Display Settings.",
      actions: [
        { label: "Try Extend Now", cls: "btn-primary", onClick: handleExtendOnly },
        { label: "Windows Display Settings", cls: "btn-secondary", onClick: () => invoke("open_windows_display_settings") },
      ],
    };
  }
  if (low.includes("access denied")) {
    return {
      title: "Target app is running as Administrator",
      hint: "Windows blocks a normal app from moving an admin window. Close this macro and right-click queue-display-macro.exe → Run as administrator.",
      actions: [{ label: "Retry", cls: "btn-primary", onClick: handleRunMacro }],
    };
  }
  if (low.includes("multiple .exe files")) {
    return {
      title: "Multiple apps found in that folder",
      hint: "Click one of the detected .exe files in the list below to choose which one to launch.",
      actions: [{ label: "Focus App Search", cls: "btn-secondary", onClick: () => { setActiveTab("desktop"); el("app-search-input").focus(); } }],
    };
  }
  if (low.includes("not configured yet") || low.includes("no application path")) {
    return {
      title: "Choose an app or URL first",
      hint: "Search for your app below, paste its folder path, or switch to the Web URL tab.",
      actions: [{ label: "Search Apps", cls: "btn-secondary", onClick: () => { setActiveTab("desktop"); el("app-search-input").focus(); } }],
    };
  }
  return {
    title: msg || "Something didn't finish",
    hint: "Open technical details below for the exact step log, or try again.",
    actions: [{ label: "Retry Setup", cls: "btn-primary", onClick: handleRunMacro }],
  };
}

function showStatus(type, message, steps = [], customHint = "", customActions = []) {
  const banner = el("status-banner");
  banner.className = `status-banner ${type}`;

  const icon = el("status-icon");
  icon.textContent = type === "ok" ? "✓" : type === "error" ? "!" : "i";

  let title = message;
  let hint = customHint;
  let actions = customActions;

  if (type === "error" && !customActions.length) {
    const diag = diagnoseIssue(message);
    title = diag.title;
    hint = hint || diag.hint;
    actions = diag.actions;
  }

  el("status-text").textContent = title;
  const hintEl = el("status-hint");
  if (hint) {
    hintEl.textContent = hint;
    hintEl.classList.remove("hidden");
  } else {
    hintEl.classList.add("hidden");
  }

  const actionsBox = el("status-actions");
  actionsBox.innerHTML = "";
  if (actions.length) {
    actions.forEach((a) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `btn btn-xs ${a.cls || "btn-secondary"}`;
      btn.textContent = a.label;
      btn.addEventListener("click", a.onClick);
      actionsBox.appendChild(btn);
    });
    actionsBox.classList.remove("hidden");
  } else {
    actionsBox.classList.add("hidden");
  }

  const detailsEl = el("status-details");
  const stepsBox = el("status-steps");
  stepsBox.innerHTML = "";
  if (steps && steps.length) {
    steps.forEach((s) => {
      const div = document.createElement("div");
      div.className = `step-line ${s.status}`;
      const mark = s.status === "ok" ? "✓" : s.status === "warn" ? "!" : "✕";
      div.textContent = `${mark} ${s.label}: ${s.detail}`;
      stepsBox.appendChild(div);
    });
    detailsEl.classList.remove("hidden");
    detailsEl.open = type === "error";
  } else {
    detailsEl.classList.add("hidden");
  }
}

/* ---------- Searchable App Finder & Folder Auto-Detect ---------- */

function showDetectBanner(text, isWarn = false) {
  const b = el("folder-detect-banner");
  b.textContent = text;
  b.className = `detect-banner${isWarn ? " warn" : ""}`;
}

function hideDetectBanner() {
  el("folder-detect-banner").classList.add("hidden");
}

function selectDiscoveredApp(app) {
  el("desktop-app-path").value = app.exe_path || "";
  el("desktop-process-name").value = app.process_name || "";
  if (app.window_title) {
    el("desktop-title-contains").value = app.window_title;
  } else {
    el("desktop-title-contains").value = "";
  }
  saveCurrentScreenFieldsToConfig();
  updateScreenPillSummaries();
  renderAppResults();
  showDetectBanner(`✓ Selected ${app.process_name}${app.source === "Running" ? " (currently running)" : ""}`);
}

function renderAppResults() {
  const listEl = el("app-results-list");
  const query = el("app-search-input").value.trim().toLowerCase();
  const currentExe = el("desktop-app-path").value.trim().toLowerCase();

  let items = folderScanApps !== null ? folderScanApps : discoveredApps;
  if (query && !looksLikePath(query)) {
    items = items.filter((a) =>
      `${a.name} ${a.process_name} ${a.folder} ${a.window_title || ""} ${a.exe_path}`
        .toLowerCase()
        .includes(query)
    );
  }

  listEl.innerHTML = "";
  if (!items.length) {
    const emptyMsg = folderScanApps !== null
      ? "No application .exe files found in that folder."
      : discoveredApps.length
        ? `No apps match "${query}". Paste a folder path or click Folder… / .exe….`
        : "Scanning running & installed apps…";
    listEl.innerHTML = `<div class="results-empty">${escapeHtml(emptyMsg)}</div>`;
    return;
  }

  items.slice(0, 80).forEach((app) => {
    const btn = document.createElement("button");
    btn.type = "button";
    const isSel = currentExe && app.exe_path.toLowerCase() === currentExe;
    btn.className = `app-item${isSel ? " selected" : ""}`;
    const srcCls = app.source === "Running" ? "running" : app.source === "Folder" ? "folder" : "installed";
    const sub = app.window_title ? `${app.window_title} · ${app.folder}` : app.exe_path;
    btn.innerHTML = `
      <div class="app-item-main">
        <div class="app-item-name">${escapeHtml(app.name)}</div>
        <div class="app-item-path" title="${escapeHtml(app.exe_path)}">${escapeHtml(sub)}</div>
      </div>
      <span class="src-pill ${srcCls}">${escapeHtml(app.source)}</span>
    `;
    btn.addEventListener("click", () => selectDiscoveredApp(app));
    listEl.appendChild(btn);
  });
}

async function refreshDiscoveredApps() {
  folderScanApps = null;
  hideDetectBanner();
  try {
    discoveredApps = await invoke("discover_apps");
    renderAppResults();
  } catch (err) {
    el("app-results-list").innerHTML = `<div class="results-empty">Scan failed: ${escapeHtml(err)}</div>`;
  }
}

async function detectExesInFolder(folderPath) {
  const cleaned = (folderPath || "").trim().replace(/^"|"$/g, "");
  if (!cleaned) return false;
  try {
    const exes = await invoke("scan_folder_exes", { folderPath: cleaned });
    folderScanApps = exes;
    if (exes.length === 1) {
      selectDiscoveredApp(exes[0]);
      showDetectBanner(`✓ Auto-detected ${exes[0].process_name} from folder`);
    } else if (exes.length > 1) {
      showDetectBanner(`Found ${exes.length} executables in folder — click one below to select.`, true);
      renderAppResults();
    } else {
      showDetectBanner("No application .exe found in that folder.", true);
      renderAppResults();
    }
    return true;
  } catch {
    return false;
  }
}

/* ---------- Monitors, Pinning & Swap ---------- */

function getTargetDeviceName(monitors, pref) {
  if (pref && pref !== "auto") {
    const match = monitors.find((m) => m.device_name.toLowerCase() === pref.toLowerCase());
    if (match) return match.device_name;
  }
  const nonPrimary = monitors.find((m) => !m.is_primary);
  return nonPrimary ? nonPrimary.device_name : null;
}

function populateMonitorSelect(monitors, selectedValue) {
  const sel = el("target-monitor");
  const keep = selectedValue || sel.value || "auto";
  sel.innerHTML = "";

  const autoOpt = document.createElement("option");
  autoOpt.value = "auto";
  autoOpt.textContent = "Auto — First Non-Primary Display";
  sel.appendChild(autoOpt);

  monitors.forEach((m) => {
    const opt = document.createElement("option");
    opt.value = m.device_name;
    const role = m.is_primary ? "Primary" : "Secondary";
    opt.textContent = `Monitor ${m.index} (${role}) — ${m.friendly_name} [${m.width}×${m.height}]`;
    sel.appendChild(opt);
  });

  sel.value = [...sel.options].some((o) => o.value === keep) ? keep : "auto";
}

function updatePinBadge(isPinned, isSwapped) {
  const pinBadge = el("pin-status-badge");
  const clearBtn = el("btn-clear-pin");
  if (isPinned && isSwapped) {
    pinBadge.className = "badge badge-warn";
    pinBadge.textContent = "Pinned • Swapped";
  } else if (isPinned) {
    pinBadge.className = "badge badge-ok";
    pinBadge.textContent = "Pinned by Hardware ID";
  } else if (isSwapped) {
    pinBadge.className = "badge badge-warn";
    pinBadge.textContent = "Auto • Swapped";
  } else {
    pinBadge.className = "badge badge-muted";
    pinBadge.textContent = "Auto";
  }
  clearBtn.classList.toggle("hidden", !isPinned && !isSwapped);
}

async function renderMonitors(monitors) {
  cachedMonitors = monitors || [];
  const badge = el("monitor-badge");
  const canvas = el("monitor-canvas");
  canvas.innerHTML = "";

  if (cachedMonitors.length >= 2) {
    badge.className = "badge badge-ok";
    badge.textContent = `${cachedMonitors.length} Monitors • Extended`;
  } else if (cachedMonitors.length === 1) {
    badge.className = "badge badge-warn";
    badge.textContent = "1 Monitor • Single";
  } else {
    badge.className = "badge badge-warn";
    badge.textContent = "No Monitors";
  }

  populateMonitorSelect(cachedMonitors, el("target-monitor").value || currentConfig?.target_monitor || "auto");

  let roles = {
    staff_device: null,
    customer_device: getTargetDeviceName(cachedMonitors, el("target-monitor").value),
    is_pinned: Boolean(currentConfig?.pinned_staff_hw_id || currentConfig?.pinned_customer_hw_id),
    is_swapped: Boolean(currentConfig?.swap_screens),
  };
  try {
    roles = await invoke("resolve_preview_roles", {
      configOverride: currentConfig ? readConfigFromForm() : null,
    });
  } catch {}
  updatePinBadge(roles.is_pinned, roles.is_swapped);

  if (!cachedMonitors.length) {
    canvas.innerHTML = `<div class="canvas-empty">No displays detected.</div>`;
    return;
  }

  const targetDev = roles.customer_device;
  const staffDev = roles.staff_device;
  const minX = Math.min(...cachedMonitors.map((m) => m.x));
  const minY = Math.min(...cachedMonitors.map((m) => m.y));
  const maxX = Math.max(...cachedMonitors.map((m) => m.x + m.width));
  const maxY = Math.max(...cachedMonitors.map((m) => m.y + m.height));

  const totalW = Math.max(1, maxX - minX);
  const totalH = Math.max(1, maxY - minY);
  const pad = 14;
  const cw = Math.max(200, canvas.clientWidth - pad * 2);
  const ch = Math.max(66, canvas.clientHeight - pad * 2);
  const scale = Math.min(cw / totalW, ch / totalH);

  const offsetX = (canvas.clientWidth - totalW * scale) / 2;
  const offsetY = (canvas.clientHeight - totalH * scale) / 2;

  cachedMonitors.forEach((m) => {
    const box = document.createElement("div");
    const isTarget = targetDev && m.device_name === targetDev;
    const isStaff = staffDev && m.device_name === staffDev;
    box.className = `monitor-box ${isTarget ? "target" : isStaff || m.is_primary ? "primary" : ""}`;
    box.style.left = `${offsetX + (m.x - minX) * scale}px`;
    box.style.top = `${offsetY + (m.y - minY) * scale}px`;
    box.style.width = `${Math.max(96, m.width * scale - 4)}px`;
    box.style.height = `${Math.max(62, m.height * scale - 2)}px`;

    const pillText = isTarget ? "Customer" : isStaff ? "Staff" : "Extra";
    const hwTag = m.hardware_key ? `<span class="monitor-hw">${escapeHtml(m.hardware_key)}</span>` : "";
    box.innerHTML = `
      <div class="monitor-top">
        <span class="monitor-num">#${m.index}</span>
        <span class="monitor-pill">${pillText}</span>
      </div>
      <div class="monitor-name" title="${escapeHtml(m.friendly_name)} (${escapeHtml(m.hardware_id)})">${escapeHtml(m.friendly_name)}</div>
      <div class="monitor-top">
        <span class="monitor-res">${m.width}×${m.height}</span>
        ${hwTag}
      </div>
    `;
    canvas.appendChild(box);
  });
}

/* ---------- Actions ---------- */

async function refreshMonitors() {
  try {
    const list = await invoke("list_monitors");
    await renderMonitors(list);
  } catch (err) {
    showStatus("error", `Failed to detect monitors: ${err}`);
  }
}

async function saveSettings(silent = false) {
  const cfg = readConfigFromForm();
  await invoke("save_config", { cfg });
  updateScreenPillSummaries();
  if (!silent) showStatus("ok", "Settings saved.");
  return cfg;
}

async function handleRunMacro() {
  const btn = el("btn-run-macro");
  btn.disabled = true;
  showStatus("info", "Setting up dual monitors…");
  try {
    const cfg = readConfigFromForm();
    const res = await invoke("run_macro", { configOverride: cfg });
    if (res.monitors) await renderMonitors(res.monitors);
    if (res.ok) {
      showStatus("ok", "Dual-monitor setup is ready!", res.steps || [], "Your screens are extended and placed. Click Swap Screens if they look reversed.");
    } else {
      showStatus("error", res.error || "Setup did not finish.", res.steps || []);
    }
  } catch (err) {
    showStatus("error", String(err));
  } finally {
    btn.disabled = false;
  }
}

async function handleExtendOnly() {
  showStatus("info", "Requesting Windows Extend mode…");
  try {
    const monitors = await invoke("extend_only");
    await renderMonitors(monitors);
    showStatus("ok", `Extended display active (${monitors.length} monitors detected).`);
  } catch (err) {
    showStatus("error", String(err));
  }
}

async function handlePinMonitors() {
  try {
    const updated = await invoke("pin_current_monitors", { configOverride: readConfigFromForm() });
    currentConfig = ensureConfigShape(updated);
    await renderMonitors(cachedMonitors);
    showStatus("ok", "Pinned Staff & Customer screens by EDID/PnP Hardware ID.");
  } catch (err) {
    showStatus("error", String(err));
  }
}

async function handleClearPin() {
  try {
    const updated = await invoke("clear_monitor_pins", { configOverride: readConfigFromForm() });
    currentConfig = ensureConfigShape(updated);
    await renderMonitors(cachedMonitors);
    showStatus("info", "Cleared hardware monitor pins — back to Auto mode.");
  } catch (err) {
    showStatus("error", String(err));
  }
}

async function handleSwapScreens() {
  const btn = el("btn-swap-screens");
  btn.disabled = true;
  try {
    const updated = await invoke("swap_screens_config", { configOverride: readConfigFromForm() });
    currentConfig = ensureConfigShape(updated);
    await renderMonitors(cachedMonitors);
    if (cachedMonitors.length >= 2) {
      showStatus("info", "Swapped Staff ↔ Customer screens — moving windows…");
      const res = await invoke("run_macro", { configOverride: currentConfig });
      if (res.monitors) await renderMonitors(res.monitors);
      if (res.ok) {
        showStatus("ok", "Screens swapped and re-applied!", res.steps || []);
      } else {
        showStatus("error", res.error || "Swap re-apply failed.", res.steps || []);
      }
    } else {
      showStatus("ok", "Screen assignment swapped and saved.");
    }
  } catch (err) {
    showStatus("error", String(err));
  } finally {
    btn.disabled = false;
  }
}

async function handleStopDisplays() {
  const btn = el("btn-stop-displays");
  btn.disabled = true;
  showStatus("info", "Closing managed Monitor 1 & Monitor 2 windows…");
  try {
    const res = await invoke("stop_displays", { configOverride: readConfigFromForm() });
    if (res.monitors) await renderMonitors(res.monitors);
    showStatus(res.ok ? "ok" : "error", res.ok ? "Stopped managed displays." : res.error || "Stop failed.", res.steps || []);
  } catch (err) {
    showStatus("error", String(err));
  } finally {
    btn.disabled = false;
  }
}

async function handleCreateShortcut() {
  try {
    await saveSettings(true);
    const path = await invoke("create_desktop_shortcut");
    showStatus("ok", "1-click Desktop shortcut created!", [], path);
  } catch (err) {
    showStatus("error", `Could not create shortcut: ${err}`);
  }
}

/* ---------- Compact Staff Runner View (--run) ---------- */

async function runCompactRunnerFlow() {
  if (runnerCloseTimer) {
    clearInterval(runnerCloseTimer);
    runnerCloseTimer = null;
  }

  el("admin-view").classList.add("hidden");
  el("runner-view").classList.remove("hidden");
  await invoke("set_runner_window_size");

  const icon = el("runner-icon");
  const title = el("runner-title");
  const sub = el("runner-subtitle");
  const stepsEl = el("runner-steps");
  const actions = el("runner-actions");

  icon.className = "runner-icon spinning";
  icon.textContent = "";
  title.textContent = "Setting up Dual Monitor…";
  sub.textContent = "Extending displays and launching Monitor 2 & Monitor 1.";
  stepsEl.innerHTML = "";
  actions.classList.add("hidden");

  try {
    const cfg = await invoke("get_config");
    currentConfig = ensureConfigShape(cfg);
    const res = await invoke("run_macro", { configOverride: null });

    stepsEl.innerHTML = "";
    (res.steps || []).forEach((s) => {
      const div = document.createElement("div");
      div.className = `step-line ${s.status}`;
      const mark = s.status === "ok" ? "✓" : s.status === "warn" ? "!" : "✕";
      div.textContent = `${mark} ${s.label}`;
      stepsEl.appendChild(div);
    });

    if (res.ok) {
      icon.className = "runner-icon ok";
      icon.textContent = "✓";
      title.textContent = "Queue Display Ready!";
      el("btn-runner-fix-display").classList.add("hidden");
      el("btn-runner-retry").classList.add("hidden");
      el("btn-runner-swap").classList.remove("hidden");
      actions.classList.remove("hidden");

      const waitMs = cfg.auto_close_runner_ms ?? 2500;
      if (waitMs <= 0) {
        sub.textContent = "Closing…";
        await invoke("close_app");
        return;
      }

      let remaining = Math.ceil(waitMs / 1000);
      sub.textContent = `Closing in ${remaining}s…`;
      runnerCloseTimer = setInterval(async () => {
        remaining -= 1;
        if (remaining <= 0) {
          clearInterval(runnerCloseTimer);
          runnerCloseTimer = null;
          await invoke("close_app");
        } else {
          sub.textContent = `Closing in ${remaining}s…`;
        }
      }, 1000);
    } else {
      const diag = diagnoseIssue(res.error || "");
      icon.className = "runner-icon error";
      icon.textContent = "!";
      title.textContent = diag.title;
      sub.textContent = diag.hint;
      const isDisplayIssue = (res.monitors || []).length < 2;
      el("btn-runner-fix-display").classList.toggle("hidden", !isDisplayIssue);
      el("btn-runner-swap").classList.toggle("hidden", isDisplayIssue);
      el("btn-runner-retry").classList.remove("hidden");
      actions.classList.remove("hidden");
    }
  } catch (err) {
    icon.className = "runner-icon error";
    icon.textContent = "!";
    title.textContent = "Setup Error";
    sub.textContent = String(err);
    el("btn-runner-retry").classList.remove("hidden");
    actions.classList.remove("hidden");
  }
}

/* ---------- Events & Init ---------- */

function wireEvents() {
  el("screen-tab-secondary").addEventListener("click", () => switchScreen("secondary"));
  el("screen-tab-primary").addEventListener("click", () => switchScreen("primary"));
  el("tab-web").addEventListener("click", () => setActiveTab("web"));
  el("tab-desktop").addEventListener("click", () => setActiveTab("desktop"));

  ["web-url", "web-window-style", "desktop-app-path", "desktop-process-name", "desktop-title-contains", "primary-enabled"].forEach((id) => {
    el(id).addEventListener("input", () => { saveCurrentScreenFieldsToConfig(); updateScreenPillSummaries(); });
    el(id).addEventListener("change", () => { saveCurrentScreenFieldsToConfig(); updateScreenPillSummaries(); });
  });

  // Searchable app finder & pasted-folder detection
  el("app-search-input").addEventListener("input", async (ev) => {
    const val = ev.target.value;
    if (looksLikePath(val)) {
      const scanned = await detectExesInFolder(val);
      if (scanned) return;
    } else if (folderScanApps !== null) {
      folderScanApps = null;
      hideDetectBanner();
    }
    renderAppResults();
  });

  el("desktop-app-path").addEventListener("change", async (ev) => {
    const val = ev.target.value;
    if (looksLikePath(val) && !val.trim().replace(/^"|"$/g, "").toLowerCase().endsWith(".exe")) {
      await detectExesInFolder(val);
    }
  });

  el("btn-refresh-apps").addEventListener("click", refreshDiscoveredApps);
  el("btn-browse-folder").addEventListener("click", async () => {
    const folder = await invoke("pick_app_folder");
    if (!folder) return;
    el("app-search-input").value = folder;
    await detectExesInFolder(folder);
  });
  el("btn-browse-exe").addEventListener("click", async () => {
    const chosen = await invoke("pick_exe_file");
    if (!chosen) return;
    const parts = chosen.split(/[\\/]/);
    const exeName = parts[parts.length - 1];
    selectDiscoveredApp({
      name: exeName.replace(/\.exe$/i, ""),
      exe_path: chosen,
      process_name: exeName,
      source: "Folder",
      window_title: null,
    });
  });

  el("btn-refresh-monitors").addEventListener("click", refreshMonitors);
  el("btn-identify").addEventListener("click", () => invoke("identify_monitors"));
  el("btn-pin-monitors").addEventListener("click", handlePinMonitors);
  el("btn-clear-pin").addEventListener("click", handleClearPin);
  el("btn-run-macro").addEventListener("click", handleRunMacro);
  el("btn-swap-screens").addEventListener("click", handleSwapScreens);
  el("btn-stop-displays").addEventListener("click", handleStopDisplays);
  el("btn-create-shortcut").addEventListener("click", handleCreateShortcut);
  el("btn-extend-only").addEventListener("click", handleExtendOnly);
  el("btn-open-display-settings").addEventListener("click", () => invoke("open_windows_display_settings"));
  el("btn-save-top").addEventListener("click", () => saveSettings(false).catch((e) => showStatus("error", String(e))));
  el("btn-save-config").addEventListener("click", () => saveSettings(false).catch((e) => showStatus("error", String(e))));
  el("target-monitor").addEventListener("change", () => renderMonitors(cachedMonitors));

  el("btn-runner-fix-display").addEventListener("click", () => invoke("open_windows_display_settings"));
  el("btn-runner-retry").addEventListener("click", runCompactRunnerFlow);
  el("btn-runner-swap").addEventListener("click", async () => {
    if (runnerCloseTimer) { clearInterval(runnerCloseTimer); runnerCloseTimer = null; }
    try { await invoke("swap_screens_config", { configOverride: null }); } catch {}
    await runCompactRunnerFlow();
  });
  el("btn-runner-settings").addEventListener("click", async () => {
    if (runnerCloseTimer) { clearInterval(runnerCloseTimer); runnerCloseTimer = null; }
    el("runner-view").classList.add("hidden");
    el("admin-view").classList.remove("hidden");
    await invoke("switch_to_full_ui");
    const cfg = await invoke("get_config");
    applyConfigToForm(cfg);
    await refreshMonitors();
    refreshDiscoveredApps();
  });

  window.addEventListener("resize", () => {
    if (!el("admin-view").classList.contains("hidden") && cachedMonitors.length) {
      renderMonitors(cachedMonitors);
    }
  });
}

async function init() {
  wireEvents();
  const startup = await invoke("get_startup_info");
  el("config-path-text").textContent = `Config: ${startup.config_path}`;

  if (startup.runner_mode) {
    await runCompactRunnerFlow();
    return;
  }

  const [cfg, monitors] = await Promise.all([
    invoke("get_config"),
    invoke("list_monitors"),
  ]);
  cachedMonitors = monitors;
  applyConfigToForm(cfg);
  renderMonitors(monitors);
  refreshDiscoveredApps();
}

window.addEventListener("DOMContentLoaded", init);

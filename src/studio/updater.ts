import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  EVENT_OPEN_UPDATER,
  EVENT_UPDATER_PROGRESS,
  EVENT_UPDATER_STATUS,
  PetSettings,
  UpdaterProgressPayload,
  UpdaterStatusSnapshot,
} from "../types";
import { showToast, studioState } from "./state";

let currentSnapshot: UpdaterStatusSnapshot | null = null;
let pendingGuardAction: "install" | "restart" | null = null;

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function isWindowsClient(): boolean {
  return typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
}

function getDirtyTabs() {
  return Array.from(studioState.openTabs.values()).filter(
    (tab) => tab.content !== tab.savedContent
  );
}

async function saveAllDirtyTabs(): Promise<void> {
  const dirty = getDirtyTabs();
  for (const tab of dirty) {
    await invoke("workspace_write_file", {
      relPath: tab.path,
      content: tab.content,
    });
    tab.savedContent = tab.content;
  }
  studioState.syncEditorVisualsFn?.();
}

function hideGuard(): void {
  pendingGuardAction = null;
  document.getElementById("updater-guard-box")?.classList.add("hidden");
}

function showGuard(action: "install" | "restart", message: string, allowSaveTabs: boolean): void {
  pendingGuardAction = action;
  const box = document.getElementById("updater-guard-box");
  const text = document.getElementById("updater-guard-text");
  const saveBtn = document.getElementById("updater-guard-save-btn");
  if (text) text.textContent = message;
  if (saveBtn) saveBtn.classList.toggle("hidden", !allowSaveTabs);
  box?.classList.remove("hidden");
}

export function openUpdaterModal(): void {
  const modal = document.getElementById("updater-modal");
  if (!modal) return;
  hideGuard();
  modal.style.display = "flex";
  if (currentSnapshot) {
    renderUpdaterUi(currentSnapshot);
  }
}

export function closeUpdaterModal(): void {
  const modal = document.getElementById("updater-modal");
  if (!modal) return;
  hideGuard();
  modal.style.display = "none";
}

export function syncUpdaterSettingsUi(settings: PetSettings): void {
  const toggle = document.getElementById("auto-check-updates-toggle") as HTMLInputElement | null;
  if (toggle) {
    toggle.checked = settings.autoCheckUpdates !== false;
  }
  const meta = document.getElementById("settings-updater-meta");
  if (meta) {
    const ver = currentSnapshot?.currentVersion ?? "0.1.8";
    const lastCheck = settings.lastUpdateCheckAt
      ? ` · Last checked: ${new Date(settings.lastUpdateCheckAt).toLocaleString("en-US")}`
      : "";
    meta.textContent = `Installed version: v${ver}${lastCheck}`;
  }
}

function renderStatusIcon(state: UpdaterStatusSnapshot["state"]): void {
  const el = document.getElementById("updater-status-icon");
  if (!el) return;
  if (state === "checking" || state === "downloading") {
    el.className = "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-[#ededed]";
    el.innerHTML = `<svg class="h-4 w-4 animate-spin" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M21 12a9 9 0 1 1-6.219-8.56"/></svg>`;
  } else if (state === "up_to_date" || state === "ready_to_restart") {
    el.className = "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-[#4cc38a]";
    el.innerHTML = `<svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="m9 12 2 2 4-4"/></svg>`;
  } else if (state === "available") {
    el.className = "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-[#ededed]";
    el.innerHTML = `<svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 8v8"/><path d="m8.5 12.5 3.5 3.5 3.5-3.5"/></svg>`;
  } else if (state === "error") {
    el.className = "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-[#e5484d]";
    el.innerHTML = `<svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/></svg>`;
  } else {
    el.className = "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-[#85858b]";
    el.innerHTML = `<svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>`;
  }
}

function renderProgress(payload: UpdaterProgressPayload, stageText = "Downloading update"): void {
  const wrap = document.getElementById("updater-progress-wrap");
  const bar = document.getElementById("updater-progress-bar");
  const stageEl = document.getElementById("updater-progress-stage");
  const label = document.getElementById("updater-progress-label");
  if (!wrap || !bar || !label) return;

  wrap.classList.remove("hidden");
  if (stageEl) stageEl.textContent = stageText;

  const hasTotal = typeof payload.totalBytes === "number" && payload.totalBytes > 0;
  if (hasTotal && typeof payload.percent === "number") {
    bar.classList.remove("updater-bar-indeterminate");
    bar.className = `h-full rounded-full transition-[width] duration-150 ${
      payload.percent >= 100 ? "bg-[#4cc38a]" : "bg-[#ededed]"
    }`;
    bar.style.width = `${payload.percent}%`;
    label.textContent = `${payload.percent}% · ${formatBytes(payload.downloadedBytes)} / ${formatBytes(payload.totalBytes!)}`;
  } else {
    bar.className = "h-full rounded-full bg-[#ededed] updater-bar-indeterminate";
    bar.style.width = "35%";
    label.textContent =
      payload.downloadedBytes > 0 ? `${formatBytes(payload.downloadedBytes)} downloaded` : "Connecting...";
  }
}

function renderUpdaterUi(snap: UpdaterStatusSnapshot): void {
  currentSnapshot = snap;
  syncUpdaterSettingsUi(studioState.studioPetSettings);
  renderStatusIcon(snap.state);

  // Header icon button: compact status dot + tooltip so Top Bar stays clean at 780px
  const badge = document.getElementById("updater-header-badge");
  const dot = document.getElementById("updater-header-dot");
  if (badge) {
    const highlight = snap.state === "available" || snap.state === "ready_to_restart";
    badge.classList.toggle("text-[#4cc38a]", highlight);
    if (dot) {
      dot.classList.toggle("hidden", !highlight && snap.state !== "downloading");
    }
    let label = `Check for DarkDev Assistant updates (v${snap.currentVersion})`;
    if (snap.state === "ready_to_restart") {
      label = "Restart to apply update";
    } else if (snap.state === "available" && snap.latestVersion) {
      label = `Update available: v${snap.latestVersion}`;
    } else if (snap.state === "checking") {
      label = "Checking for updates...";
    } else if (snap.state === "downloading") {
      label = `Downloading update (${snap.percent ?? 0}%)`;
    }
    badge.title = label;
    badge.setAttribute("aria-label", label);
  }

  const versionLine = document.getElementById("updater-version-line");
  const statusText = document.getElementById("updater-status-text");
  const progressWrap = document.getElementById("updater-progress-wrap");
  const progressBar = document.getElementById("updater-progress-bar");
  const progressStage = document.getElementById("updater-progress-stage");
  const progressLabel = document.getElementById("updater-progress-label");
  const notesBox = document.getElementById("updater-notes-box");
  const skipBtn = document.getElementById("updater-skip-btn") as HTMLButtonElement | null;
  const checkBtn = document.getElementById("updater-check-btn") as HTMLButtonElement | null;
  const installBtn = document.getElementById("updater-install-btn") as HTMLButtonElement | null;
  const restartBtn = document.getElementById("updater-restart-btn") as HTMLButtonElement | null;

  if (versionLine) {
    const target = snap.latestVersion ? ` → v${snap.latestVersion}` : "";
    const devSuffix = snap.devMode ? " (Dev Mode)" : "";
    versionLine.textContent = `v${snap.currentVersion}${target}${devSuffix}`;
  }

  if (notesBox) {
    if (snap.notes && snap.notes.trim()) {
      notesBox.innerHTML = renderMarkdownToHtml(snap.notes);
      notesBox.classList.remove("hidden");
    } else {
      notesBox.innerHTML = "";
      notesBox.classList.add("hidden");
    }
  }

  const isBusy = snap.state === "checking" || snap.state === "downloading";
  if (checkBtn) {
    checkBtn.disabled = isBusy;
    checkBtn.textContent = snap.state === "error" ? "Retry" : "Check Now";
    checkBtn.classList.toggle("hidden", snap.state === "downloading" || snap.state === "ready_to_restart");
  }
  if (skipBtn) {
    skipBtn.classList.toggle("hidden", snap.state !== "available" || !snap.latestVersion);
  }
  if (installBtn) {
    installBtn.classList.toggle("hidden", snap.state !== "available");
    installBtn.disabled = isBusy;
    installBtn.textContent =
      snap.canAutoInstall === false ? "Download from GitHub Releases" : "Download & Install";
  }
  if (restartBtn) {
    restartBtn.classList.toggle("hidden", snap.state !== "ready_to_restart");
  }

  if (snap.state === "checking") {
    if (progressWrap && progressBar && progressStage && progressLabel) {
      progressWrap.classList.remove("hidden");
      progressBar.className = "h-full rounded-full bg-[#ededed] updater-bar-indeterminate";
      progressBar.style.width = "35%";
      progressStage.textContent = "Checking GitHub Releases";
      progressLabel.textContent = "In progress...";
    }
  } else if (snap.state === "downloading") {
    renderProgress(
      {
        downloadedBytes: snap.downloadedBytes,
        totalBytes: snap.totalBytes,
        percent: snap.percent,
      },
      "Downloading & verifying"
    );
  } else if (snap.state === "ready_to_restart") {
    if (progressWrap && progressBar && progressStage && progressLabel) {
      progressWrap.classList.remove("hidden");
      progressBar.className = "h-full rounded-full bg-[#4cc38a] transition-[width] duration-150";
      progressBar.style.width = "100%";
      progressStage.textContent = "Verified & installed";
      progressLabel.textContent = "100%";
    }
  } else if (progressWrap) {
    progressWrap.classList.add("hidden");
  }

  if (!statusText) return;
  switch (snap.state) {
    case "idle":
      statusText.textContent = "Click \"Check Now\" to check for the latest release on GitHub.";
      break;
    case "checking":
      statusText.textContent = "Checking for the latest release...";
      break;
    case "up_to_date":
      statusText.textContent = `DarkDev Assistant is up to date (v${snap.currentVersion}).`;
      break;
    case "available":
      statusText.textContent =
        snap.canAutoInstall === false && snap.platformHint
          ? `Update v${snap.latestVersion ?? ""} is available. ${snap.platformHint}`
          : `Update v${snap.latestVersion ?? ""} is available and ready to download.`;
      break;
    case "downloading":
      statusText.textContent = "Downloading update and verifying Ed25519 signature...";
      break;
    case "ready_to_restart":
      statusText.textContent = "Update verified and ready to apply. Restart DarkDev Assistant now.";
      break;
    case "error":
      statusText.textContent = snap.error || "Failed to check for or install updates.";
      break;
  }
}

async function runManualCheck(): Promise<void> {
  hideGuard();
  try {
    const snap = await invoke<UpdaterStatusSnapshot>("updater_check", { manual: true });
    renderUpdaterUi(snap);
  } catch (err) {
    showToast(String(err), true);
  }
}

async function runInstall(bypassDirtyGuard = false): Promise<void> {
  hideGuard();
  if (currentSnapshot?.canAutoInstall === false) {
    try {
      await invoke("updater_open_releases");
    } catch (err) {
      showToast(String(err), true);
    }
    return;
  }
  // On Windows, NSIS auto-exits the app during installation, so run the dirty-tab guard before install.
  if (!bypassDirtyGuard && isWindowsClient()) {
    const dirty = getDirtyTabs();
    if (dirty.length > 0) {
      showGuard(
        "install",
        `${dirty.length} editor ${dirty.length === 1 ? "tab has" : "tabs have"} unsaved changes (${dirty.map((t) => t.path).join(", ")}). On Windows, installation will close the app automatically.`,
        true
      );
      return;
    }
  }
  try {
    await invoke("updater_download_and_install", { force: bypassDirtyGuard });
  } catch (err) {
    const msg = String(err);
    if (isWindowsClient() && msg.includes("AI Agent is still running")) {
      showGuard("install", msg, false);
    } else {
      showToast(msg, true);
    }
  }
}

async function runRestart(force = false): Promise<void> {
  hideGuard();
  if (!force) {
    const dirty = getDirtyTabs();
    if (dirty.length > 0) {
      showGuard(
        "restart",
        `${dirty.length} ${dirty.length === 1 ? "file has" : "files have"} unsaved changes in DarkDev Studio (${dirty.map((t) => t.path).join(", ")}). Save your changes before restarting.`,
        true
      );
      return;
    }
  }

  try {
    await invoke("updater_restart_app", { force });
  } catch (err) {
    showGuard("restart", String(err), false);
  }
}

export async function loadUpdaterStatus(): Promise<void> {
  try {
    const snap = await invoke<UpdaterStatusSnapshot>("updater_get_status");
    renderUpdaterUi(snap);
  } catch {
    // ignore
  }
}

export async function setupUpdaterEvents(): Promise<void> {
  document.getElementById("updater-header-badge")?.addEventListener("click", () => {
    openUpdaterModal();
    if (!currentSnapshot || currentSnapshot.state === "idle") {
      void runManualCheck();
    }
  });

  document.getElementById("settings-check-update-btn")?.addEventListener("click", () => {
    openUpdaterModal();
    void runManualCheck();
  });

  document.getElementById("auto-check-updates-toggle")?.addEventListener("change", async (event) => {
    const target = event.target as HTMLInputElement;
    try {
      const saved = await invoke<PetSettings>("set_auto_check_updates", {
        enabled: target.checked,
      });
      studioState.studioPetSettings = saved;
      syncUpdaterSettingsUi(saved);
      showToast(
        saved.autoCheckUpdates
          ? "Automatic update checks enabled."
          : "Automatic update checks disabled."
      );
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("updater-close-btn")?.addEventListener("click", () => {
    closeUpdaterModal();
  });

  document.getElementById("updater-releases-link")?.addEventListener("click", async (event) => {
    event.preventDefault();
    try {
      await invoke("updater_open_releases");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("updater-check-btn")?.addEventListener("click", () => {
    void runManualCheck();
  });

  document.getElementById("updater-install-btn")?.addEventListener("click", () => {
    void runInstall(false);
  });

  document.getElementById("updater-restart-btn")?.addEventListener("click", () => {
    void runRestart(false);
  });

  document.getElementById("updater-skip-btn")?.addEventListener("click", async () => {
    const ver = currentSnapshot?.latestVersion;
    if (!ver) return;
    try {
      await invoke("updater_skip_version", { version: ver });
      showToast(`Skipped version v${ver}.`);
      closeUpdaterModal();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("updater-guard-save-btn")?.addEventListener("click", async () => {
    const action = pendingGuardAction;
    try {
      await saveAllDirtyTabs();
      showToast("All editor tabs saved.");
      if (action === "install") {
        await runInstall(true);
      } else if (action === "restart") {
        await runRestart(false);
      }
    } catch (err) {
      showToast(`Failed to save tabs: ${err}`, true);
    }
  });

  document.getElementById("updater-guard-force-btn")?.addEventListener("click", async () => {
    const action = pendingGuardAction;
    if (action === "install") {
      await runInstall(true);
    } else if (action === "restart") {
      await runRestart(true);
    }
  });

  await Promise.all([
    listen<UpdaterStatusSnapshot>(EVENT_UPDATER_STATUS, (event) => {
      renderUpdaterUi(event.payload);
    }),
    listen<UpdaterProgressPayload>(EVENT_UPDATER_PROGRESS, (event) => {
      renderProgress(event.payload);
    }),
    listen(EVENT_OPEN_UPDATER, () => {
      openUpdaterModal();
    }),
  ]);
}

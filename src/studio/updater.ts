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
    const ver = currentSnapshot?.currentVersion ?? "0.1.1";
    const lastCheck = settings.lastUpdateCheckAt
      ? ` · Cek terakhir: ${new Date(settings.lastUpdateCheckAt).toLocaleString("id-ID")}`
      : "";
    meta.textContent = `Versi terpasang: v${ver}${lastCheck}`;
  }
}

function renderProgress(payload: UpdaterProgressPayload): void {
  const wrap = document.getElementById("updater-progress-wrap");
  const bar = document.getElementById("updater-progress-bar");
  const label = document.getElementById("updater-progress-label");
  if (!wrap || !bar || !label) return;

  wrap.classList.remove("hidden");
  const pct = payload.percent ?? 0;
  bar.style.width = `${pct}%`;
  const totalPart = payload.totalBytes ? ` / ${formatBytes(payload.totalBytes)}` : "";
  label.textContent = `${pct}% (${formatBytes(payload.downloadedBytes)}${totalPart})`;
}

function renderUpdaterUi(snap: UpdaterStatusSnapshot): void {
  currentSnapshot = snap;
  syncUpdaterSettingsUi(studioState.studioPetSettings);

  // Header icon button: compact status dot + tooltip so Top Bar stays clean at 780px
  const badge = document.getElementById("updater-header-badge");
  const dot = document.getElementById("updater-header-dot");
  if (badge) {
    const highlight = snap.state === "available" || snap.state === "ready_to_restart";
    badge.classList.toggle("text-emerald-300", highlight);
    if (dot) {
      dot.classList.toggle("hidden", !highlight && snap.state !== "downloading");
    }
    let label = `Cek pembaruan Darkdev Assistant (v${snap.currentVersion})`;
    if (snap.state === "ready_to_restart") {
      label = "Restart untuk menerapkan pembaruan";
    } else if (snap.state === "available" && snap.latestVersion) {
      label = `Pembaruan tersedia: v${snap.latestVersion}`;
    } else if (snap.state === "checking") {
      label = "Mengecek pembaruan...";
    } else if (snap.state === "downloading") {
      label = `Mengunduh pembaruan (${snap.percent ?? 0}%)`;
    }
    badge.title = label;
    badge.setAttribute("aria-label", label);
  }

  const versionLine = document.getElementById("updater-version-line");
  const statusText = document.getElementById("updater-status-text");
  const progressWrap = document.getElementById("updater-progress-wrap");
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
    checkBtn.textContent = snap.state === "error" ? "Coba Lagi" : "Cek Sekarang";
    checkBtn.classList.toggle("hidden", snap.state === "downloading" || snap.state === "ready_to_restart");
  }
  if (skipBtn) {
    skipBtn.classList.toggle("hidden", snap.state !== "available" || !snap.latestVersion);
  }
  if (installBtn) {
    installBtn.classList.toggle("hidden", snap.state !== "available");
    installBtn.disabled = isBusy;
    installBtn.textContent =
      snap.canAutoInstall === false ? "Unduh dari GitHub Releases ↗" : "Unduh & Pasang";
  }
  if (restartBtn) {
    restartBtn.classList.toggle("hidden", snap.state !== "ready_to_restart");
  }

  if (snap.state === "downloading") {
    renderProgress({
      downloadedBytes: snap.downloadedBytes,
      totalBytes: snap.totalBytes,
      percent: snap.percent,
    });
  } else if (progressWrap) {
    progressWrap.classList.add("hidden");
  }

  if (!statusText) return;
  switch (snap.state) {
    case "idle":
      statusText.textContent = "Klik 'Cek Sekarang' untuk memeriksa pembaruan terbaru dari GitHub Releases.";
      break;
    case "checking":
      statusText.textContent = "Memeriksa pembaruan terbaru...";
      break;
    case "up_to_date":
      statusText.textContent = `Darkdev Assistant sudah versi terbaru (v${snap.currentVersion}).`;
      break;
    case "available":
      statusText.textContent =
        snap.canAutoInstall === false && snap.platformHint
          ? `Pembaruan v${snap.latestVersion ?? ""} tersedia. ${snap.platformHint}`
          : `Pembaruan v${snap.latestVersion ?? ""} tersedia dan siap diunduh.`;
      break;
    case "downloading":
      statusText.textContent = "Mengunduh & memverifikasi tanda tangan Ed25519...";
      break;
    case "ready_to_restart":
      statusText.textContent = "Pembaruan terverifikasi & siap diterapkan. Restart Darkdev Assistant sekarang.";
      break;
    case "error":
      statusText.textContent = snap.error || "Gagal memeriksa atau memasang pembaruan.";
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
        `Ada ${dirty.length} tab editor belum disimpan (${dirty.map((t) => t.path).join(", ")}). Pada Windows, instalasi akan menutup aplikasi otomatis.`,
        true
      );
      return;
    }
  }
  try {
    await invoke("updater_download_and_install", { force: bypassDirtyGuard });
  } catch (err) {
    const msg = String(err);
    if (isWindowsClient() && msg.includes("AI Agent masih aktif")) {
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
        `Ada ${dirty.length} file belum disimpan di Darkdev Studio (${dirty.map((t) => t.path).join(", ")}). Simpan terlebih dahulu sebelum restart.`,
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
          ? "Auto-check pembaruan diaktifkan."
          : "Auto-check pembaruan dimatikan."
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
      showToast(`Versi v${ver} dilewati.`);
      closeUpdaterModal();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("updater-guard-save-btn")?.addEventListener("click", async () => {
    const action = pendingGuardAction;
    try {
      await saveAllDirtyTabs();
      showToast("Semua tab editor disimpan.");
      if (action === "install") {
        await runInstall(true);
      } else if (action === "restart") {
        await runRestart(false);
      }
    } catch (err) {
      showToast(`Gagal menyimpan tab: ${err}`, true);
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

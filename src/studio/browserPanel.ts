import { invoke } from "@tauri-apps/api/core";
import { showToast, triggerChatPromptImmediately } from "./state";

interface BrowserProbeResult {
  url: string;
  reachable: boolean;
  status: number | null;
  frameable: boolean;
  reason: string | null;
}

const historyStack: string[] = [];
let historyIndex = -1;
let lastUrl = "";
let loadSeq = 0;

function normalizeBrowserUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  if (/^(localhost|127\.0\.0\.1|0\.0\.0\.0)(:\d+)?(\/|$)/i.test(trimmed)) {
    return `http://${trimmed}`;
  }
  return `https://${trimmed}`;
}

function isLoopbackUrl(url: string): boolean {
  try {
    const host = new URL(url).hostname.replace(/^\[|\]$/g, "");
    return host === "localhost" || host === "127.0.0.1" || host === "0.0.0.0" || host === "::1";
  } catch {
    return false;
  }
}

function currentUrl(): string {
  const input = document.getElementById("browser-url-input") as HTMLInputElement | null;
  return normalizeBrowserUrl(input?.value || lastUrl || historyStack[historyIndex] || "");
}

function updateNavButtons(): void {
  const backBtn = document.getElementById("browser-back-btn") as HTMLButtonElement | null;
  const fwdBtn = document.getElementById("browser-forward-btn") as HTMLButtonElement | null;
  if (backBtn) backBtn.disabled = historyIndex <= 0;
  if (fwdBtn) fwdBtn.disabled = historyIndex < 0 || historyIndex >= historyStack.length - 1;
}

function setBrowserView(state: "empty" | "blocked" | "frame"): void {
  const frame = document.getElementById("inapp-browser-frame") as HTMLIFrameElement | null;
  const empty = document.getElementById("inapp-browser-empty");
  const blocked = document.getElementById("inapp-browser-blocked");
  if (!frame || !empty || !blocked) return;

  empty.classList.toggle("hidden", state !== "empty");
  empty.classList.toggle("flex", state === "empty");

  blocked.classList.toggle("hidden", state !== "blocked");
  blocked.classList.toggle("flex", state === "blocked");

  frame.classList.toggle("hidden", state !== "frame");
}

function showBlocked(title: string, reason: string): void {
  const frame = document.getElementById("inapp-browser-frame") as HTMLIFrameElement | null;
  const titleEl = document.getElementById("inapp-browser-blocked-title");
  const reasonEl = document.getElementById("inapp-browser-blocked-reason");
  if (frame) frame.src = "about:blank";
  if (titleEl) titleEl.textContent = title;
  if (reasonEl) reasonEl.textContent = reason;
  setBrowserView("blocked");
}

function showFrame(url: string): void {
  const frame = document.getElementById("inapp-browser-frame") as HTMLIFrameElement | null;
  if (!frame) return;
  frame.src = url;
  setBrowserView("frame");
}

async function loadUrlInFrame(url: string, pushHistory = true): Promise<void> {
  const clean = normalizeBrowserUrl(url);
  if (!clean) return;

  const seq = ++loadSeq;
  if (pushHistory) {
    historyStack.splice(historyIndex + 1);
    historyStack.push(clean);
    historyIndex = historyStack.length - 1;
  }
  const urlInput = document.getElementById("browser-url-input") as HTMLInputElement | null;
  if (urlInput) urlInput.value = clean;
  lastUrl = clean;
  updateNavButtons();

  let result: BrowserProbeResult | null = null;
  try {
    result = await invoke<BrowserProbeResult>("browser_probe_url", { url: clean });
  } catch {
    result = null;
  }
  if (seq !== loadSeq) return;

  if (!result) {
    showFrame(clean);
    return;
  }

  const target = result.url || clean;
  if (historyStack[historyIndex]) historyStack[historyIndex] = target;
  if (urlInput) urlInput.value = target;
  lastUrl = target;
  updateNavButtons();

  if (!result.reachable) {
    showBlocked(
      "Can't reach this URL",
      result.reason ||
        `${target} did not respond. Make sure the dev server is running and reachable.`
    );
    return;
  }
  if (!result.frameable) {
    if (isLoopbackUrl(target)) {
      try {
        const proxied = await invoke<string>("browser_start_proxy", { url: target });
        if (seq !== loadSeq) return;
        if (proxied) {
          showFrame(proxied);
          return;
        }
      } catch {
        // Fall through to the blocked-state message below.
      }
    }
    const detail = result.reason ? `Server sent ${result.reason}. ` : "";
    showBlocked(
      "This site blocks embedding",
      `${detail}Browsers cannot display this page inside an iframe. Open it in an App Window (native Darkdev browser window) or your system browser.`
    );
    return;
  }
  showFrame(target);
}

async function openExternal(url: string): Promise<void> {
  const clean = normalizeBrowserUrl(url);
  if (!clean) {
    showToast("Enter a URL first.", true);
    return;
  }
  try {
    await invoke("terminal_open_url", { url: clean });
  } catch (err) {
    showToast(String(err), true);
  }
}

async function openAppWindow(url: string): Promise<void> {
  const clean = normalizeBrowserUrl(url);
  if (!clean) {
    showToast("Enter a URL first.", true);
    return;
  }
  try {
    await invoke("browser_open_window", { url: clean });
  } catch (err) {
    showToast(String(err), true);
  }
}

export function setupBrowserPanelEvents(): void {
  document.getElementById("browser-url-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    const input = document.getElementById("browser-url-input") as HTMLInputElement | null;
    if (input?.value) void loadUrlInFrame(input.value, true);
  });

  document.getElementById("browser-back-btn")?.addEventListener("click", () => {
    if (historyIndex > 0) {
      historyIndex -= 1;
      const url = historyStack[historyIndex];
      if (url) void loadUrlInFrame(url, false);
    }
  });

  document.getElementById("browser-forward-btn")?.addEventListener("click", () => {
    if (historyIndex >= 0 && historyIndex < historyStack.length - 1) {
      historyIndex += 1;
      const url = historyStack[historyIndex];
      if (url) void loadUrlInFrame(url, false);
    }
  });

  document.getElementById("browser-reload-btn")?.addEventListener("click", () => {
    const current = historyStack[historyIndex];
    if (current) void loadUrlInFrame(current, false);
  });

  document.getElementById("browser-open-window-btn")?.addEventListener("click", () => {
    void openAppWindow(currentUrl());
  });

  document.getElementById("browser-open-external-btn")?.addEventListener("click", () => {
    void openExternal(currentUrl());
  });

  document.getElementById("inapp-browser-blocked-window-btn")?.addEventListener("click", () => {
    void openAppWindow(lastUrl || currentUrl());
  });

  document.getElementById("inapp-browser-blocked-external-btn")?.addEventListener("click", () => {
    void openExternal(lastUrl || currentUrl());
  });

  document.getElementById("inapp-browser-blocked-retry-btn")?.addEventListener("click", () => {
    if (lastUrl) void loadUrlInFrame(lastUrl, false);
  });

  document.getElementById("browser-ask-ai-btn")?.addEventListener("click", () => {
    const url = currentUrl();
    triggerChatPromptImmediately(
      url
        ? `I'm previewing ${url} in the In-app Browser. Help me inspect or debug this page / endpoint against the current workspace.`
        : "Help me inspect and test my local web app running in this workspace."
    );
  });

  document.querySelectorAll<HTMLButtonElement>(".browser-preset-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const url = btn.dataset.url;
      if (url) void loadUrlInFrame(url, true);
    });
  });

  setBrowserView("empty");
  updateNavButtons();
}

import { invoke } from "@tauri-apps/api/core";
import { showToast, triggerChatPromptImmediately } from "./state";

const historyStack: string[] = [];
let historyIndex = -1;

function normalizeBrowserUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  if (/^(localhost|127\.0\.0\.1|0\.0\.0\.0)(:\d+)?(\/|$)/i.test(trimmed)) {
    return `http://${trimmed}`;
  }
  return `https://${trimmed}`;
}

function updateNavButtons(): void {
  const backBtn = document.getElementById("browser-back-btn") as HTMLButtonElement | null;
  const fwdBtn = document.getElementById("browser-forward-btn") as HTMLButtonElement | null;
  if (backBtn) backBtn.disabled = historyIndex <= 0;
  if (fwdBtn) fwdBtn.disabled = historyIndex < 0 || historyIndex >= historyStack.length - 1;
}

function loadUrlInFrame(url: string, pushHistory = true): void {
  const frame = document.getElementById("inapp-browser-frame") as HTMLIFrameElement | null;
  const empty = document.getElementById("inapp-browser-empty");
  const urlInput = document.getElementById("browser-url-input") as HTMLInputElement | null;
  if (!frame || !empty) return;

  const clean = normalizeBrowserUrl(url);
  if (!clean) return;

  if (pushHistory) {
    historyStack.splice(historyIndex + 1);
    historyStack.push(clean);
    historyIndex = historyStack.length - 1;
  }

  if (urlInput) urlInput.value = clean;
  frame.src = clean;
  frame.classList.remove("hidden");
  empty.classList.add("hidden");
  updateNavButtons();
}

export function setupBrowserPanelEvents(): void {
  document.getElementById("browser-url-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    const input = document.getElementById("browser-url-input") as HTMLInputElement | null;
    if (input?.value) loadUrlInFrame(input.value, true);
  });

  document.getElementById("browser-back-btn")?.addEventListener("click", () => {
    if (historyIndex > 0) {
      historyIndex -= 1;
      loadUrlInFrame(historyStack[historyIndex]!, false);
    }
  });

  document.getElementById("browser-forward-btn")?.addEventListener("click", () => {
    if (historyIndex >= 0 && historyIndex < historyStack.length - 1) {
      historyIndex += 1;
      loadUrlInFrame(historyStack[historyIndex]!, false);
    }
  });

  document.getElementById("browser-reload-btn")?.addEventListener("click", () => {
    const current = historyStack[historyIndex];
    if (current) loadUrlInFrame(current, false);
  });

  document.getElementById("browser-open-external-btn")?.addEventListener("click", async () => {
    const input = document.getElementById("browser-url-input") as HTMLInputElement | null;
    const url = normalizeBrowserUrl(input?.value || historyStack[historyIndex] || "");
    if (!url) {
      showToast("Enter a URL first.", true);
      return;
    }
    try {
      await invoke("terminal_open_url", { url });
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("browser-ask-ai-btn")?.addEventListener("click", () => {
    const input = document.getElementById("browser-url-input") as HTMLInputElement | null;
    const url = normalizeBrowserUrl(input?.value || historyStack[historyIndex] || "");
    triggerChatPromptImmediately(
      url
        ? `I'm previewing ${url} in the In-app Browser. Help me inspect or debug this page / endpoint against the current workspace.`
        : "Help me inspect and test my local web app running in this workspace."
    );
  });

  document.querySelectorAll<HTMLButtonElement>(".browser-preset-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const url = btn.dataset.url;
      if (url) loadUrlInFrame(url, true);
    });
  });

  updateNavButtons();
}

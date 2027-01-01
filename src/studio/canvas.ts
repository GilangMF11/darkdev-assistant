import { invoke } from "@tauri-apps/api/core";
import { openFileInEditor } from "./editor";
import { analyzeAntiSlop, prepareSandboxedCanvasHtml } from "./squadCanvasHelpers";
import { escapeHtml, showToast, studioState, switchTab } from "./state";

let canvasFiles: string[] = [];
let selectedCanvasPath = "";
let canvasViewport: "desktop" | "tablet" | "mobile" = "desktop";

function isPreviewableDesignPath(path: string): boolean {
  const lower = path.toLowerCase();
  return lower.endsWith(".html") || lower.endsWith(".htm") || lower.endsWith(".svg");
}

function applyCanvasViewport(): void {
  const frame = document.getElementById("standalone-canvas-frame") as HTMLIFrameElement | null;
  if (!frame) return;
  if (canvasViewport === "mobile") {
    frame.style.width = "390px";
  } else if (canvasViewport === "tablet") {
    frame.style.width = "768px";
  } else {
    frame.style.width = "100%";
  }

  document.querySelectorAll<HTMLButtonElement>(".standalone-vp-btn").forEach((btn) => {
    const active = btn.dataset.viewport === canvasViewport;
    btn.classList.toggle("bg-[#232325]", active);
    btn.classList.toggle("text-[#ededed]", active);
    btn.classList.toggle("text-[#85858b]", !active);
  });
}

async function renderSelectedCanvasFile(): Promise<void> {
  const frame = document.getElementById("standalone-canvas-frame") as HTMLIFrameElement | null;
  const empty = document.getElementById("standalone-canvas-empty");
  const slopBadge = document.getElementById("standalone-canvas-slop");
  const openBtn = document.getElementById("standalone-canvas-open-btn") as HTMLButtonElement | null;
  if (!frame || !empty) return;

  if (!selectedCanvasPath) {
    frame.classList.add("hidden");
    empty.classList.remove("hidden");
    if (slopBadge) slopBadge.classList.add("hidden");
    if (openBtn) openBtn.disabled = true;
    return;
  }

  if (openBtn) openBtn.disabled = false;
  try {
    const raw = await invoke<string>("workspace_read_file", { relPath: selectedCanvasPath });
    const isSvg = selectedCanvasPath.toLowerCase().endsWith(".svg");
    const html = isSvg
      ? `<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;width:100%;height:100%;display:flex;align-items:center;justify-content:center;background:#0f0f10}svg{max-width:100%;max-height:100%}</style></head><body>${raw}</body></html>`
      : raw;

    frame.srcdoc = prepareSandboxedCanvasHtml(html);
    frame.classList.remove("hidden");
    empty.classList.add("hidden");
    applyCanvasViewport();

    if (slopBadge && !isSvg) {
      const warnings = analyzeAntiSlop(raw, studioState.studioPetSettings.studioTheme || "cyber-cyan");
      slopBadge.classList.remove("hidden");
      if (warnings.length === 0) {
        slopBadge.textContent = "Anti-Slop: Clean";
        slopBadge.title = "No AI-slop visual indicators detected";
        slopBadge.className =
          "rounded-md border border-[#4cc38a]/35 bg-[#4cc38a]/15 px-1.5 py-0.5 font-mono text-[10px] text-[#7ad9ab]";
      } else {
        slopBadge.textContent = `Anti-Slop: ${warnings.length} ${warnings.length === 1 ? "warning" : "warnings"}`;
        slopBadge.title = warnings.map((w) => `${w.label}: ${w.snippet}`).join("\n");
        slopBadge.className =
          "rounded-md border border-[#e5a93c]/35 bg-[#e5a93c]/15 px-1.5 py-0.5 font-mono text-[10px] text-[#e5a93c]";
      }
    } else if (slopBadge) {
      slopBadge.classList.add("hidden");
    }
  } catch (err) {
    showToast(String(err), true);
  }
}

export async function loadStandaloneCanvasFiles(): Promise<void> {
  const select = document.getElementById("standalone-canvas-select") as HTMLSelectElement | null;
  try {
    const allPaths = await invoke<string[]>("workspace_list_all_paths");
    canvasFiles = allPaths.filter(isPreviewableDesignPath);
    if (!selectedCanvasPath || !canvasFiles.includes(selectedCanvasPath)) {
      selectedCanvasPath =
        canvasFiles.find((p) => p.endsWith("02_design_preview.html")) ??
        canvasFiles.find((p) => p.endsWith("index.html")) ??
        canvasFiles[0] ??
        "";
    }
    if (select) {
      if (canvasFiles.length === 0) {
        select.innerHTML = `<option value="">No HTML or SVG files in workspace</option>`;
      } else {
        select.innerHTML = canvasFiles
          .map(
            (p) =>
              `<option value="${escapeHtml(p)}"${p === selectedCanvasPath ? " selected" : ""}>${escapeHtml(p)}</option>`
          )
          .join("");
      }
    }
    await renderSelectedCanvasFile();
  } catch {
    canvasFiles = [];
    selectedCanvasPath = "";
    await renderSelectedCanvasFile();
  }
}

export function setupStandaloneCanvasEvents(): void {
  document.getElementById("standalone-canvas-select")?.addEventListener("change", (event) => {
    selectedCanvasPath = (event.target as HTMLSelectElement).value || "";
    void renderSelectedCanvasFile();
  });

  document.getElementById("standalone-canvas-reload-btn")?.addEventListener("click", () => {
    void loadStandaloneCanvasFiles();
  });

  document.getElementById("standalone-canvas-open-btn")?.addEventListener("click", () => {
    if (!selectedCanvasPath) return;
    switchTab("editor");
    void openFileInEditor(selectedCanvasPath);
  });

  document.querySelectorAll<HTMLButtonElement>(".standalone-vp-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const vp = btn.dataset.viewport as "desktop" | "tablet" | "mobile" | undefined;
      if (!vp) return;
      canvasViewport = vp;
      applyCanvasViewport();
    });
  });
}

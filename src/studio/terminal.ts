import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  EVENT_TERMINAL_EXIT,
  EVENT_TERMINAL_OUTPUT,
  TerminalOutputPayload,
  TerminalStatus,
} from "../types";
import { showToast, stripAnsi, studioState } from "./state";

export function appendTerminalLine(data: string, stream: TerminalOutputPayload["stream"]): void {
  const outEl = document.getElementById("terminal-output");
  if (!outEl) return;
  const span = document.createElement("span");
  if (stream === "stderr") {
    span.className = "text-rose-300";
  } else if (stream === "input") {
    span.className = "font-semibold text-cyan-300";
  } else if (stream === "system") {
    span.className = "text-emerald-300";
  } else {
    span.className = "text-slate-200";
  }
  span.textContent = stripAnsi(data);
  outEl.appendChild(span);
  outEl.scrollTop = outEl.scrollHeight;
}

export function updateTerminalBadge(status: TerminalStatus): void {
  const badge = document.getElementById("terminal-status-badge");
  const cwdEl = document.getElementById("terminal-cwd-label");
  if (cwdEl && status.cwd) {
    const clean = status.cwd.replace(/[\\/]+$/, "");
    const parts = clean.split(/[\\/]/).filter(Boolean);
    cwdEl.textContent = parts.slice(-2).join("/") || clean;
    cwdEl.title = status.cwd;
  }
  if (!badge) return;
  if (status.running) {
    badge.textContent = `Running (${status.shell.split(/[\\/]/).pop() ?? "shell"})`;
    badge.className =
      "rounded bg-emerald-500/20 px-1.5 py-0.5 font-mono text-[10px] text-emerald-300";
  } else {
    badge.textContent = "Stopped";
    badge.className =
      "rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[10px] text-slate-400";
  }
}

export function toggleTerminalDrawer(): void {
  const drawer = document.getElementById("terminal-drawer");
  const resizer = document.getElementById("terminal-resizer");
  const btn = document.getElementById("toggle-terminal-btn");
  const dot = document.getElementById("toggle-terminal-dot");
  if (!drawer) return;
  const isNowHidden = drawer.classList.toggle("hidden");
  resizer?.classList.toggle("hidden", isNowHidden);
  if (btn) {
    btn.setAttribute("aria-pressed", isNowHidden ? "false" : "true");
    btn.classList.toggle("text-white", !isNowHidden);
    btn.classList.toggle("text-slate-400", isNowHidden);
  }
  if (dot) {
    dot.classList.toggle("bg-emerald-400", !isNowHidden);
    dot.classList.toggle("bg-slate-600", isNowHidden);
  }
}

export async function initTerminal(): Promise<void> {
  await listen<TerminalOutputPayload>(EVENT_TERMINAL_OUTPUT, (event) => {
    appendTerminalLine(event.payload.data, event.payload.stream);
  });

  await listen(EVENT_TERMINAL_EXIT, () => {
    appendTerminalLine("\n[Sesi terminal berakhir]\n", "system");
    void invoke<TerminalStatus>("terminal_status").then(updateTerminalBadge);
  });

  try {
    const status = await invoke<TerminalStatus>("terminal_start", { cwd: null });
    updateTerminalBadge(status);
  } catch (err) {
    appendTerminalLine(`Gagal memulai terminal: ${String(err)}\n`, "stderr");
  }
}

export function setupTerminalEvents(): void {
  document.getElementById("toggle-terminal-btn")?.addEventListener("click", () => {
    toggleTerminalDrawer();
  });

  // Draggable up/down resizer between Editor and Terminal drawer
  const resizerEl = document.getElementById("terminal-resizer");
  const drawerEl = document.getElementById("terminal-drawer");
  if (resizerEl && drawerEl) {
    resizerEl.addEventListener("pointerdown", (startEvent) => {
      startEvent.preventDefault();
      resizerEl.classList.add("dragging");
      const startY = startEvent.clientY;
      const startHeight = drawerEl.getBoundingClientRect().height;
      const maxHeight = Math.max(220, window.innerHeight * 0.72);

      const onMove = (moveEvent: PointerEvent) => {
        const delta = startY - moveEvent.clientY;
        const nextHeight = Math.max(110, Math.min(maxHeight, startHeight + delta));
        drawerEl.style.height = `${Math.round(nextHeight)}px`;
      };

      const onUp = () => {
        resizerEl.classList.remove("dragging");
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    });
  }

  document.getElementById("term-start-btn")?.addEventListener("click", async () => {
    try {
      const st = await invoke<TerminalStatus>("terminal_start", { cwd: null });
      updateTerminalBadge(st);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("term-stop-btn")?.addEventListener("click", async () => {
    await invoke("terminal_kill");
    const st = await invoke<TerminalStatus>("terminal_status");
    updateTerminalBadge(st);
    appendTerminalLine("\n[Terminal dihentikan]\n", "system");
  });

  document.getElementById("term-clear-btn")?.addEventListener("click", () => {
    const outEl = document.getElementById("terminal-output");
    if (outEl) outEl.innerHTML = "";
  });

  const termForm = document.getElementById("terminal-form");
  const termInput = document.getElementById("terminal-input");
  termForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!(termInput instanceof HTMLInputElement)) return;
    const cmd = termInput.value.trim();
    if (!cmd) return;
    studioState.termHistory.push(cmd);
    studioState.termHistoryIdx = studioState.termHistory.length;
    termInput.value = "";
    try {
      const st = await invoke<TerminalStatus>("terminal_run_command", { command: cmd });
      updateTerminalBadge(st);
    } catch (err) {
      appendTerminalLine(`Error: ${String(err)}\n`, "stderr");
    }
  });

  if (termInput instanceof HTMLInputElement) {
    termInput.addEventListener("keydown", (event) => {
      if (event.key === "ArrowUp" && studioState.termHistory.length > 0) {
        event.preventDefault();
        studioState.termHistoryIdx = Math.max(0, studioState.termHistoryIdx - 1);
        termInput.value = studioState.termHistory[studioState.termHistoryIdx] ?? "";
      } else if (event.key === "ArrowDown" && studioState.termHistory.length > 0) {
        event.preventDefault();
        studioState.termHistoryIdx = Math.min(
          studioState.termHistory.length,
          studioState.termHistoryIdx + 1
        );
        termInput.value = studioState.termHistory[studioState.termHistoryIdx] ?? "";
      }
    });
  }
}

import { invoke } from "@tauri-apps/api/core";
import { CustomMacro, MacroRunResult } from "../types";
import { escapeHtml, showToast, studioState } from "./state";
import { appendTerminalLine, ensureActiveTerminalTab } from "./terminal";

export async function loadMacros(): Promise<void> {
  try {
    studioState.macrosList = await invoke<CustomMacro[]>("macros_list");
    renderMacros();
  } catch (err) {
    showToast(`Gagal memuat macros: ${String(err)}`, true);
  }
}

export function renderMacros(): void {
  const listEl = document.getElementById("macros-list");
  const quickBar = document.getElementById("quick-macros-bar");

  if (quickBar) {
    quickBar.innerHTML = "";
    studioState.macrosList.slice(0, 4).forEach((m) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.title = `${m.command}${m.shortcut ? ` (${m.shortcut})` : ""}`;
      btn.className = "btn-neutral rounded px-2 py-0.5 text-[10px]";
      btn.textContent = m.name;
      btn.addEventListener("click", () => void runMacroById(m.id));
      quickBar.appendChild(btn);
    });
  }

  if (!listEl) return;
  listEl.innerHTML = "";
  for (const m of studioState.macrosList) {
    const card = document.createElement("div");
    card.className =
      "rounded-lg border border-slate-800 bg-slate-900/70 p-2.5 transition hover:border-cyan-500/40";
    card.innerHTML = `
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="font-semibold text-cyan-200">${escapeHtml(m.name)}</span>
          ${m.shortcut ? `<span class="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[10px] text-amber-300">${escapeHtml(m.shortcut)}</span>` : ""}
        </div>
        <div class="flex items-center gap-1">
          <button type="button" data-run class="btn-success rounded px-2 py-0.5 text-[10px]">Run</button>
          <button type="button" data-edit class="btn-neutral rounded px-2 py-0.5 text-[10px]">Edit</button>
          <button type="button" data-del class="btn-danger rounded px-2 py-0.5 text-[10px]">Hapus</button>
        </div>
      </div>
      <div class="mt-1 font-mono text-[11px] text-slate-300">${escapeHtml(m.command)}</div>
      ${m.description ? `<div class="mt-0.5 text-[10px] text-slate-400">${escapeHtml(m.description)}</div>` : ""}
    `;

    card.querySelector("[data-run]")?.addEventListener("click", () => {
      void runMacroById(m.id);
    });
    card.querySelector("[data-edit]")?.addEventListener("click", () => {
      fillMacroForm(m);
    });
    card.querySelector("[data-del]")?.addEventListener("click", async () => {
      studioState.macrosList = await invoke<CustomMacro[]>("macros_delete", { id: m.id });
      renderMacros();
      showToast(`Macro '${m.name}' dihapus.`);
    });

    listEl.appendChild(card);
  }
}

function fillMacroForm(m: CustomMacro): void {
  (document.getElementById("macro-id") as HTMLInputElement).value = m.id;
  (document.getElementById("macro-name") as HTMLInputElement).value = m.name;
  (document.getElementById("macro-command") as HTMLInputElement).value = m.command;
  (document.getElementById("macro-shortcut") as HTMLInputElement).value = m.shortcut;
  (document.getElementById("macro-description") as HTMLInputElement).value = m.description;
  (document.getElementById("macro-in-terminal") as HTMLInputElement).checked = m.runInTerminal;
}

export function resetMacroForm(): void {
  (document.getElementById("macro-id") as HTMLInputElement).value = "";
  (document.getElementById("macro-name") as HTMLInputElement).value = "";
  (document.getElementById("macro-command") as HTMLInputElement).value = "";
  (document.getElementById("macro-shortcut") as HTMLInputElement).value = "";
  (document.getElementById("macro-description") as HTMLInputElement).value = "";
  (document.getElementById("macro-in-terminal") as HTMLInputElement).checked = true;
}

export async function runMacroById(id: string): Promise<void> {
  const drawer = document.getElementById("terminal-drawer");
  try {
    const macro = studioState.macrosList.find((m) => m.id === id);
    if (macro?.runInTerminal) {
      await ensureActiveTerminalTab();
    }
    const res = await invoke<MacroRunResult>("macros_run", { id });
    if (res.sentToTerminal) {
      drawer?.classList.remove("hidden");
      showToast(`Macro '${res.name}' dijalankan di Terminal`);
    } else {
      appendTerminalLine(
        `\n[Macro: ${res.name} | exit ${res.exitCode}]\n${res.output}\n`,
        "system"
      );
      drawer?.classList.remove("hidden");
      showToast(`Macro '${res.name}' selesai (exit ${res.exitCode})`);
    }
  } catch (err) {
    showToast(String(err), true);
  }
}

export function matchesShortcut(event: KeyboardEvent, shortcut: string): boolean {
  const parts = shortcut
    .toLowerCase()
    .split("+")
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return false;
  const keyPart = parts[parts.length - 1];
  const needsMeta = parts.includes("cmd") || parts.includes("meta") || parts.includes("ctrl");
  const needsShift = parts.includes("shift");
  const needsAlt = parts.includes("alt") || parts.includes("opt");

  const hasMeta = event.metaKey || event.ctrlKey;
  return (
    hasMeta === needsMeta &&
    event.shiftKey === needsShift &&
    event.altKey === needsAlt &&
    event.key.toLowerCase() === keyPart
  );
}

export function setupMacroEvents(): void {
  document.getElementById("macro-reset-btn")?.addEventListener("click", resetMacroForm);
  document.getElementById("macro-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const item: CustomMacro = {
      id: (document.getElementById("macro-id") as HTMLInputElement).value.trim(),
      name: (document.getElementById("macro-name") as HTMLInputElement).value.trim(),
      command: (document.getElementById("macro-command") as HTMLInputElement).value.trim(),
      shortcut: (document.getElementById("macro-shortcut") as HTMLInputElement).value.trim(),
      description: (document.getElementById("macro-description") as HTMLInputElement).value.trim(),
      runInTerminal: (document.getElementById("macro-in-terminal") as HTMLInputElement).checked,
    };
    try {
      studioState.macrosList = await invoke<CustomMacro[]>("macros_save", { item });
      renderMacros();
      resetMacroForm();
      showToast(`Macro '${item.name}' disimpan.`);
    } catch (err) {
      showToast(String(err), true);
    }
  });
}

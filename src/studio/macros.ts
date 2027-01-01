import { invoke } from "@tauri-apps/api/core";
import { CustomMacro, MacroRunResult } from "../types";
import { escapeHtml, showToast, studioState, switchTab } from "./state";
import { appendTerminalLine, ensureActiveTerminalTab } from "./terminal";

let quickMenuOpen = false;
let quickMenuBound = false;

function closeQuickMacrosMenu(): void {
  quickMenuOpen = false;
  const pop = document.getElementById("quick-macros-popover");
  const trigger = document.getElementById("quick-macros-menu-btn");
  pop?.classList.add("hidden");
  trigger?.setAttribute("aria-expanded", "false");
}

export async function loadMacros(): Promise<void> {
  try {
    studioState.macrosList = await invoke<CustomMacro[]>("macros_list");
    renderMacros();
  } catch (err) {
    showToast(`Failed to load commands: ${String(err)}`, true);
  }
}

function renderHeaderCommandMenu(quickBar: HTMLElement): void {
  quickBar.innerHTML = "";
  const macros = studioState.macrosList;
  const primary = macros[0] ?? null;

  // VS Code-style split run/command trigger in title bar
  const group = document.createElement("div");
  group.className =
    "inline-flex h-7 items-center rounded-lg border border-white/[0.08] bg-[#19191b]";

  const runBtn = document.createElement("button");
  runBtn.id = "quick-macros-run-first";
  runBtn.type = "button";
  runBtn.className =
    "inline-flex h-full items-center gap-1.5 rounded-l-lg px-2 text-[11px] font-medium text-[#ededed] transition-colors duration-150 hover:bg-[#232325]";
  runBtn.title = primary
    ? `Run ${primary.name}: ${primary.command}${primary.shortcut ? ` (${primary.shortcut})` : ""}`
    : "Open Custom Commands";
  runBtn.innerHTML = `
    <svg class="h-3.5 w-3.5 shrink-0 text-[#a1a1a6]" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="6 3 20 12 6 21 6 3"/></svg>
    <span class="max-w-[112px] truncate">${escapeHtml(primary ? primary.name : "Commands")}</span>
  `;
  runBtn.addEventListener("click", () => {
    closeQuickMacrosMenu();
    if (primary) {
      void runMacroById(primary.id);
    } else {
      switchTab("macros");
    }
  });

  const menuBtn = document.createElement("button");
  menuBtn.id = "quick-macros-menu-btn";
  menuBtn.type = "button";
  menuBtn.title = "More commands";
  menuBtn.setAttribute("aria-label", "Open custom commands menu");
  menuBtn.setAttribute("aria-haspopup", "menu");
  menuBtn.setAttribute("aria-expanded", String(quickMenuOpen));
  menuBtn.className =
    "inline-flex h-full w-6 items-center justify-center rounded-r-lg border-l border-white/[0.08] text-[#85858b] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
  menuBtn.innerHTML = `<svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>`;

  const popover = document.createElement("div");
  popover.id = "quick-macros-popover";
  popover.setAttribute("role", "menu");
  popover.setAttribute("aria-label", "Custom commands");
  popover.className = `${
    quickMenuOpen ? "" : "hidden "
  }absolute right-0 top-full z-50 mt-1.5 w-64 rounded-xl border border-white/10 bg-[#141415] p-1.5 shadow-[0_12px_32px_rgba(0,0,0,0.55)]`;

  if (macros.length === 0) {
    const empty = document.createElement("div");
    empty.className = "px-2 py-2 text-[11px] text-[#85858b]";
    empty.textContent = "No custom commands yet";
    popover.appendChild(empty);
  } else {
    for (const m of macros) {
      const item = document.createElement("button");
      item.type = "button";
      item.setAttribute("role", "menuitem");
      item.className =
        "flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left transition-colors duration-150 hover:bg-[#232325]";
      item.innerHTML = `
        <div class="min-w-0 flex-1">
          <div class="truncate text-xs font-medium text-[#ededed]">${escapeHtml(m.name)}</div>
          <div class="truncate font-mono text-[10px] text-[#85858b]">${escapeHtml(m.command)}</div>
        </div>
        ${
          m.shortcut
            ? `<kbd class="shrink-0 rounded border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1a6]">${escapeHtml(m.shortcut)}</kbd>`
            : ""
        }
      `;
      item.addEventListener("click", () => {
        closeQuickMacrosMenu();
        void runMacroById(m.id);
      });
      popover.appendChild(item);
    }
  }

  const sep = document.createElement("div");
  sep.className = "my-1 border-t border-white/[0.08]";
  popover.appendChild(sep);

  const manageBtn = document.createElement("button");
  manageBtn.type = "button";
  manageBtn.setAttribute("role", "menuitem");
  manageBtn.className =
    "flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-left text-[11px] font-medium text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
  manageBtn.textContent = "Manage Custom Commands";
  manageBtn.addEventListener("click", () => {
    closeQuickMacrosMenu();
    switchTab("macros");
  });
  popover.appendChild(manageBtn);

  menuBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    quickMenuOpen = !quickMenuOpen;
    popover.classList.toggle("hidden", !quickMenuOpen);
    menuBtn.setAttribute("aria-expanded", String(quickMenuOpen));
  });

  group.append(runBtn, menuBtn);
  quickBar.append(group, popover);

  if (!quickMenuBound) {
    quickMenuBound = true;
    document.addEventListener("click", (e) => {
      if (!quickMenuOpen) return;
      const bar = document.getElementById("quick-macros-bar");
      if (bar && e.target instanceof Node && !bar.contains(e.target)) {
        closeQuickMacrosMenu();
      }
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && quickMenuOpen) {
        closeQuickMacrosMenu();
      }
    });
  }
}

export function renderMacros(): void {
  const listEl = document.getElementById("macros-list");
  const quickBar = document.getElementById("quick-macros-bar");

  if (quickBar) {
    renderHeaderCommandMenu(quickBar);
  }

  if (!listEl) return;
  listEl.innerHTML = "";
  if (studioState.macrosList.length === 0) {
    listEl.innerHTML = `<div class="rounded-lg border border-white/[0.08] bg-[#19191b] p-3 text-xs text-[#85858b]">No custom commands yet. Add your first command on the right.</div>`;
    return;
  }

  for (const m of studioState.macrosList) {
    const card = document.createElement("div");
    card.className =
      "rounded-lg border border-white/[0.08] bg-[#19191b] p-3 transition-colors duration-150 hover:border-white/15";
    card.innerHTML = `
      <div class="flex items-center justify-between gap-2">
        <div class="flex min-w-0 items-center gap-2">
          <span class="truncate text-xs font-medium text-[#ededed]">${escapeHtml(m.name)}</span>
          ${
            m.shortcut
              ? `<kbd class="shrink-0 rounded border border-white/[0.08] bg-[#141415] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1a6]">${escapeHtml(m.shortcut)}</kbd>`
              : ""
          }
        </div>
        <div class="flex shrink-0 items-center gap-1.5">
          <button type="button" data-run class="btn-primary h-6 rounded-md px-2 text-[11px] font-medium">Run</button>
          <button type="button" data-edit class="btn-neutral h-6 rounded-md px-2 text-[11px] font-medium">Edit</button>
          <button type="button" data-del class="btn-danger h-6 rounded-md px-2 text-[11px] font-medium">Delete</button>
        </div>
      </div>
      <div class="mt-1.5 font-mono text-[11px] text-[#a1a1a6]">${escapeHtml(m.command)}</div>
      ${m.description ? `<div class="mt-1 text-[11px] text-[#85858b]">${escapeHtml(m.description)}</div>` : ""}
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
      showToast(`Command '${m.name}' deleted`);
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
      showToast(`Running '${res.name}' in Terminal`);
    } else {
      appendTerminalLine(
        `\n[Command: ${res.name} | exit ${res.exitCode}]\n${res.output}\n`,
        "system"
      );
      drawer?.classList.remove("hidden");
      showToast(`'${res.name}' finished (exit ${res.exitCode})`);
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
      showToast(`Command '${item.name}' saved`);
    } catch (err) {
      showToast(String(err), true);
    }
  });
}

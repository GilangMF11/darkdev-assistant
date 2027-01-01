import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { EVENT_SETTINGS_CHANGED, PetSettings } from "../types";
import { showToast, studioState, switchTab } from "./state";
import { applyTerminalTheme } from "./terminal";
import { syncUpdaterSettingsUi } from "./updater";

const LS_HIDDEN_SIDEBAR_TABS = "darkdev.studio.hiddenSidebarTabs";

const CUSTOMIZABLE_SIDEBAR_TABS: { id: string; label: string }[] = [
  { id: "search", label: "Global Search" },
  { id: "diff", label: "Git & Diff" },
  { id: "chat", label: "AI Workspace Chat" },
  { id: "squad", label: "Senior Squad" },
  { id: "orchestrator", label: "Multi Orchestrator" },
  { id: "kanban", label: "Kanban Board" },
  { id: "wiki", label: "Wiki Engine" },
  { id: "ssh", label: "Remote SSH" },
  { id: "docker", label: "Docker Engine" },
  { id: "canvas", label: "Design Canvas" },
  { id: "browser", label: "In-app Browser" },
  { id: "database", label: "Database Manager" },
  { id: "agentlog", label: "Agent Log" },
  { id: "clipboard", label: "Clipboard History" },
  { id: "postman", label: "Postman" },
  { id: "macros", label: "Custom Commands" },
];

function loadHiddenSidebarTabs(): Set<string> {
  try {
    const raw = localStorage.getItem(LS_HIDDEN_SIDEBAR_TABS);
    const parsed = raw ? JSON.parse(raw) : [];
    return new Set(
      Array.isArray(parsed) ? parsed.filter((s): s is string => typeof s === "string") : []
    );
  } catch {
    return new Set();
  }
}

function saveHiddenSidebarTabs(hidden: Set<string>): void {
  try {
    localStorage.setItem(LS_HIDDEN_SIDEBAR_TABS, JSON.stringify(Array.from(hidden)));
  } catch {
    // ignore storage quota
  }
}

export function applySidebarVisibility(): void {
  const hidden = loadHiddenSidebarTabs();
  document.querySelectorAll<HTMLButtonElement>(".studio-tab").forEach((btn) => {
    const tab = btn.dataset.tab;
    if (!tab || tab === "editor" || tab === "appearance") return;
    const isHidden = hidden.has(tab);
    btn.classList.toggle("hidden", isHidden);
    if (isHidden && btn.classList.contains("studio-tab-active")) {
      switchTab("editor");
    }
  });
}

function renderSidebarVisibilityControls(): void {
  const host = document.getElementById("sidebar-visibility-grid");
  if (!host) return;
  const hidden = loadHiddenSidebarTabs();
  host.innerHTML = "";

  for (const item of CUSTOMIZABLE_SIDEBAR_TABS) {
    const label = document.createElement("label");
    label.className =
      "flex cursor-pointer items-center justify-between gap-2 rounded-lg border border-white/[0.08] bg-[#0f0f10] px-2.5 py-1.5 text-xs text-[#ededed] transition-colors duration-150 hover:border-white/20";

    const text = document.createElement("span");
    text.className = "truncate";
    text.textContent = item.label;

    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = !hidden.has(item.id);
    input.className = "h-3.5 w-3.5 accent-[#ededed]";
    input.addEventListener("change", () => {
      const next = loadHiddenSidebarTabs();
      if (input.checked) {
        next.delete(item.id);
      } else {
        next.add(item.id);
      }
      saveHiddenSidebarTabs(next);
      applySidebarVisibility();
    });

    label.append(text, input);
    host.appendChild(label);
  }
}

export function applyAppearanceToUi(settings: PetSettings): void {
  studioState.studioPetSettings = settings;
  const theme = settings.studioTheme || "cyber-cyan";
  document.documentElement.setAttribute("data-theme", theme);
  applyTerminalTheme(theme);

  document.querySelectorAll<HTMLButtonElement>(".theme-choice-btn").forEach((btn) => {
    const active = btn.dataset.themeChoice === theme;
    btn.classList.toggle("theme-choice-active", active);
    btn.setAttribute("aria-pressed", String(active));
  });

  const skinSel = document.getElementById("pet-skin-select") as HTMLSelectElement | null;
  const accSel = document.getElementById("pet-accessory-select") as HTMLSelectElement | null;
  const proToggle = document.getElementById(
    "proactive-reactions-toggle"
  ) as HTMLInputElement | null;
  const agentToggle = document.getElementById("use-agent-mode") as HTMLInputElement | null;

  if (skinSel) skinSel.value = settings.petSkin || "classic";
  if (accSel) accSel.value = settings.petAccessory || "none";
  if (proToggle) proToggle.checked = settings.proactiveReactions !== false;
  if (agentToggle) agentToggle.checked = Boolean(settings.agentMode);
  syncUpdaterSettingsUi(settings);
}

export async function saveAppearanceSettings(patch: Partial<PetSettings>): Promise<void> {
  const next = { ...studioState.studioPetSettings, ...patch };
  try {
    const saved = await invoke<PetSettings>("set_appearance_and_proactive", {
      studioTheme: next.studioTheme,
      petSkin: next.petSkin,
      petAccessory: next.petAccessory,
      proactiveReactions: next.proactiveReactions,
    });
    applyAppearanceToUi(saved);
    const themeBtn = document.querySelector<HTMLButtonElement>(
      `.theme-choice-btn[data-theme-choice="${saved.studioTheme}"]`
    );
    const themeLabel = themeBtn?.dataset.themeLabel || saved.studioTheme;
    showToast(`Appearance updated (${themeLabel} · ${saved.petSkin})`);
  } catch (err) {
    showToast(String(err), true);
  }
}

export async function loadAppearanceSettings(): Promise<void> {
  try {
    const settings = await invoke<PetSettings>("get_settings");
    applyAppearanceToUi(settings);
  } catch {
    // ignore
  }
}

export async function setupAppearanceEvents(): Promise<void> {
  applySidebarVisibility();
  renderSidebarVisibilityControls();

  document.getElementById("sidebar-visibility-reset-btn")?.addEventListener("click", () => {
    saveHiddenSidebarTabs(new Set());
    applySidebarVisibility();
    renderSidebarVisibilityControls();
    showToast("Sidebar navigation reset to defaults.");
  });

  document.querySelectorAll<HTMLButtonElement>(".theme-choice-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const theme = btn.dataset.themeChoice;
      if (theme) void saveAppearanceSettings({ studioTheme: theme });
    });
  });

  document.getElementById("pet-skin-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    void saveAppearanceSettings({ petSkin: target.value });
  });

  document.getElementById("pet-accessory-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    void saveAppearanceSettings({ petAccessory: target.value });
  });

  document.getElementById("proactive-reactions-toggle")?.addEventListener("change", (event) => {
    const target = event.target as HTMLInputElement;
    void saveAppearanceSettings({ proactiveReactions: target.checked });
  });

  await listen<PetSettings>(EVENT_SETTINGS_CHANGED, (event) => {
    applyAppearanceToUi(event.payload);
  });
}

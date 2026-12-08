import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { EVENT_SETTINGS_CHANGED, PetSettings } from "../types";
import { showToast, studioState } from "./state";
import { applyTerminalTheme } from "./terminal";
import { syncUpdaterSettingsUi } from "./updater";

export function applyAppearanceToUi(settings: PetSettings): void {
  studioState.studioPetSettings = settings;
  const theme = settings.studioTheme || "cyber-cyan";
  document.documentElement.setAttribute("data-theme", theme);
  applyTerminalTheme(theme);

  document.querySelectorAll<HTMLButtonElement>(".theme-choice-btn").forEach((btn) => {
    const active = btn.dataset.themeChoice === theme;
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("btn-neutral", !active);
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
    showToast(`Tema & Skin diperbarui (${saved.studioTheme} · ${saved.petSkin})`);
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

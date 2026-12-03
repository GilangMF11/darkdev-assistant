import { listen } from "@tauri-apps/api/event";
import { loadAppearanceSettings, setupAppearanceEvents } from "./studio/appearance";
import {
  loadAgentLogs,
  loadAiProviderConfig,
  loadStudioChatHistory,
  renderSlashPromptBar,
  setupChatEvents,
} from "./studio/chat";
import { loadClipboardHistory, setupClipboardEvents } from "./studio/clipboard";
import {
  closeEditorTab,
  openFindBar,
  saveActiveFile,
  setupEditorEvents,
} from "./studio/editor";
import { loadGitDiff, setupGitEvents } from "./studio/git";
import {
  loadMacros,
  matchesShortcut,
  runMacroById,
  setupMacroEvents,
} from "./studio/macros";
import { studioState, switchTab } from "./studio/state";
import { initTerminal, setupTerminalEvents } from "./studio/terminal";
import { loadUpdaterStatus, setupUpdaterEvents } from "./studio/updater";
import {
  applyWorkspaceSwitch,
  refreshWorkspace,
  setupWorkspaceEvents,
} from "./studio/workspace";
import { AiConfig, EVENT_AI_CONFIG_CHANGED } from "./types";

async function bootstrap(): Promise<void> {
  // Tab switching
  document.querySelectorAll<HTMLButtonElement>(".studio-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab;
      if (tab) switchTab(tab);
      if (tab === "diff") void loadGitDiff();
      if (tab === "agentlog") void loadAgentLogs();
      if (tab === "clipboard") void loadClipboardHistory();
    });
  });

  setupWorkspaceEvents();
  setupGitEvents();
  setupEditorEvents();
  setupTerminalEvents();
  setupMacroEvents();

  await Promise.all([
    setupChatEvents(),
    setupClipboardEvents(),
    setupAppearanceEvents(),
    setupUpdaterEvents(),
  ]);

  // Live sync when Settings are saved from the main Pet Settings modal or Studio
  await listen<AiConfig>(EVENT_AI_CONFIG_CHANGED, async (event) => {
    await applyWorkspaceSwitch(event.payload);
  });

  // Global Studio keyboard shortcuts
  window.addEventListener("keydown", (event) => {
    const key = event.key.toLowerCase();
    if ((event.metaKey || event.ctrlKey) && key === "s") {
      event.preventDefault();
      void saveActiveFile();
      return;
    }
    if ((event.metaKey || event.ctrlKey) && event.shiftKey && key === "f") {
      event.preventDefault();
      switchTab("search");
      const gsInput = document.getElementById("global-search-input") as HTMLInputElement | null;
      gsInput?.focus();
      gsInput?.select();
      return;
    }
    if ((event.metaKey || event.ctrlKey) && key === "f") {
      event.preventDefault();
      openFindBar();
      return;
    }
    if ((event.metaKey || event.ctrlKey) && key === "w" && studioState.activeFilePath) {
      event.preventDefault();
      void closeEditorTab(studioState.activeFilePath);
      return;
    }
    for (const m of studioState.macrosList) {
      if (m.shortcut && matchesShortcut(event, m.shortcut)) {
        event.preventDefault();
        void runMacroById(m.id);
        return;
      }
    }
  });

  renderSlashPromptBar();

  await Promise.all([
    refreshWorkspace(),
    loadAiProviderConfig(),
    loadAppearanceSettings(),
    loadStudioChatHistory(),
    loadAgentLogs(),
    loadClipboardHistory(),
    loadMacros(),
    initTerminal(),
    loadUpdaterStatus(),
  ]);
}

void bootstrap();

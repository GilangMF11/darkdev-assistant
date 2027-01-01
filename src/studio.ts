import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { loadAppearanceSettings, setupAppearanceEvents } from "./studio/appearance";
import {
  applyAiConfigToUi,
  loadAgentLogs,
  loadAiProviderConfig,
  loadStudioChatHistory,
  renderSlashPromptBar,
  setupChatEvents,
} from "./studio/chat";
import { setupBrowserPanelEvents } from "./studio/browserPanel";
import { loadStandaloneCanvasFiles, setupStandaloneCanvasEvents } from "./studio/canvas";
import { loadClipboardHistory, setupClipboardEvents } from "./studio/clipboard";
import { loadDatabaseConnections, setupDatabaseEvents } from "./studio/database";
import { loadDockerStatus, setupDockerEvents } from "./studio/docker";
import {
  closeEditorTab,
  openFindBar,
  saveActiveFile,
  setupEditorEvents,
} from "./studio/editor";
import { loadGitDiff, setupGitEvents } from "./studio/git";
import { loadKanbanBoard, setupKanbanEvents } from "./studio/kanban";
import { loadOrchestratorData, setupOrchestratorEvents } from "./studio/orchestrator";
import { loadSshProfiles, setupSshEvents } from "./studio/ssh";
import { loadWikiPages, setupWikiEvents } from "./studio/wiki";
import {
  loadMacros,
  matchesShortcut,
  runMacroById,
  setupMacroEvents,
} from "./studio/macros";
import { showToast, studioState, switchTab } from "./studio/state";
import { loadSquadData, setupSquadEvents, stopFigcraftWatch } from "./studio/squad";
import {
  loadPostmanData,
  setupPostmanEvents,
  startPostmanWatch,
  stopPostmanWatch,
} from "./studio/postman";
import {
  initTerminal,
  isTerminalFocused,
  openTerminalFindBar,
  setupTerminalEvents,
  toggleAiAssistBar,
  toggleTerminalDrawer,
} from "./studio/terminal";
import { loadUpdaterStatus, setupUpdaterEvents } from "./studio/updater";
import { refreshWorkspace, setupWorkspaceEvents } from "./studio/workspace";
import { AiConfig, EVENT_AI_CONFIG_CHANGED, EVENT_OPEN_EDITOR, StudioWindowInfo } from "./types";

const LS_SIDEBAR_OPEN = "darkdev.studio.sidebarOpen";
const LS_SIDEBAR_WIDTH = "darkdev.studio.sidebarWidth";
const SIDEBAR_MIN_W = 180;
const SIDEBAR_MAX_W = 420;
const SIDEBAR_DEFAULT_W = 240;

function clampSidebarWidth(w: number): number {
  return Math.max(SIDEBAR_MIN_W, Math.min(SIDEBAR_MAX_W, Math.round(w)));
}

function applySidebarLayout(open: boolean, width: number): void {
  const sidebar = document.getElementById("studio-sidebar");
  const resizer = document.getElementById("sidebar-resizer");
  const toggleBtn = document.getElementById("toggle-sidebar-btn");
  const clamped = clampSidebarWidth(width);
  if (sidebar) {
    sidebar.classList.toggle("hidden", !open);
    sidebar.style.width = `${clamped}px`;
  }
  if (resizer) {
    resizer.classList.toggle("hidden", !open);
    resizer.setAttribute("aria-valuenow", String(clamped));
  }
  if (toggleBtn) {
    toggleBtn.setAttribute("aria-expanded", open ? "true" : "false");
    toggleBtn.classList.toggle("text-white", open);
    toggleBtn.classList.toggle("text-slate-400", !open);
  }
}

function setupSidebarErgonomics(): () => void {
  let isOpen = localStorage.getItem(LS_SIDEBAR_OPEN) !== "false";
  const savedW = Number(localStorage.getItem(LS_SIDEBAR_WIDTH));
  let width = Number.isFinite(savedW) && savedW >= SIDEBAR_MIN_W ? clampSidebarWidth(savedW) : SIDEBAR_DEFAULT_W;
  applySidebarLayout(isOpen, width);

  const toggleSidebar = () => {
    isOpen = !isOpen;
    localStorage.setItem(LS_SIDEBAR_OPEN, String(isOpen));
    applySidebarLayout(isOpen, width);
  };

  document.getElementById("toggle-sidebar-btn")?.addEventListener("click", toggleSidebar);

  const resizer = document.getElementById("sidebar-resizer");
  const sidebar = document.getElementById("studio-sidebar");
  if (resizer && sidebar) {
    resizer.addEventListener("pointerdown", (startEvent) => {
      startEvent.preventDefault();
      resizer.classList.add("dragging");
      const startX = startEvent.clientX;
      const startW = sidebar.getBoundingClientRect().width;

      const onMove = (moveEvent: PointerEvent) => {
        width = clampSidebarWidth(startW + (moveEvent.clientX - startX));
        applySidebarLayout(true, width);
      };
      const onUp = () => {
        resizer.classList.remove("dragging");
        localStorage.setItem(LS_SIDEBAR_WIDTH, String(width));
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    });

    resizer.addEventListener("dblclick", () => {
      width = SIDEBAR_DEFAULT_W;
      localStorage.setItem(LS_SIDEBAR_WIDTH, String(width));
      applySidebarLayout(true, width);
    });

    resizer.addEventListener("keydown", (event) => {
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        width = clampSidebarWidth(width - 16);
        localStorage.setItem(LS_SIDEBAR_WIDTH, String(width));
        applySidebarLayout(true, width);
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        width = clampSidebarWidth(width + 16);
        localStorage.setItem(LS_SIDEBAR_WIDTH, String(width));
        applySidebarLayout(true, width);
      }
    });
  }

  return toggleSidebar;
}

async function openNewStudioWindow(): Promise<void> {
  try {
    await invoke<StudioWindowInfo>("open_studio_window", {
      workspacePath: null,
      forceNew: true,
    });
  } catch (err) {
    showToast(String(err), true);
  }
}

async function bootstrap(): Promise<void> {
  try {
    studioState.currentWindowLabel = getCurrentWebviewWindow().label;
  } catch {
    studioState.currentWindowLabel = "studio";
  }

  const toggleSidebar = setupSidebarErgonomics();

  // Global OS shortcut (Cmd/Ctrl+Shift+E) opens the Editor tab in this Studio window.
  void listen(EVENT_OPEN_EDITOR, () => {
    switchTab("editor");
    const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
    if (textarea && !textarea.disabled) {
      textarea.focus({ preventScroll: true });
    }
  });

  // Global Studio keyboard shortcuts (capture phase so focused widgets/terminals can't swallow them)
  window.addEventListener(
    "keydown",
    (event) => {
      const key = event.key.toLowerCase();
      if ((event.metaKey || event.ctrlKey) && event.shiftKey && key === "n") {
        event.preventDefault();
        void openNewStudioWindow();
        return;
      }
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && key === "b") {
        event.preventDefault();
        toggleSidebar();
        return;
      }
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && key === "j") {
        event.preventDefault();
        toggleTerminalDrawer();
        return;
      }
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
      if (
        (event.metaKey || event.ctrlKey) &&
        event.shiftKey &&
        (key === "e" || event.code === "KeyE")
      ) {
        event.preventDefault();
        event.stopPropagation();
        switchTab("editor");
        return;
      }
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && key === "1") {
        event.preventDefault();
        event.stopPropagation();
        switchTab("editor");
        return;
      }
      if ((event.metaKey || event.ctrlKey) && !event.shiftKey && key === "k" && isTerminalFocused()) {
        event.preventDefault();
        toggleAiAssistBar();
        return;
      }
      if ((event.metaKey || event.ctrlKey) && key === "f") {
        event.preventDefault();
        if (isTerminalFocused()) {
          openTerminalFindBar();
        } else {
          openFindBar();
        }
        return;
      }
      if (
        (event.metaKey || event.ctrlKey) &&
        key === "w" &&
        !isTerminalFocused() &&
        studioState.activeFilePath
      ) {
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
    },
    true
  );

  // Tab switching (Activity Bar)
  document.querySelectorAll<HTMLButtonElement>(".studio-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab;
      if (tab) switchTab(tab);
      if (tab === "diff") void loadGitDiff();
      if (tab === "agentlog") void loadAgentLogs();
      if (tab === "clipboard") void loadClipboardHistory();
      if (tab === "kanban") void loadKanbanBoard();
      if (tab === "wiki") void loadWikiPages();
      if (tab === "ssh") void loadSshProfiles();
      if (tab === "docker") void loadDockerStatus();
      if (tab === "canvas") void loadStandaloneCanvasFiles();
      if (tab === "orchestrator") void loadOrchestratorData();
      if (tab === "database") void loadDatabaseConnections();
      if (tab === "squad") {
        void loadSquadData();
      } else {
        void stopFigcraftWatch();
      }
      if (tab === "postman") {
        void loadPostmanData().then(() => startPostmanWatch());
      } else {
        void stopPostmanWatch();
      }
    });
  });

  setupWorkspaceEvents();
  setupGitEvents();
  setupEditorEvents();
  setupTerminalEvents();
  setupMacroEvents();
  setupKanbanEvents();
  setupWikiEvents();
  setupSshEvents();
  setupDockerEvents();
  setupStandaloneCanvasEvents();
  setupOrchestratorEvents();
  setupBrowserPanelEvents();
  setupDatabaseEvents();
  setupPostmanEvents();

  await Promise.all([
    setupChatEvents(),
    setupClipboardEvents(),
    setupAppearanceEvents(),
    setupUpdaterEvents(),
    setupSquadEvents(),
  ]);

  // Live sync provider/model/API key across windows without hijacking per-window workspace
  await listen<AiConfig>(EVENT_AI_CONFIG_CHANGED, (event) => {
    applyAiConfigToUi(event.payload);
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
    loadKanbanBoard(),
    loadWikiPages(),
    loadSshProfiles(),
    loadDockerStatus(),
    loadStandaloneCanvasFiles(),
    loadOrchestratorData(),
    loadDatabaseConnections(),
    loadPostmanData(),
    initTerminal(),
    loadUpdaterStatus(),
  ]);
}

void bootstrap();

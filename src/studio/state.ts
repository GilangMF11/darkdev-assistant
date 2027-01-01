import {
  AgentLogEntry,
  AiConfig,
  ClipboardEntry,
  CustomMacro,
  PetSettings,
  WorkspaceEntry,
} from "../types";

export const WORKSPACE_DRAG_MIME = "application/x-darkdev-workspace-path";

export interface OpenTab {
  path: string;
  content: string;
  savedContent: string;
  readOnly?: boolean;
}

export const studioState = {
  openTabs: new Map<string, OpenTab>(),
  activeFilePath: null as string | null,
  expandedDirs: new Set<string>(),
  gitStatusMap: new Map<string, string>(),
  macrosList: [] as CustomMacro[],
  aiConfig: null as AiConfig | null,
  activeWorkspaceRoot: "",
  currentWindowLabel: "",
  renderTreeSeq: 0,
  draggedWorkspacePath: null as string | null,
  workspaceSwitchInFlight: "",
  termHistory: [] as string[],
  termHistoryIdx: -1,
  wordWrapEnabled: false,
  explorerFilterQuery: "",
  sidePaneMode: "none" as "none" | "markdown" | "split",
  splitPinnedPath: null as string | null,
  splitPinnedContent: "",
  findMatches: [] as number[],
  findCurrentIdx: -1,
  agentLogs: [] as AgentLogEntry[],
  clipboardEntries: [] as ClipboardEntry[],
  workspacePathsCache: null as WorkspaceEntry[] | null,
  studioPetSettings: {
    autonomousMovement: false,
    silentMode: false,
    windowTitleContext: false,
    deepAppContext: false,
    screenVisionEnabled: false,
    agentMode: false,
    proactiveReactions: true,
    studioTheme: "cyber-cyan",
    petSkin: "classic",
    petAccessory: "none",
  } as PetSettings,
  // ponytail: direct callbacks instead of an event bus to avoid circular imports between studio modules
  sendChatPromptFn: null as ((rawPrompt: string) => Promise<void>) | null,
  syncEditorVisualsFn: null as (() => void) | null,
};

let toastTimer: number | null = null;

export function showToast(msg: string, isError = false): void {
  const toastEl = document.getElementById("studio-toast");
  if (!toastEl) return;
  const trimmed = msg.trim();
  if (!trimmed) {
    toastEl.textContent = "";
    toastEl.classList.add("hidden");
    return;
  }
  toastEl.textContent = trimmed;
  toastEl.className = `pointer-events-none fixed bottom-3 right-3 z-40 max-w-[360px] truncate rounded-md border px-3 py-1.5 text-[11px] font-medium shadow-lg ${
    isError
      ? "border-rose-500/40 bg-[#0f172a] text-rose-300"
      : "border-white/15 bg-[#0f172a] text-slate-100"
  }`;
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    const el = document.getElementById("studio-toast");
    if (el) {
      el.textContent = "";
      el.classList.add("hidden");
    }
  }, 4500);
}

export function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function stripAnsi(text: string): string {
  return text.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "");
}

export function normalizeWorkspacePath(raw: string): string {
  const trimmed = (raw ?? "").trim();
  if (trimmed === "/" || trimmed === "\\") return trimmed;
  return trimmed.replace(/[\\/]+$/, "");
}

export function switchTab(tabName: string): void {
  document.querySelectorAll<HTMLButtonElement>(".studio-tab").forEach((btn) => {
    const active = btn.dataset.tab === tabName;
    btn.classList.toggle("studio-tab-active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
  });

  document.querySelectorAll<HTMLElement>(".studio-panel").forEach((panel) => {
    const match = panel.id === `panel-${tabName}`;
    panel.classList.toggle("hidden", !match);
    if (panel.id !== "panel-macros" && panel.id !== "panel-appearance") {
      panel.classList.toggle("flex", match);
    }
  });
}

export function triggerChatPromptImmediately(promptText: string): void {
  switchTab("chat");
  if (studioState.sendChatPromptFn) {
    void studioState.sendChatPromptFn(promptText);
    return;
  }
  const chatInput = document.getElementById("chat-input") as HTMLInputElement | null;
  const chatForm = document.getElementById("chat-form") as HTMLFormElement | null;
  if (!chatInput || !chatForm) return;
  chatInput.value = promptText;
  chatForm.requestSubmit();
}

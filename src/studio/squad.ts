import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  AgyModelInfo,
  AiConfig,
  ChatStreamPayload,
  CommandCodeAuthStatus,
  CommandCodeModelInfo,
  GenericCliAuthStatus,
  CopilotAuthStatus,
  EVENT_AI_CONFIG_CHANGED,
  EVENT_CHAT_STREAM,
  EVENT_SQUAD_FIGCRAFT_UPDATED,
  EVENT_SQUAD_STREAM,
  EVENT_SQUAD_UPDATE,
  FigcraftLiveEventPayload,
  FigcraftStatus,
  RoleAiProfile,
  SquadAskResult,
  SquadBoard,
  SquadHandoffMode,
  SquadPreset,
  SquadRole,
  SquadSessionDetail,
  SquadSkillInfo,
  SquadStageResult,
  SquadStreamKind,
  SquadStreamPayload,
  StageStatus,
  UiUxEngine,
} from "../types";
import { attachFileMentionAutocomplete } from "./chat";
import { openFileInEditor, reloadOpenTabsFromDisk } from "./editor";
import { dismissActiveModal } from "./modals";
import {
  ProviderModelOption,
  ProviderRuntimeStatusMap,
  formatIssuesAsMarkdown,
  getProviderModelOptions,
  parseAskMention,
  parseDecisionsHistory,
  resolveEffectiveProfile,
  resolveProviderConfigStatus,
} from "./squadChatHelpers";
import {
  CANVAS_VIEWPORTS,
  CanvasViewport,
  SlopWarning,
  analyzeAntiSlop,
  formatCanvasModeBadge,
  formatFigcraftLiveStatus,
  prepareSandboxedCanvasHtml,
  prepareSandboxedFigcraftDoc,
  validateFigcraftLoopbackUrl,
} from "./squadCanvasHelpers";
import { escapeHtml, showToast, switchTab } from "./state";
import { refreshWorkspace } from "./workspace";

const SQUAD_ROLES: readonly SquadRole[] = [
  "pm",
  "ui_ux",
  "architect",
  "engineer",
  "reviewer",
  "qa",
];

const ROLE_AI_PROVIDERS: ReadonlyArray<{ value: string; label: string }> = [
  { value: "", label: "Follow Global" },
  { value: "gemini", label: "Gemini" },
  { value: "openai", label: "OpenAI" },
  { value: "anthropic", label: "Anthropic" },
  { value: "ollama", label: "Ollama" },
  { value: "antigravity", label: "Antigravity" },
  { value: "copilot", label: "GitHub Copilot" },
  { value: "commandcode", label: "Command Code" },
  { value: "claude_code", label: "Claude Code CLI" },
  { value: "codex", label: "OpenAI Codex CLI" },
  { value: "gemini_cli", label: "Gemini CLI" },
];

const SQUAD_CUSTOM_MODEL_VALUE = "__custom__";
let providerRuntimeStatuses: ProviderRuntimeStatusMap = {};
let dynamicProviderModels: Partial<Record<string, ProviderModelOption[]>> = {};
let providerMetadataLoaded = false;
let loadingProviderMetadata = false;
const manualModelRoles = new Set<SquadRole>();

function providerDotClass(state: "ready" | "needs_auth" | "missing" | "checking"): string {
  if (state === "ready") return "bg-[#4cc38a]";
  if (state === "needs_auth") return "bg-[#e5a93c]";
  return "bg-[#85858b]";
}

async function refreshSquadProviderMetadata(force = false): Promise<void> {
  if (loadingProviderMetadata) return;
  if (providerMetadataLoaded && !force) return;
  loadingProviderMetadata = true;
  if (force) {
    providerRuntimeStatuses = {};
    renderRoleAiConfig();
  }
  try {
    const [, copilotRes, ccAuthRes, agyModelsRes, ccModelsRes, claudeRes, codexRes, geminiCliRes] =
      await Promise.allSettled([
        ensureGlobalAiConfig(),
        invoke<CopilotAuthStatus>("copilot_auth_status"),
        invoke<CommandCodeAuthStatus>("commandcode_auth_status"),
        invoke<AgyModelInfo[]>("agy_list_models"),
        invoke<CommandCodeModelInfo[]>("commandcode_list_models"),
        invoke<GenericCliAuthStatus>("cli_auth_status", { provider: "claude_code" }),
        invoke<GenericCliAuthStatus>("cli_auth_status", { provider: "codex" }),
        invoke<GenericCliAuthStatus>("cli_auth_status", { provider: "gemini_cli" }),
      ]);

    const nextStatuses: ProviderRuntimeStatusMap = {};

    if (copilotRes.status === "fulfilled") {
      const s = copilotRes.value;
      nextStatuses.copilot = s.installed && s.authenticated
        ? { state: "ready", label: s.account ? `Logged in (${s.account})` : "Logged in" }
        : s.installed
          ? { state: "needs_auth", label: "Not logged in" }
          : { state: "missing", label: "CLI missing" };
    } else {
      nextStatuses.copilot = { state: "missing", label: "Unavailable" };
    }

    if (ccAuthRes.status === "fulfilled") {
      const s = ccAuthRes.value;
      nextStatuses.commandcode = s.installed && s.authenticated
        ? { state: "ready", label: "Logged in" }
        : s.installed
          ? { state: "needs_auth", label: "Not logged in" }
          : { state: "missing", label: "CLI missing" };
    } else {
      nextStatuses.commandcode = { state: "missing", label: "Unavailable" };
    }

    const mapGenericCli = (
      res: PromiseSettledResult<GenericCliAuthStatus>
    ): { state: "ready" | "needs_auth" | "missing"; label: string } => {
      if (res.status !== "fulfilled") return { state: "missing", label: "Unavailable" };
      const s = res.value;
      if (s.installed && s.authenticated) return { state: "ready", label: "Logged in" };
      if (s.installed) return { state: "needs_auth", label: "Not logged in" };
      return { state: "missing", label: "CLI missing" };
    };
    nextStatuses.claude_code = mapGenericCli(claudeRes);
    nextStatuses.codex = mapGenericCli(codexRes);
    nextStatuses.gemini_cli = mapGenericCli(geminiCliRes);

    const nextModels: Partial<Record<string, ProviderModelOption[]>> = { ...dynamicProviderModels };
    if (agyModelsRes.status === "fulfilled") {
      const models = agyModelsRes.value.map((m) => ({
        id: m.id,
        label: m.label && m.label !== m.id ? `${m.label} (${m.id})` : m.id,
      }));
      nextModels.antigravity = models;
      nextStatuses.antigravity = models.length > 0
        ? { state: "ready", label: "Logged in" }
        : { state: "needs_auth", label: "Not logged in" };
    } else {
      nextStatuses.antigravity = { state: "needs_auth", label: "Not logged in" };
    }

    if (ccModelsRes.status === "fulfilled") {
      nextModels.commandcode = ccModelsRes.value.map((m) => ({
        id: m.id,
        label: m.label && m.label !== m.id ? `${m.label} (${m.id})` : m.id,
      }));
    }

    providerRuntimeStatuses = nextStatuses;
    dynamicProviderModels = nextModels;
    providerMetadataLoaded = true;
  } finally {
    loadingProviderMetadata = false;
    renderRoleAiConfig();
  }
}

const ROLE_LABELS: Record<SquadRole, string> = {
  pm: "1. Senior PM",
  ui_ux: "2. UI/UX",
  architect: "3. Architect",
  engineer: "4. Engineer",
  reviewer: "5. Reviewer",
  qa: "6. QA",
};

const DEFAULT_MAX_LOOPS = 5;

const LOADING_SPINNER_HTML = `<svg class="h-3 w-3 shrink-0 animate-spin" viewBox="0 0 24 24" fill="none" aria-hidden="true">
  <circle cx="12" cy="12" r="9" stroke="currentColor" stroke-opacity="0.25" stroke-width="2.5" />
  <path d="M21 12a9 9 0 0 0-9-9" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" />
</svg>`;

const statusSvg = (cls: string, body: string): string =>
  `<svg class="h-4 w-4 shrink-0 ${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;

const STATUS_BADGE: Record<StageStatus, { label: string; icon: string }> = {
  pending: {
    label: "Pending",
    icon: statusSvg("text-[#85858b]", '<circle cx="12" cy="12" r="8"/>'),
  },
  running: {
    label: "Running",
    icon: statusSvg(
      "animate-spin text-[#ededed]",
      '<path d="M21 12a9 9 0 1 1-6.219-8.56"/>'
    ),
  },
  waiting_approval: {
    label: "Awaiting Approval",
    icon: statusSvg(
      "text-[#e5a93c]",
      '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>'
    ),
  },
  changes_requested: {
    label: "Changes Requested",
    icon: statusSvg(
      "text-[#e5484d]",
      '<circle cx="12" cy="12" r="9"/><path d="M12 8v4"/><path d="M12 16h.01"/>'
    ),
  },
  approved: {
    label: "Approved",
    icon: statusSvg(
      "text-[#4cc38a]",
      '<circle cx="12" cy="12" r="9"/><path d="m9 12 2 2 4-4"/>'
    ),
  },
  skipped: {
    label: "Skipped",
    icon: statusSvg("text-[#85858b]/60", '<circle cx="12" cy="12" r="9"/><path d="M8 12h8"/>'),
  },
};

function getMaxLoops(board: SquadBoard | null | undefined): number {
  const raw = board?.maxRevisionLoops;
  if (typeof raw !== "number" || !Number.isFinite(raw) || raw < 1) return DEFAULT_MAX_LOOPS;
  return Math.min(10, Math.max(1, Math.round(raw)));
}

function getHandoffMode(board: SquadBoard | null | undefined): SquadHandoffMode {
  return board?.handoffMode === "manual_gate" ? "manual_gate" : "auto";
}

interface ActiveStreamBubble {
  key: string;
  role: SquadRole;
  buffer: string;
  el: HTMLElement;
  bodyEl: HTMLElement;
  statusEl: HTMLElement;
}

let sessions: SquadBoard[] = [];
let activeDetail: SquadSessionDetail | null = null;
let selectedRole: SquadRole = "pm";
let activeView: "artifact" | "canvas" | "decisions" | "issues" = "artifact";
let canvasViewport: CanvasViewport = "desktop";
let canvasSource: "figcraft" | "html" | "loopback" = "html";
let canvasSourceSlug: string | null = null;
let newUiUxEngine: UiUxEngine = "auto";
let slopDrawerOpen = false;
let lastRenderedCanvasSlug: string | null = null;
let lastRenderedCanvasHtml: string | null = null;
let lastRenderedFigcraftSlug: string | null = null;
let lastRenderedFigcraftContent: string | null = null;
let lastRenderedLoopbackUrl: string | null = null;
let figcraftLiveStatus = "stopped";
let figcraftLiveUpdatedAtMs = 0;
let figcraftLivePaused = false;
let figcraftLiveError = "";
let figcraftWatchedSlug: string | null = null;
let isReexportingFigcraft = false;

function renderFigcraftLiveControls(): void {
  const statusEl = document.getElementById("squad-figcraft-live-status");
  const toggleBtn = document.getElementById("squad-figcraft-live-toggle") as HTMLButtonElement | null;
  const reexportBtn = document.getElementById("squad-figcraft-reexport-btn") as HTMLButtonElement | null;
  const syncBannerEl = document.getElementById("squad-canvas-sync-banner");
  const hasDesignFile = Boolean(activeDetail?.figcraft?.hasDesignFile);
  const show = activeView === "canvas" && hasDesignFile;

  statusEl?.classList.toggle("hidden", !show);
  toggleBtn?.classList.toggle("hidden", !show);
  reexportBtn?.classList.toggle("hidden", !show);

  if (statusEl && show) {
    const info = formatFigcraftLiveStatus(
      figcraftLivePaused ? "paused" : figcraftLiveStatus,
      figcraftLiveUpdatedAtMs
    );
    statusEl.textContent = info.label;
    const toneCls =
      info.tone === "ok"
        ? "border-emerald-500/45 bg-emerald-950/30 text-emerald-200"
        : info.tone === "warn"
          ? "border-amber-500/45 bg-amber-950/30 text-amber-200"
          : info.tone === "err"
            ? "border-rose-500/45 bg-rose-950/30 text-rose-200"
            : "border-slate-700 bg-slate-900 text-slate-300";
    statusEl.className = `rounded border px-2 py-0.5 font-mono text-[10px] ${toneCls}`;
  }

  if (toggleBtn && show) {
    toggleBtn.textContent = figcraftLivePaused ? "Live Sync" : "Jeda";
  }

  if (reexportBtn && show) {
    reexportBtn.disabled = isReexportingFigcraft;
    reexportBtn.textContent = isReexportingFigcraft ? "Mengekspor..." : "Ekspor Ulang";
  }

  if (syncBannerEl) {
    const showErr = show && Boolean(figcraftLiveError);
    syncBannerEl.textContent = showErr
      ? `Gagal sinkronisasi FigCraft (pratinjau terakhir tetap dipertahankan): ${figcraftLiveError}`
      : "";
    syncBannerEl.classList.toggle("hidden", !showErr);
  }
}

export async function stopFigcraftWatch(): Promise<void> {
  if (!figcraftWatchedSlug) return;
  figcraftWatchedSlug = null;
  if (!figcraftLivePaused) {
    figcraftLiveStatus = "stopped";
  }
  renderFigcraftLiveControls();
  try {
    await invoke("squad_figcraft_watch_stop");
  } catch {
    // Ignore stop errors during teardown
  }
}

async function syncFigcraftWatcherState(): Promise<void> {
  const slug = activeDetail?.board.slug ?? null;
  const hasDesignFile = Boolean(activeDetail?.figcraft?.hasDesignFile);
  const shouldWatch = activeView === "canvas" && Boolean(slug) && hasDesignFile && !figcraftLivePaused;

  if (!shouldWatch) {
    if (figcraftWatchedSlug) {
      await stopFigcraftWatch();
    }
    return;
  }

  if (figcraftWatchedSlug === slug) return;
  figcraftWatchedSlug = slug;
  try {
    const res = await invoke<FigcraftLiveEventPayload>("squad_figcraft_watch_start", { slug });
    figcraftLiveStatus = res.status || "offline";
    figcraftLiveUpdatedAtMs = res.updatedAtMs || figcraftLiveUpdatedAtMs;
    if (res.status !== "ready") {
      figcraftWatchedSlug = null;
      figcraftLiveError = res.status === "error" ? (res.error ?? "") : "";
    } else {
      figcraftLiveError = "";
    }
    renderFigcraftLiveControls();
  } catch (err) {
    figcraftWatchedSlug = null;
    figcraftLiveStatus = "error";
    figcraftLiveError = String(err);
    renderFigcraftLiveControls();
  }
}

async function checkFigcraftStatus(
  chipId = "squad-figcraft-status-chip",
  binInputId = "squad-new-figcraft-bin"
): Promise<void> {
  const chip = document.getElementById(chipId);
  const binInput = document.getElementById(binInputId) as HTMLInputElement | null;
  if (!chip) return;
  chip.textContent = "Checking figcraft-cli";
  chip.className =
    "inline-flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-0.5 font-mono text-[10px] text-[#85858b]";
  try {
    const status = await invoke<FigcraftStatus>("squad_check_figcraft", {
      customBinPath: binInput?.value.trim() || null,
    });
    if (status.available) {
      chip.innerHTML = `<span class="h-1.5 w-1.5 shrink-0 rounded-full bg-[#4cc38a]" aria-hidden="true"></span><span>${escapeHtml(
        status.version ? `FigCraft ready (${status.version})` : "FigCraft CLI ready"
      )}</span>`;
      chip.title = status.detail;
      chip.className =
        "inline-flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-0.5 font-mono text-[10px] text-[#ededed]";
    } else {
      chip.innerHTML = "";
      const dot = document.createElement("span");
      dot.className = "h-1.5 w-1.5 shrink-0 rounded-full bg-[#e5a93c]";
      dot.setAttribute("aria-hidden", "true");
      const label = document.createElement("span");
      label.textContent = "figcraft-cli not found ·";
      const guideBtn = document.createElement("button");
      guideBtn.type = "button";
      guideBtn.textContent = "Install guide";
      guideBtn.title = `Open ${status.installUrl}`;
      guideBtn.className =
        "cursor-pointer font-medium text-[#ededed] underline decoration-white/30 underline-offset-2 transition-colors duration-150 hover:decoration-white";
      guideBtn.addEventListener("click", async (event) => {
        event.preventDefault();
        event.stopPropagation();
        try {
          await invoke("terminal_open_url", { url: status.installUrl });
        } catch (err) {
          showToast(`Failed to open FigCraft guide: ${String(err)}`, true);
        }
      });
      chip.append(dot, label, guideBtn);
      chip.title = `${status.detail} (${status.installUrl})`;
      chip.className =
        "inline-flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-0.5 font-mono text-[10px] text-[#a1a1a6]";
    }
  } catch (err) {
    chip.textContent = "Failed to check figcraft-cli";
    chip.title = String(err);
    chip.className =
      "inline-flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-0.5 font-mono text-[10px] text-[#e5484d]";
  }
}

function renderSessionFigcraftConfig(): void {
  const binInput = document.getElementById("squad-session-figcraft-bin") as HTMLInputElement | null;
  const saveBtn = document.getElementById("squad-session-figcraft-save") as HTMLButtonElement | null;
  const engine: UiUxEngine = activeDetail?.board.uiUxEngine ?? "auto";
  const disabled = !activeDetail || isRunningStage;

  document.querySelectorAll<HTMLButtonElement>(".squad-session-engine-btn").forEach((btn) => {
    const active = btn.dataset.sessionEngine === engine;
    btn.disabled = disabled;
    btn.setAttribute("aria-checked", String(active));
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("text-slate-400", !active);
    btn.classList.toggle("hover:text-slate-100", !active);
  });

  if (binInput) {
    binInput.disabled = disabled;
    if (document.activeElement !== binInput) {
      binInput.value = activeDetail?.board.figcraftBinPath ?? "";
    }
  }
  if (saveBtn) saveBtn.disabled = disabled;
}
let discoveredSkills: SquadSkillInfo[] = [];
let globalAiConfig: AiConfig | null = null;
let isRunningStage = false;
let isSavingRoleAi = false;
let hydratedSlug: string | null = null;
let activeStreamBubble: ActiveStreamBubble | null = null;

function findDiscoveredSkill(name: string): SquadSkillInfo | undefined {
  const key = name.trim().toLowerCase();
  return discoveredSkills.find((skill) => skill.name.trim().toLowerCase() === key);
}

function listRoleSkills(role: SquadRole): Array<{ name: string; skill?: SquadSkillInfo }> {
  const configured = activeDetail?.board.roleSkills?.[role] ?? [];
  return configured.map((name) => ({ name, skill: findDiscoveredSkill(name) }));
}

async function ensureGlobalAiConfig(force = false): Promise<AiConfig | null> {
  if (globalAiConfig && !force) return globalAiConfig;
  try {
    globalAiConfig = await invoke<AiConfig>("get_ai_config");
  } catch {
    // Keep last known config if IPC fails transiently
  }
  return globalAiConfig;
}

function formatEffectiveAiTag(role: SquadRole): string {
  const eff = resolveEffectiveProfile(role, activeDetail?.board.roleAi, globalAiConfig);
  return `${eff.provider}/${eff.model || "default"}`;
}

function cloneRoleAiMap(
  source: Record<string, RoleAiProfile> | null | undefined
): Record<string, RoleAiProfile> {
  const out: Record<string, RoleAiProfile> = {};
  if (!source) return out;
  for (const role of SQUAD_ROLES) {
    const entry = source[role];
    if (!entry) continue;
    const provider = entry.provider?.trim() || null;
    const model = entry.model?.trim() || null;
    if (provider || model) {
      out[role] = { provider, model };
    }
  }
  return out;
}

function announceRoleAiStatus(message: string): void {
  const el = document.getElementById("squad-ai-status");
  if (el) el.textContent = message;
}

function setResetAllConfirmVisible(visible: boolean, restoreFocus = false): void {
  const triggerBtn = document.getElementById("squad-ai-reset-all") as HTMLButtonElement | null;
  const confirmBox = document.getElementById("squad-ai-reset-confirm");
  const yesBtn = document.getElementById("squad-ai-reset-confirm-yes") as HTMLButtonElement | null;
  triggerBtn?.classList.toggle("hidden", visible);
  confirmBox?.classList.toggle("hidden", !visible);
  if (visible) {
    yesBtn?.focus();
  } else if (restoreFocus) {
    triggerBtn?.focus();
  }
}

async function saveRoleAi(
  nextMap: Record<string, RoleAiProfile>,
  statusMessage: string
): Promise<void> {
  if (!activeDetail || isRunningStage || isSavingRoleAi) return;
  isSavingRoleAi = true;
  renderRoleAiConfig();
  try {
    const updated = await invoke<SquadBoard>("squad_update_session_settings", {
      slug: activeDetail.board.slug,
      handoffMode: null,
      maxRevisionLoops: null,
      resetLoopCount: false,
      roleAi: nextMap,
    });
    if (activeDetail && activeDetail.board.slug === updated.slug) {
      activeDetail.board = updated;
    }
    announceRoleAiStatus(statusMessage);
    showToast(statusMessage);
  } catch (err) {
    showToast(String(err), true);
  } finally {
    isSavingRoleAi = false;
    setResetAllConfirmVisible(false);
    renderRoleAiConfig();
    renderStepper();
    renderViewer();
  }
}

function renderRoleAiConfig(): void {
  const summaryEl = document.getElementById("squad-ai-global-summary");
  const providerStripEl = document.getElementById("squad-ai-provider-strip");
  const lockNoteEl = document.getElementById("squad-ai-lock-note");
  const emptyEl = document.getElementById("squad-ai-empty");
  const bulkBarEl = document.getElementById("squad-ai-bulk-bar");
  const resetAllBtn = document.getElementById("squad-ai-reset-all") as HTMLButtonElement | null;
  const refreshBtn = document.getElementById("squad-ai-refresh-providers") as HTMLButtonElement | null;
  const listEl = document.getElementById("squad-ai-role-list");

  const globalProvider = (globalAiConfig?.llmProvider ?? "").trim().toLowerCase() || "gemini";
  const globalModel =
    (globalProvider === "gemini" ? globalAiConfig?.geminiModel : globalAiConfig?.llmModel)?.trim() ||
    "(provider default)";
  if (summaryEl) {
    summaryEl.textContent = `Global: ${globalProvider} · ${globalModel}`;
  }
  if (refreshBtn) {
    refreshBtn.disabled = loadingProviderMetadata;
    refreshBtn.textContent = loadingProviderMetadata ? "Checking" : "Refresh status";
  }

  if (providerStripEl) {
    providerStripEl.innerHTML = "";
    for (const def of ROLE_AI_PROVIDERS) {
      if (!def.value) continue;
      const st = resolveProviderConfigStatus(def.value, globalAiConfig, providerRuntimeStatuses);
      const chip = document.createElement("span");
      chip.className =
        "inline-flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-1 text-[11px] text-[#a1a1a6]";
      chip.title = `${def.label}: ${st.label}`;
      chip.innerHTML = `
        <span class="h-1.5 w-1.5 shrink-0 rounded-full ${providerDotClass(st.state)}" aria-hidden="true"></span>
        <span class="font-medium text-[#ededed]">${escapeHtml(def.label)}</span>
        <span class="font-mono text-[10px] text-[#85858b]">${escapeHtml(st.label)}</span>
      `;
      providerStripEl.appendChild(chip);
    }
  }

  if (!listEl) return;

  if (!activeDetail) {
    lockNoteEl?.classList.add("hidden");
    emptyEl?.classList.remove("hidden");
    bulkBarEl?.classList.add("hidden");
    setResetAllConfirmVisible(false);
    listEl.innerHTML = "";
    return;
  }

  const board = activeDetail.board;
  const roleAi = board.roleAi ?? {};
  const locked = isRunningStage || isSavingRoleAi;
  const hasAnyOverride = SQUAD_ROLES.some((r) => {
    const entry = roleAi[r];
    return Boolean(entry?.provider?.trim() || entry?.model?.trim());
  });

  emptyEl?.classList.add("hidden");
  bulkBarEl?.classList.remove("hidden");
  lockNoteEl?.classList.toggle("hidden", !isRunningStage);
  if (resetAllBtn) {
    resetAllBtn.disabled = locked || !hasAnyOverride;
  }
  if (locked || !hasAnyOverride) {
    setResetAllConfirmVisible(false);
  }

  listEl.innerHTML = "";
  for (const role of SQUAD_ROLES) {
    const entry = roleAi[role] ?? {};
    const explicitProvider = (entry.provider ?? "").trim().toLowerCase();
    const explicitModel = (entry.model ?? "").trim();
    const eff = resolveEffectiveProfile(role, roleAi, globalAiConfig);
    const effProviderStatus = resolveProviderConfigStatus(
      eff.provider,
      globalAiConfig,
      providerRuntimeStatuses
    );
    const isCustom = !eff.providerInherited || !eff.modelInherited;
    const providerModels = getProviderModelOptions(eff.provider, dynamicProviderModels);
    const isManualMode = manualModelRoles.has(role);

    const row = document.createElement("div");
    row.className =
      "space-y-2 rounded-lg border border-white/[0.08] bg-[#19191b] px-3 py-2";

    const top = document.createElement("div");
    top.className = "flex flex-wrap items-center gap-2";

    const roleMeta = document.createElement("div");
    roleMeta.className = "flex min-w-[120px] items-center gap-2";
    const dot = document.createElement("span");
    dot.setAttribute("aria-hidden", "true");
    dot.title = `${eff.provider}: ${effProviderStatus.label}`;
    dot.className = `inline-block h-1.5 w-1.5 shrink-0 rounded-full ${providerDotClass(effProviderStatus.state)}`;
    const nameSpan = document.createElement("span");
    nameSpan.className = "text-xs font-medium text-[#ededed]";
    nameSpan.textContent = ROLE_LABELS[role];
    roleMeta.append(dot, nameSpan);

    const providerSel = document.createElement("select");
    providerSel.className =
      "h-8 min-w-[168px] rounded-lg border border-white/[0.08] bg-[#0f0f10] px-2 text-[11px] text-[#ededed] outline-none focus:border-white/25 disabled:opacity-50";
    providerSel.setAttribute("aria-label", `AI provider for ${ROLE_LABELS[role]}`);
    providerSel.disabled = locked;
    for (const optDef of ROLE_AI_PROVIDERS) {
      const opt = document.createElement("option");
      opt.value = optDef.value;
      if (!optDef.value) {
        const gStatus = resolveProviderConfigStatus(globalProvider, globalAiConfig, providerRuntimeStatuses);
        opt.textContent = `${optDef.label} (${globalProvider} · ${gStatus.label})`;
      } else {
        const st = resolveProviderConfigStatus(optDef.value, globalAiConfig, providerRuntimeStatuses);
        opt.textContent = `${optDef.label} · ${st.label}`;
      }
      providerSel.appendChild(opt);
    }
    providerSel.value = explicitProvider;

    const modelWrap = document.createElement("div");
    modelWrap.className = "flex min-w-[180px] flex-1 items-center gap-1.5";

    const modelSel = document.createElement("select");
    modelSel.className =
      "h-8 w-full rounded-lg border border-white/[0.08] bg-[#0f0f10] px-2 font-mono text-[11px] text-[#ededed] outline-none focus:border-white/25 disabled:opacity-50";
    modelSel.setAttribute("aria-label", `Model for ${ROLE_LABELS[role]}`);
    modelSel.disabled = locked;

    const defaultModelOpt = document.createElement("option");
    defaultModelOpt.value = "";
    defaultModelOpt.textContent = eff.modelInherited
      ? `Default (${eff.model || "provider default"})`
      : "Provider default";
    modelSel.appendChild(defaultModelOpt);

    for (const m of providerModels) {
      const opt = document.createElement("option");
      opt.value = m.id;
      opt.textContent = m.label;
      modelSel.appendChild(opt);
    }
    if (explicitModel && !providerModels.some((m) => m.id === explicitModel)) {
      const savedOpt = document.createElement("option");
      savedOpt.value = explicitModel;
      savedOpt.textContent = `${explicitModel} (custom)`;
      modelSel.appendChild(savedOpt);
    }
    const customOpt = document.createElement("option");
    customOpt.value = SQUAD_CUSTOM_MODEL_VALUE;
    customOpt.textContent = "Custom model...";
    modelSel.appendChild(customOpt);
    modelSel.value = isManualMode ? SQUAD_CUSTOM_MODEL_VALUE : explicitModel;

    const modelInput = document.createElement("input");
    modelInput.type = "text";
    modelInput.maxLength = 120;
    modelInput.value = explicitModel;
    modelInput.placeholder = `Custom model for ${eff.provider}`;
    modelInput.disabled = locked;
    modelInput.setAttribute("aria-label", `Custom model for ${ROLE_LABELS[role]}`);
    modelInput.className =
      "h-8 w-full rounded-lg border border-white/[0.08] bg-[#0f0f10] px-2 font-mono text-[11px] text-[#ededed] placeholder:text-[#85858b] outline-none focus:border-white/25 disabled:opacity-50";

    if (isManualMode) {
      modelSel.classList.add("hidden");
    } else {
      modelInput.classList.add("hidden");
    }
    modelWrap.append(modelSel, modelInput);

    const resetBtn = document.createElement("button");
    resetBtn.type = "button";
    resetBtn.textContent = "Reset";
    resetBtn.disabled = locked || !isCustom;
    resetBtn.className =
      "h-8 rounded-lg border border-white/[0.08] bg-[#141415] px-2.5 text-[11px] font-medium text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed] disabled:opacity-40";

    const applyAllBtn = document.createElement("button");
    applyAllBtn.type = "button";
    applyAllBtn.textContent = "Apply to all";
    applyAllBtn.disabled = locked;
    applyAllBtn.className =
      "h-8 rounded-lg border border-white/[0.08] bg-[#141415] px-2.5 text-[11px] font-medium text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed] disabled:opacity-40";

    const footer = document.createElement("div");
    footer.className = "flex flex-wrap items-center justify-between gap-2 pl-3.5 text-[11px]";
    const readout = document.createElement("span");
    readout.className = "font-mono text-[#85858b]";
    const provTag = eff.providerInherited ? " (global)" : "";
    const modelTag = eff.modelInherited ? " (global)" : "";
    const authWarning =
      effProviderStatus.state !== "ready" ? ` · ${effProviderStatus.label}` : "";
    readout.textContent = `Active: ${eff.provider}${provTag} / ${eff.model || "(provider default)"}${modelTag}${authWarning}`;
    if (effProviderStatus.state === "needs_auth") {
      readout.className = "font-mono text-[#e5a93c]";
    }

    const errorEl = document.createElement("span");
    errorEl.setAttribute("role", "alert");
    errorEl.className = "hidden text-[11px] text-[#e5484d]";

    providerSel.addEventListener("change", () => {
      manualModelRoles.delete(role);
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      const nextProv = providerSel.value.trim() || null;
      // Clear stale model from previous provider so the new provider's picker starts clean
      if (nextProv) {
        next[role] = { provider: nextProv, model: null };
      } else {
        delete next[role];
      }
      void saveRoleAi(next, `Updated provider for @${role}`);
    });

    modelSel.addEventListener("change", () => {
      const picked = modelSel.value;
      if (picked === SQUAD_CUSTOM_MODEL_VALUE) {
        manualModelRoles.add(role);
        modelSel.classList.add("hidden");
        modelInput.classList.remove("hidden");
        modelInput.focus();
        modelInput.select();
        return;
      }
      manualModelRoles.delete(role);
      const trimmed = picked.trim();
      if (trimmed === explicitModel) return;
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      const curProv = next[role]?.provider?.trim() || null;
      if (curProv || trimmed) {
        next[role] = { provider: curProv, model: trimmed || null };
      } else {
        delete next[role];
      }
      void saveRoleAi(next, `Updated model for @${role}`);
    });

    const commitModelInput = () => {
      const raw = modelInput.value;
      if (raw.length > 0 && raw.trim().length === 0) {
        modelInput.setAttribute("aria-invalid", "true");
        errorEl.textContent = "Model name cannot be blank";
        errorEl.classList.remove("hidden");
        return;
      }
      modelInput.removeAttribute("aria-invalid");
      errorEl.textContent = "";
      errorEl.classList.add("hidden");
      manualModelRoles.delete(role);

      const trimmed = raw.trim();
      if (trimmed === explicitModel) {
        renderRoleAiConfig();
        return;
      }
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      const curProv = next[role]?.provider?.trim() || null;
      if (curProv || trimmed) {
        next[role] = { provider: curProv, model: trimmed || null };
      } else {
        delete next[role];
      }
      void saveRoleAi(next, `Updated model for @${role}`);
    };

    modelInput.addEventListener("blur", (event) => {
      if (event.relatedTarget === applyAllBtn || event.relatedTarget === resetBtn) {
        return;
      }
      commitModelInput();
    });
    modelInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        modelInput.blur();
      } else if (event.key === "Escape") {
        event.preventDefault();
        manualModelRoles.delete(role);
        modelInput.value = explicitModel;
        modelInput.removeAttribute("aria-invalid");
        errorEl.textContent = "";
        errorEl.classList.add("hidden");
        renderRoleAiConfig();
      }
    });

    resetBtn.addEventListener("click", () => {
      manualModelRoles.delete(role);
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      delete next[role];
      void saveRoleAi(next, `Reset @${role} to global`);
    });

    applyAllBtn.addEventListener("click", () => {
      const activeMod = manualModelRoles.has(role)
        ? modelInput.value.trim()
        : modelSel.value === SQUAD_CUSTOM_MODEL_VALUE
          ? modelInput.value.trim()
          : modelSel.value.trim();
      if (manualModelRoles.has(role) && modelInput.value.length > 0 && !activeMod) {
        modelInput.setAttribute("aria-invalid", "true");
        errorEl.textContent = "Model name cannot be blank";
        errorEl.classList.remove("hidden");
        modelInput.focus();
        return;
      }
      manualModelRoles.clear();
      const next: Record<string, RoleAiProfile> = {};
      const prov = providerSel.value.trim() || null;
      const mod = activeMod || null;
      if (prov || mod) {
        for (const r of SQUAD_ROLES) {
          next[r] = { provider: prov, model: mod };
        }
      }
      void saveRoleAi(next, `Applied @${role} configuration to all roles`);
    });

    top.append(roleMeta, providerSel, modelWrap, resetBtn, applyAllBtn);
    footer.append(readout, errorEl);

    const skillsWrap = document.createElement("div");
    skillsWrap.className = "flex flex-wrap items-center gap-1.5 pl-3.5";
    const skillStates = listRoleSkills(role);
    const loadedSkillCount = skillStates.filter((state) => Boolean(state.skill)).length;
    const skillsLabel = document.createElement("span");
    skillsLabel.className = "font-mono text-[10px] text-slate-500";
    skillsLabel.textContent =
      skillStates.length === 0 ? "Skills: —" : `Skills: ${loadedSkillCount}/${skillStates.length}`;
    skillsWrap.appendChild(skillsLabel);
    for (const state of skillStates) {
      const chip = document.createElement("span");
      chip.textContent = state.name;
      if (state.skill) {
        chip.className =
          "rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5 font-mono text-[10px] text-slate-200";
        chip.title = `${state.skill.description || "Installed skill"}\n${state.skill.path}`;
      } else {
        chip.className =
          "rounded border border-dashed border-slate-800 px-1.5 py-0.5 font-mono text-[10px] text-slate-500";
        chip.title =
          "Not installed — add SKILL.md under .commandcode/skills/, .agents/skills/, ~/.gemini/config/skills/, or ~/.commandcode/skills/.";
      }
      skillsWrap.appendChild(chip);
    }

    row.append(top, footer, skillsWrap);
    listEl.appendChild(row);
  }
}

function formatShortTime(iso?: string): string {
  const dt = iso ? new Date(iso) : new Date();
  if (Number.isNaN(dt.getTime())) return "";
  return dt.toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit", hour12: false });
}

function scrollThreadIfNearBottom(threshold = 48): void {
  const el = document.getElementById("squad-stream-body");
  if (!el) return;
  const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
  if (dist <= threshold) {
    el.scrollTop = el.scrollHeight;
  }
}

function clearThreadEmptyPlaceholder(threadEl: HTMLElement): void {
  const placeholder = threadEl.querySelector("[data-squad-empty]");
  if (placeholder) placeholder.remove();
}

function renderEmptyThread(hasSession: boolean): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  activeStreamBubble = null;
  threadEl.innerHTML = hasSession
    ? `<div data-squad-empty="1" class="rounded-lg border border-white/[0.08] bg-[#141415] px-3 py-2 text-xs text-[#85858b]">No conversation yet. Pick a role or type <span class="font-mono text-[#ededed]">@reviewer</span> to ask; notes are saved to <span class="font-mono text-[#ededed]">decisions.md</span>.</div>`
    : `<div data-squad-empty="1" class="rounded-lg border border-white/[0.08] bg-[#141415] px-3 py-2 text-xs text-[#85858b]">Select or create a Senior Squad session to start cross-role discussion.</div>`;
}

function appendUserBubble(role: SquadRole, question: string, timeLabel = formatShortTime()): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  clearThreadEmptyPlaceholder(threadEl);
  const wrap = document.createElement("div");
  wrap.className = "self-end max-w-[88%] rounded-lg border border-white/[0.08] bg-[#19191b] px-3 py-2";
  wrap.innerHTML = `
    <div class="mb-1 flex items-center justify-between gap-3 font-mono text-[11px] text-[#85858b]">
      <span>To @${escapeHtml(role)}</span>
      <span>${escapeHtml(timeLabel)}</span>
    </div>
    <p class="whitespace-pre-wrap break-words text-xs leading-5 text-[#ededed]">${escapeHtml(question)}</p>
  `;
  threadEl.appendChild(wrap);
  threadEl.scrollTop = threadEl.scrollHeight;
}

function createRoleBubble(
  role: SquadRole,
  sourceLabel: string,
  initialMarkdown: string,
  streaming: boolean,
  timeLabel = formatShortTime()
): { el: HTMLElement; bodyEl: HTMLElement; statusEl: HTMLElement } {
  const threadEl = document.getElementById("squad-stream-body");
  const wrap = document.createElement("div");
  wrap.className = `self-start w-full rounded-lg border border-white/[0.08] bg-[#141415] px-3 py-2 ${
    streaming ? "border-l-2 border-l-[var(--studio-primary-border)]" : ""
  }`;

  const header = document.createElement("div");
  header.className = "mb-1.5 flex items-center justify-between gap-2";
  header.innerHTML = `
    <div class="flex items-center gap-2">
      <span class="rounded-md border border-white/[0.08] bg-[#0f0f10] px-1.5 py-0.5 font-mono text-[11px] font-medium text-[#ededed]">@${escapeHtml(role)}</span>
      <span class="text-[11px] text-[#85858b]">${escapeHtml(sourceLabel)}</span>
    </div>
  `;

  const statusEl = document.createElement("span");
  statusEl.className = `font-mono text-[11px] ${streaming ? "inline-flex items-center gap-1.5 text-[#ededed]" : "text-[#85858b]"}`;
  if (streaming) {
    statusEl.innerHTML = `${LOADING_SPINNER_HTML}<span>Writing...</span>`;
  } else {
    statusEl.textContent = timeLabel;
  }
  header.appendChild(statusEl);

  const bodyEl = document.createElement("div");
  bodyEl.className = "break-words text-xs leading-5 text-[#ededed] [&_pre]:overflow-x-auto";
  bodyEl.innerHTML = initialMarkdown
    ? renderMarkdownToHtml(initialMarkdown)
    : '<span class="text-[#85858b]">Waiting for response...</span>';

  wrap.appendChild(header);
  wrap.appendChild(bodyEl);

  if (threadEl) {
    clearThreadEmptyPlaceholder(threadEl);
    threadEl.appendChild(wrap);
    scrollThreadIfNearBottom(96);
  }
  return { el: wrap, bodyEl, statusEl };
}

function finalizeActiveStreamBubble(statusOverride?: string): void {
  if (!activeStreamBubble) return;
  activeStreamBubble.el.classList.remove("border-l-2", "border-l-[var(--studio-primary)]");
  activeStreamBubble.statusEl.className = "font-mono text-[11px] text-slate-400";
  activeStreamBubble.statusEl.textContent = statusOverride ?? formatShortTime();
  activeStreamBubble = null;
}

function ensureRoleStreamBubble(
  slug: string,
  role: SquadRole,
  kind: SquadStreamKind
): ActiveStreamBubble {
  const key = `${slug}:${role}:${kind}`;
  if (activeStreamBubble && activeStreamBubble.key === key) {
    return activeStreamBubble;
  }
  finalizeActiveStreamBubble();
  const sourceLabel = kind === "ask" ? "Clarification" : "Stage Execution";
  const created = createRoleBubble(role, sourceLabel, "", true);
  activeStreamBubble = { key, role, buffer: "", ...created };
  return activeStreamBubble;
}

function appendHandoffCard(
  fromRole: SquadRole,
  toRole: SquadRole,
  direction: "forward" | "revision",
  loopCount: number,
  maxLoops: number,
  reason: string
): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  clearThreadEmptyPlaceholder(threadEl);
  const card = document.createElement("div");

  if (direction === "forward") {
    card.className =
      "w-full rounded-lg border border-white/[0.08] border-l-2 border-l-[var(--studio-primary-border)] bg-[#141415] px-3 py-2 text-xs text-[#ededed]";
    card.innerHTML = `
      <div class="mb-1 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px]">
        <span class="font-medium text-[#ededed]">FORWARD HANDOFF · @${escapeHtml(fromRole)} → @${escapeHtml(toRole)}</span>
      </div>
      <p class="leading-5 text-[#a1a1a6]">${escapeHtml(reason)}</p>
    `;
  } else {
    card.className =
      "w-full rounded-lg border border-[#e5a93c]/35 bg-[#19191b] px-3 py-2 text-xs text-[#e5a93c]";
    card.innerHTML = `
      <div class="mb-1 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] tabular-nums">
        <span class="font-medium text-[#e5a93c]">REVISION LOOP · @${escapeHtml(fromRole)} → @${escapeHtml(toRole)}</span>
        <span class="rounded-md border border-[#e5a93c]/35 bg-[#141415] px-1.5 py-0.5 text-[#e5a93c]">Loop ${loopCount}/${maxLoops}</span>
      </div>
      <p class="leading-5 text-[#ededed]">${escapeHtml(reason)}</p>
      <div class="mt-2">
        <button type="button" data-open-issues class="font-mono text-[11px] text-[#ededed] underline hover:text-white">Open Issues</button>
      </div>
    `;
    card.querySelector("[data-open-issues]")?.addEventListener("click", () => {
      activeView = "issues";
      renderViewer();
    });
  }
  threadEl.appendChild(card);
  scrollThreadIfNearBottom(120);
}

function appendLoopEscalationCard(slug: string, current: number, max: number): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  clearThreadEmptyPlaceholder(threadEl);
  const card = document.createElement("div");
  card.setAttribute("role", "alert");
  card.className =
    "w-full rounded-lg border border-rose-500/45 bg-rose-950/30 px-3 py-2 text-xs text-rose-100";
  const canExtend = max < 10;
  const nextMax = Math.min(10, max + 3);
  const delta = nextMax - max;
  card.innerHTML = `
    <div class="mb-1 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] tabular-nums">
      <span class="font-semibold text-rose-200">Batas Loop Revisi (${current}/${max}) Tercapai</span>
    </div>
    <p class="leading-5 text-rose-100/90">Auto-handoff dihentikan sementara untuk eskalasi. Tinjau temuan di Issues, tambah kuota loop, atau reset kuota untuk melanjutkan.</p>
    <div class="mt-2 flex flex-wrap items-center gap-2">
      ${
        canExtend
          ? `<button type="button" data-extend-loops class="btn-primary h-7 rounded px-2 text-[11px] font-medium">Lanjutkan (+${delta} Loop)</button>`
          : ""
      }
      <button type="button" data-reset-loops class="btn-neutral h-7 rounded px-2 text-[11px] font-medium">Reset Kuota</button>
      <button type="button" data-open-issues class="btn-neutral h-7 rounded px-2 text-[11px] font-medium">Buka Issues</button>
    </div>
  `;
  const extendBtn = card.querySelector<HTMLButtonElement>("[data-extend-loops]");
  const resetBtn = card.querySelector<HTMLButtonElement>("[data-reset-loops]");
  extendBtn?.addEventListener("click", async () => {
    if (isRunningStage || extendBtn.disabled) return;
    extendBtn.disabled = true;
    if (resetBtn) resetBtn.disabled = true;
    try {
      const updated = await invoke<SquadBoard>("squad_update_session_settings", {
        slug,
        handoffMode: null,
        maxRevisionLoops: nextMax,
        resetLoopCount: false,
      });
      if (activeDetail && activeDetail.board.slug === updated.slug) {
        activeDetail.board = updated;
      }
      renderTopControls();
      renderStepper();
      showToast(`Kuota loop dinaikkan ke ${getMaxLoops(updated)}. Melanjutkan @${updated.activeStage}...`);
      await executeStage(updated.slug, updated.activeStage, null);
    } catch (err) {
      extendBtn.disabled = false;
      if (resetBtn) resetBtn.disabled = false;
      showToast(String(err), true);
    }
  });
  resetBtn?.addEventListener("click", async () => {
    if (isRunningStage || resetBtn.disabled) return;
    resetBtn.disabled = true;
    if (extendBtn) extendBtn.disabled = true;
    try {
      const updated = await invoke<SquadBoard>("squad_update_session_settings", {
        slug,
        handoffMode: null,
        maxRevisionLoops: null,
        resetLoopCount: true,
      });
      if (activeDetail && activeDetail.board.slug === updated.slug) {
        activeDetail.board = updated;
      }
      renderTopControls();
      renderStepper();
      showToast(`Kuota loop di-reset (0/${getMaxLoops(updated)}). Siap dilanjutkan.`);
    } catch (err) {
      resetBtn.disabled = false;
      if (extendBtn) extendBtn.disabled = false;
      showToast(String(err), true);
    }
  });
  card.querySelector("[data-open-issues]")?.addEventListener("click", () => {
    activeView = "issues";
    renderViewer();
  });
  threadEl.appendChild(card);
  threadEl.scrollTop = threadEl.scrollHeight;
}

function appendSystemNotice(kind: "error" | "warning" | "info", message: string): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  clearThreadEmptyPlaceholder(threadEl);
  const notice = document.createElement("div");
  const cls =
    kind === "error"
      ? "border-rose-500/40 bg-rose-950/35 text-rose-200"
      : kind === "warning"
        ? "border-amber-500/40 bg-amber-950/30 text-amber-200"
        : "border-slate-700 bg-slate-900/70 text-slate-300";
  notice.className = `w-full rounded-lg border px-3 py-2 text-xs leading-5 ${cls}`;
  if (kind === "error") {
    notice.setAttribute("role", "alert");
  }
  notice.textContent = message;
  threadEl.appendChild(notice);
  threadEl.scrollTop = threadEl.scrollHeight;
}

function hydrateChatThread(slug: string, decisionsMd: string): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  hydratedSlug = slug;
  activeStreamBubble = null;
  threadEl.innerHTML = "";

  const entries = parseDecisionsHistory(decisionsMd);
  if (entries.length === 0) {
    renderEmptyThread(true);
    return;
  }

  for (const item of entries) {
    const t = formatShortTime(item.timestamp);
    appendUserBubble(item.role, item.question, t);
    createRoleBubble(item.role, "Clarification", item.answer, false, t);
    if (item.handoffNote) {
      appendSystemNotice("warning", `Auto-Handoff: ${item.handoffNote}`);
    }
  }
  threadEl.scrollTop = threadEl.scrollHeight;
}

function syncAskRole(role: SquadRole): void {
  const roleEl = document.getElementById("squad-ask-role") as HTMLSelectElement | null;
  const inputEl = document.getElementById("squad-ask-input") as HTMLInputElement | null;
  if (roleEl && roleEl.value !== role) {
    roleEl.value = role;
  }
  if (inputEl) {
    inputEl.placeholder = `Tanya @${role}... (ketik @ untuk tag role atau file/folder)`;
  }
}

function renderTopControls(): void {
  const modeGroup = document.getElementById("squad-handoff-mode");
  const loopControl = document.getElementById("squad-loop-control");
  const loopLabel = document.getElementById("squad-loop-label");
  const maxSelect = document.getElementById("squad-max-loops-select") as HTMLSelectElement | null;

  if (!activeDetail) {
    modeGroup?.classList.add("hidden");
    loopControl?.classList.add("hidden");
    return;
  }

  const board = activeDetail.board;
  const mode = getHandoffMode(board);
  const maxLoops = getMaxLoops(board);
  const currentLoops = board.autoLoopCount ?? 0;
  const atLimit = currentLoops >= maxLoops;

  modeGroup?.classList.remove("hidden");
  document.querySelectorAll<HTMLButtonElement>(".squad-mode-btn").forEach((btn) => {
    const active = btn.dataset.mode === mode;
    btn.setAttribute("aria-checked", String(active));
    btn.disabled = isRunningStage;
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("text-slate-400", !active);
    btn.classList.toggle("hover:text-slate-100", !active);
  });

  if (loopControl && loopLabel) {
    loopControl.classList.remove("hidden");
    loopLabel.textContent = atLimit
      ? `Loop ${currentLoops}/${maxLoops} · Limit`
      : `Loop ${currentLoops}/${maxLoops}`;
    loopControl.className = `inline-flex h-7 items-center gap-1 rounded border px-2 font-mono text-[11px] tabular-nums ${
      atLimit
        ? "border-rose-500/45 bg-rose-950/35 text-rose-200"
        : currentLoops > 0
          ? "border-amber-500/45 bg-amber-950/30 text-amber-200"
          : "border-slate-700 bg-slate-950 text-slate-300"
    }`;
  }
  if (maxSelect) {
    maxSelect.value = String(maxLoops);
    maxSelect.disabled = isRunningStage;
  }
}

function setBusyUi(busy: boolean, liveRole?: SquadRole): void {
  isRunningStage = busy;
  const runBtn = document.getElementById("squad-run-stage-btn") as HTMLButtonElement | null;
  const approveBtn = document.getElementById("squad-approve-stage-btn") as HTMLButtonElement | null;
  const stopBtn = document.getElementById("squad-stop-btn");
  const askBtn = document.getElementById("squad-ask-btn") as HTMLButtonElement | null;
  const askInput = document.getElementById("squad-ask-input") as HTMLInputElement | null;
  const askRole = document.getElementById("squad-ask-role") as HTMLSelectElement | null;
  const sessionSel = document.getElementById("squad-session-select") as HTMLSelectElement | null;
  const statusEl = document.getElementById("squad-stream-status");

  const disabled = busy || !activeDetail;
  if (runBtn) runBtn.disabled = disabled;
  if (approveBtn) approveBtn.disabled = disabled;
  if (askBtn) {
    askBtn.disabled = disabled;
    askBtn.textContent = busy ? "Running..." : "Tanya";
  }
  if (askInput) askInput.disabled = disabled;
  if (askRole) askRole.disabled = disabled;
  if (sessionSel) sessionSel.disabled = busy;
  stopBtn?.classList.toggle("hidden", !busy);
  if (statusEl) {
    const modeTag = getHandoffMode(activeDetail?.board) === "auto" ? "Auto" : "Gate";
    const targetRole = liveRole ?? selectedRole;
    if (busy) {
      const meta = `${formatEffectiveAiTag(targetRole)} · ${modeTag}`;
      statusEl.innerHTML = `<span class="inline-flex items-center gap-1.5 text-slate-100">${LOADING_SPINNER_HTML}<span>Running @${escapeHtml(targetRole)} · ${escapeHtml(meta)}</span></span>`;
      statusEl.className = "shrink-0 font-mono text-[11px]";
    } else {
      statusEl.textContent = "Idle";
      statusEl.className = "shrink-0 font-mono text-[11px] text-slate-400";
    }
  }
  renderTopControls();
  renderRoleAiConfig();
  renderSessionFigcraftConfig();
  renderCanvasView();
}

function refocusAskInputIfSafe(): void {
  const panel = document.getElementById("panel-squad");
  const studioModal = document.getElementById("studio-modal");
  const inputEl = document.getElementById("squad-ask-input") as HTMLInputElement | null;
  if (!panel || panel.classList.contains("hidden")) return;
  if (studioModal && studioModal.style.display !== "none") return;
  if (inputEl && !inputEl.disabled) {
    inputEl.focus();
  }
}

function renderSkillsDrawer(): void {
  const listEl = document.getElementById("squad-skills-list");
  const countEl = document.getElementById("squad-skills-count");
  if (!listEl || !countEl) return;

  const configuredSlots = SQUAD_ROLES.reduce(
    (total, role) => total + listRoleSkills(role).length,
    0
  );
  const loadedSlots = SQUAD_ROLES.reduce(
    (total, role) =>
      total + listRoleSkills(role).filter((state) => Boolean(state.skill)).length,
    0
  );
  countEl.textContent =
    configuredSlots > 0
      ? `${discoveredSkills.length} detected · ${loadedSlots}/${configuredSlots} active slots`
      : `${discoveredSkills.length} detected`;
  if (discoveredSkills.length === 0) {
    listEl.innerHTML =
      '<span class="text-[10px] text-slate-400">No SKILL.md found in .commandcode/skills, .agents/skills, ~/.commandcode/skills, or ~/.gemini/config/skills; Squad falls back to built-in senior standards.</span>';
    return;
  }

  listEl.innerHTML = discoveredSkills
    .map((s) => {
      const skillKey = s.name.trim().toLowerCase();
      const usedByRoles = SQUAD_ROLES.filter((role) =>
        listRoleSkills(role).some(
          (state) => state.name.trim().toLowerCase() === skillKey
        )
      );
      const roleNote =
        usedByRoles.length > 0
          ? `<span class="text-slate-500"> · used by ${usedByRoles.map((r) => `@${r}`).join(", ")}</span>`
          : "";
      return `<span title="${escapeHtml(s.description || s.path)}" class="rounded-full border border-slate-700 bg-slate-900 px-2 py-0.5 font-mono text-[10px] text-cyan-200">${escapeHtml(s.name)} <span class="text-slate-500">(${escapeHtml(s.source)})</span>${roleNote}</span>`;
    })
    .join("");
}

function renderSessionSelector(): void {
  const sel = document.getElementById("squad-session-select") as HTMLSelectElement | null;
  if (!sel) return;
  const currentSlug = activeDetail?.board.slug ?? "";
  sel.innerHTML = "";
  if (sessions.length === 0) {
    const opt = document.createElement("option");
    opt.value = "";
    opt.textContent = "No Squad sessions yet...";
    sel.appendChild(opt);
    return;
  }
  for (const s of sessions) {
    const opt = document.createElement("option");
    opt.value = s.slug;
    opt.textContent = `${s.title} (${s.slug})`;
    sel.appendChild(opt);
  }
  if (currentSlug && sessions.some((s) => s.slug === currentSlug)) {
    sel.value = currentSlug;
  }
}

function renderStepper(): void {
  const container = document.getElementById("squad-stepper");
  renderTopControls();
  if (!container) return;

  if (!activeDetail) {
    container.innerHTML = "";
    return;
  }

  const board = activeDetail.board;
  container.innerHTML = "";
  for (const stage of board.stages) {
    const badge = STATUS_BADGE[stage.status] ?? STATUS_BADGE.pending;
    const isSelected = stage.role === selectedRole;
    const isCurrent = stage.role === board.activeStage;
    const isSkipped = stage.status === "skipped";
    const btn = document.createElement("button");
    btn.type = "button";
    const effTag = formatEffectiveAiTag(stage.role);
    const verdictSuffix = stage.verdict ? ` · ${stage.verdict}` : "";
    const statusText = `${badge.label}${verdictSuffix}`;
    btn.title = `${ROLE_LABELS[stage.role]} · ${statusText} · ${effTag}`;
    btn.setAttribute("aria-label", `${ROLE_LABELS[stage.role]}, ${statusText}, ${effTag}`);
    btn.setAttribute("aria-pressed", String(isSelected));
    if (isCurrent) {
      btn.setAttribute("aria-current", "step");
    }
    btn.className = `flex h-9 items-center justify-between gap-2 rounded-lg border px-3 text-left transition-colors duration-150 ${
      isSelected
        ? "border-[var(--studio-primary-border)] bg-[#232325]"
        : isCurrent
          ? "border-white/15 bg-[#19191b] hover:bg-[#232325]"
          : "border-white/[0.08] bg-[#141415] hover:border-white/15 hover:bg-[#19191b]"
    }`;
    const labelColor = isSkipped ? "text-[#85858b]" : "text-[#ededed]";
    btn.innerHTML = `
      <span class="truncate text-xs font-medium ${labelColor}">${escapeHtml(ROLE_LABELS[stage.role])}</span>
      <span class="inline-flex shrink-0 items-center justify-center" title="${escapeHtml(statusText)}">${badge.icon}</span>
    `;
    btn.addEventListener("click", () => {
      selectedRole = stage.role;
      syncAskRole(stage.role);
      renderStepper();
      renderViewer();
    });
    container.appendChild(btn);
  }
}

function announceCanvasStatus(message: string): void {
  const el = document.getElementById("squad-canvas-status-live");
  if (el) el.textContent = message;
}

function getActiveStudioTheme(): string {
  return document.documentElement.dataset.theme ?? "";
}

function applyCanvasViewportUi(): void {
  const spec = CANVAS_VIEWPORTS[canvasViewport];
  const readoutEl = document.getElementById("squad-canvas-width-readout");
  const shellEl = document.getElementById("squad-canvas-frame-shell");
  const stageEl = document.getElementById("squad-canvas-stage");

  if (readoutEl) readoutEl.textContent = spec.readout;
  if (shellEl) {
    shellEl.style.width = spec.width;
    shellEl.style.maxWidth = "100%";
  }
  if (stageEl) {
    stageEl.classList.toggle("p-3", canvasViewport !== "desktop");
    stageEl.classList.toggle("p-2", canvasViewport === "desktop");
  }
  document.querySelectorAll<HTMLButtonElement>(".squad-canvas-viewport-btn").forEach((btn) => {
    const active = btn.dataset.viewport === canvasViewport;
    btn.setAttribute("aria-checked", String(active));
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("text-slate-400", !active);
    btn.classList.toggle("hover:text-slate-100", !active);
  });
}

function renderSlopControls(warnings: SlopWarning[], hasPreview: boolean): void {
  const badgeBtn = document.getElementById("squad-slop-badge-btn") as HTMLButtonElement | null;
  const drawerEl = document.getElementById("squad-slop-drawer");

  if (!badgeBtn || !drawerEl) return;
  if (!hasPreview) {
    badgeBtn.classList.add("hidden");
    drawerEl.classList.add("hidden");
    slopDrawerOpen = false;
    badgeBtn.setAttribute("aria-expanded", "false");
    return;
  }

  badgeBtn.classList.remove("hidden");
  if (warnings.length === 0) {
    slopDrawerOpen = false;
    badgeBtn.disabled = true;
    badgeBtn.setAttribute("aria-expanded", "false");
    badgeBtn.className =
      "h-7 rounded-lg border border-white/[0.08] bg-[#19191b] px-2.5 text-[11px] font-medium text-[#4cc38a]";
    badgeBtn.textContent = "Anti-Slop: Passed";
    drawerEl.classList.add("hidden");
    drawerEl.innerHTML = "";
    return;
  }

  badgeBtn.disabled = false;
  badgeBtn.setAttribute("aria-expanded", String(slopDrawerOpen));
  badgeBtn.className =
    "h-7 rounded-lg border border-white/[0.08] bg-[#19191b] px-2.5 text-[11px] font-medium text-[#e5a93c] transition-colors duration-150 hover:bg-[#232325]";
  badgeBtn.textContent = `Anti-Slop: ${warnings.length} warning${warnings.length === 1 ? "" : "s"}`;

  drawerEl.classList.toggle("hidden", !slopDrawerOpen);
  drawerEl.innerHTML = `
    <div class="flex items-center justify-between gap-2 text-[#a1a1a6]">
      <span class="font-medium text-[#ededed]">Anti-AI-Slop Check (Advisory)</span>
      <span class="text-[10px] text-[#85858b]">Does not block approval if intentional</span>
    </div>
    <ul class="space-y-1">
      ${warnings
        .map(
          (w) => `<li class="flex flex-wrap items-center gap-2 rounded-lg border border-white/[0.08] bg-[#141415] px-2 py-1">
            <span class="font-mono text-[10px] text-[#e5a93c]">${escapeHtml(w.rule)}</span>
            <span class="text-[#ededed]">${escapeHtml(w.label)}</span>
            <span class="font-mono text-[10px] text-[#85858b]">${escapeHtml(w.snippet)}</span>
          </li>`
        )
        .join("")}
    </ul>
  `;
}

function renderCanvasView(forceReloadIframe = false): void {
  const toolbarEl = document.getElementById("squad-canvas-toolbar");
  const stageEl = document.getElementById("squad-canvas-stage");
  const stateEl = document.getElementById("squad-canvas-state");
  const shellEl = document.getElementById("squad-canvas-frame-shell");
  const iframeEl = document.getElementById("squad-canvas-iframe") as HTMLIFrameElement | null;
  const fcShellEl = document.getElementById("squad-canvas-figcraft-shell");
  const fcIframeEl = document.getElementById(
    "squad-canvas-figcraft-iframe"
  ) as HTMLIFrameElement | null;
  const loopbackShellEl = document.getElementById("squad-canvas-loopback-shell");
  const loopbackIframeEl = document.getElementById(
    "squad-canvas-loopback-iframe"
  ) as HTMLIFrameElement | null;
  const loopbackSourceBtn = document.getElementById("squad-canvas-source-loopback-btn");
  const loopbackBarEl = document.getElementById("squad-figcraft-loopback-bar");
  const loopbackInputEl = document.getElementById(
    "squad-figcraft-live-url-input"
  ) as HTMLInputElement | null;
  const sourceGroupEl = document.getElementById("squad-canvas-source-group");
  const vpGroupEl = document.getElementById("squad-canvas-viewport-group");
  const widthReadoutEl = document.getElementById("squad-canvas-width-readout");
  const fcOpenBtn = document.getElementById("squad-figcraft-open-btn");
  const fallbackBannerEl = document.getElementById("squad-canvas-fallback-banner");
  const footerEl = document.getElementById("squad-canvas-artifact-footer");
  const modeBadgeEl = document.getElementById("squad-canvas-mode-badge");
  const openBtn = document.getElementById("squad-open-editor-btn") as HTMLButtonElement | null;

  const previewHtml = activeDetail?.artifacts["02_design_preview.html"] ?? "";
  const hasPreview = Boolean(previewHtml.trim());
  const fcMeta = activeDetail?.figcraft ?? null;
  const fcPreviewContent = fcMeta?.previewFile
    ? activeDetail?.artifacts[fcMeta.previewFile] ?? ""
    : "";
  const hasFigcraftPreview = Boolean(fcPreviewContent);
  const rawLoopbackUrl = activeDetail?.board.figcraftLiveUrl?.trim() ?? "";
  const loopbackCheck = rawLoopbackUrl
    ? validateFigcraftLoopbackUrl(rawLoopbackUrl, window.location.origin)
    : { valid: false, url: "" };
  const validLoopbackUrl = loopbackCheck.valid && loopbackCheck.url ? loopbackCheck.url : "";
  const hasLoopbackUrl = Boolean(validLoopbackUrl);
  const warnings = hasPreview ? analyzeAntiSlop(previewHtml, getActiveStudioTheme()) : [];

  // Always keep tab indicator dot synced even when on another tab
  const tabDot = document.getElementById("squad-canvas-tab-dot");
  tabDot?.classList.toggle("hidden", !hasPreview || warnings.length === 0);

  if (activeView !== "canvas") {
    toolbarEl?.classList.add("hidden");
    toolbarEl?.classList.remove("flex");
    stageEl?.classList.add("hidden");
    loopbackBarEl?.classList.add("hidden");
    loopbackBarEl?.classList.remove("flex");
    fallbackBannerEl?.classList.add("hidden");
    document.getElementById("squad-canvas-sync-banner")?.classList.add("hidden");
    footerEl?.classList.add("hidden");
    document.getElementById("squad-slop-drawer")?.classList.add("hidden");
    void syncFigcraftWatcherState();
    return;
  }

  toolbarEl?.classList.remove("hidden");
  toolbarEl?.classList.add("flex");
  stageEl?.classList.remove("hidden");
  if (openBtn) openBtn.disabled = !hasPreview && !hasFigcraftPreview;

  if (loopbackBarEl) {
    const showLoopbackBar =
      Boolean(activeDetail) &&
      (activeDetail?.board.uiUxEngine !== "local_canvas" ||
        Boolean(fcMeta?.hasDesignFile) ||
        hasLoopbackUrl);
    loopbackBarEl.classList.toggle("hidden", !showLoopbackBar);
    loopbackBarEl.classList.toggle("flex", showLoopbackBar);
  }
  if (loopbackInputEl && document.activeElement !== loopbackInputEl) {
    loopbackInputEl.value = rawLoopbackUrl;
  }
  loopbackSourceBtn?.classList.toggle("hidden", !hasLoopbackUrl);

  const activeSlug = activeDetail?.board.slug ?? null;
  if (activeSlug && canvasSourceSlug !== activeSlug) {
    canvasSourceSlug = activeSlug;
    const preferFigcraft =
      hasFigcraftPreview &&
      (activeDetail?.board.uiUxEngine === "figcraft" ||
        (activeDetail?.board.uiUxExecMode ?? "").startsWith("figcraft:"));
    if (preferFigcraft) {
      canvasSource = "figcraft";
    } else if (hasPreview) {
      canvasSource = "html";
    } else if (hasFigcraftPreview) {
      canvasSource = "figcraft";
    } else if (hasLoopbackUrl) {
      canvasSource = "loopback";
    } else {
      canvasSource = "html";
    }
  }

  if (canvasSource === "loopback" && !hasLoopbackUrl) {
    canvasSource = hasFigcraftPreview ? "figcraft" : "html";
  } else if (canvasSource === "figcraft" && !hasFigcraftPreview) {
    canvasSource = hasLoopbackUrl ? "loopback" : "html";
  } else if (canvasSource === "html" && !hasPreview && hasFigcraftPreview) {
    canvasSource = "figcraft";
  }

  const showSourceGroup = hasFigcraftPreview || hasLoopbackUrl;
  sourceGroupEl?.classList.toggle("hidden", !showSourceGroup);
  sourceGroupEl?.classList.toggle("inline-flex", showSourceGroup);
  document.querySelectorAll<HTMLButtonElement>(".squad-canvas-source-btn").forEach((btn) => {
    const active = btn.dataset.source === canvasSource;
    btn.setAttribute("aria-checked", String(active));
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("text-slate-400", !active);
    btn.classList.toggle("hover:text-slate-100", !active);
  });

  const showViewportControls = canvasSource === "html";
  vpGroupEl?.classList.toggle("hidden", !showViewportControls);
  widthReadoutEl?.classList.toggle("hidden", !showViewportControls);
  if (showViewportControls) {
    applyCanvasViewportUi();
  }

  fcOpenBtn?.classList.toggle("hidden", !fcMeta?.hasDesignFile);
  renderFigcraftLiveControls();
  void syncFigcraftWatcherState();

  const uiStage = activeDetail?.board.stages.find((s) => s.role === "ui_ux");
  const effUi = resolveEffectiveProfile("ui_ux", activeDetail?.board.roleAi, globalAiConfig);
  const badge = formatCanvasModeBadge(
    activeDetail?.board.uiUxExecMode,
    effUi.provider,
    activeDetail?.board.uiUxFallbackReason
  );
  if (modeBadgeEl) {
    modeBadgeEl.textContent = badge.label;
    modeBadgeEl.title = badge.title;
    modeBadgeEl.className = badge.isFigcraft
      ? "rounded border border-emerald-500/45 bg-emerald-950/30 px-2 py-0.5 font-mono text-[10px] text-emerald-200"
      : badge.isMcp
        ? "rounded border border-[var(--studio-primary-border)] bg-slate-900 px-2 py-0.5 font-mono text-[10px] text-slate-100"
        : "rounded border border-slate-700 bg-slate-900 px-2 py-0.5 font-mono text-[10px] text-slate-300";
  }

  if (fallbackBannerEl) {
    const fallbackReason = activeDetail?.board.uiUxFallbackReason?.trim();
    const showFallback =
      activeDetail?.board.uiUxExecMode === "local_canvas_fallback" && Boolean(fallbackReason);
    const oversizedMsg = fcMeta?.previewOversized
      ? `Pratinjau ${fcMeta.previewFile ?? "FigCraft"} melebihi batas ukuran aman WebView; gunakan tombol Buka .figcraft.`
      : "";
    const bannerText = showFallback
      ? `Fallback ke Local Canvas: ${fallbackReason}`
      : oversizedMsg;
    fallbackBannerEl.textContent = bannerText;
    fallbackBannerEl.classList.toggle("hidden", !bannerText);
  }

  if (footerEl) {
    const pills: string[] = [];
    if (fcMeta?.hasDesignFile) pills.push("02_design.figcraft");
    if (fcMeta?.previewFile) pills.push(fcMeta.previewFile);
    if (hasPreview) pills.push("02_design_preview.html");
    if (pills.length > 0 && activeDetail) {
      const handoffNote = fcMeta?.summaryReady
        ? "Ringkasan FigCraft siap untuk handoff Architect/Engineer"
        : "Handoff Local Canvas aktif";
      footerEl.innerHTML = `<div class="flex flex-wrap items-center gap-1.5">${pills
        .map(
          (p) =>
            `<span class="rounded border border-slate-800 bg-slate-950 px-1.5 py-0.5 text-slate-300">${escapeHtml(p)}</span>`
        )
        .join("")}</div><span>${escapeHtml(handoffNote)}</span>`;
      footerEl.classList.remove("hidden");
      footerEl.classList.add("flex");
    } else {
      footerEl.classList.add("hidden");
      footerEl.classList.remove("flex");
    }
  }

  renderSlopControls(warnings, hasPreview);

  if (!stateEl || !shellEl || !iframeEl) return;

  if (!activeDetail) {
    shellEl.classList.add("hidden");
    fcShellEl?.classList.add("hidden");
    loopbackShellEl?.classList.add("hidden");
    stateEl.classList.remove("hidden");
    lastRenderedCanvasSlug = null;
    lastRenderedCanvasHtml = null;
    lastRenderedFigcraftSlug = null;
    lastRenderedFigcraftContent = null;
    lastRenderedLoopbackUrl = null;
    stateEl.innerHTML = `
      <div class="max-w-sm space-y-1 text-center">
        <p class="text-xs font-medium text-[#ededed]">No active Squad session</p>
        <p class="text-xs text-[#85858b]">Create or select a Senior Squad session to preview designs in Canvas.</p>
      </div>`;
    return;
  }

  if (uiStage?.status === "running" && !hasPreview && !hasFigcraftPreview && !hasLoopbackUrl) {
    shellEl.classList.add("hidden");
    fcShellEl?.classList.add("hidden");
    loopbackShellEl?.classList.add("hidden");
    stateEl.classList.remove("hidden");
    stateEl.innerHTML = `
      <div class="w-full max-w-md space-y-3 rounded-lg border border-white/[0.08] bg-[#141415] p-4">
        <div class="h-3 w-40 rounded bg-[#232325]"></div>
        <div class="h-24 w-full rounded border border-white/[0.08] bg-[#0f0f10]"></div>
        <p class="font-mono text-[11px] text-[#85858b]">Generating UI/UX specification and prototype...</p>
      </div>`;
    return;
  }

  if (!hasPreview && !hasFigcraftPreview && !hasLoopbackUrl) {
    shellEl.classList.add("hidden");
    fcShellEl?.classList.add("hidden");
    loopbackShellEl?.classList.add("hidden");
    stateEl.classList.remove("hidden");
    lastRenderedCanvasSlug = null;
    lastRenderedCanvasHtml = null;
    lastRenderedFigcraftSlug = null;
    lastRenderedFigcraftContent = null;
    lastRenderedLoopbackUrl = null;
    if (uiStage?.status === "skipped") {
      stateEl.innerHTML = `
        <div class="max-w-sm space-y-1 rounded-lg border border-white/[0.08] bg-[#141415] p-5 text-center">
          <p class="text-xs font-medium text-[#ededed]">UI/UX stage skipped for this session</p>
          <p class="text-xs text-[#85858b]">This session preset does not include the UI/UX design stage.</p>
        </div>`;
      return;
    }
    stateEl.innerHTML = `
      <div class="max-w-sm space-y-3 rounded-lg border border-white/[0.08] bg-[#141415] p-5 text-center">
        <div class="space-y-1">
          <p class="text-xs font-medium text-[#ededed]">Design preview not available yet</p>
          <p class="text-xs text-[#85858b]">Run stage 2. UI/UX to generate <span class="font-mono text-[#ededed]">02_design_spec.md</span> and <span class="font-mono text-[#ededed]">02_design_preview.html</span> (plus <span class="font-mono text-[#ededed]">02_design.figcraft</span> when FigCraft is available).</p>
        </div>
        <button type="button" data-canvas-run-uiux class="btn-primary h-7 rounded-lg px-3 text-[11px] font-medium" ${isRunningStage ? "disabled" : ""}>
          Run 2. UI/UX
        </button>
      </div>`;
    stateEl.querySelector("[data-canvas-run-uiux]")?.addEventListener("click", () => {
      if (!activeDetail || isRunningStage) return;
      selectedRole = "ui_ux";
      syncAskRole("ui_ux");
      renderStepper();
      void executeStage(activeDetail.board.slug, "ui_ux", null);
    });
    return;
  }

  stateEl.classList.add("hidden");
  if (canvasSource === "loopback" && hasLoopbackUrl && loopbackShellEl && loopbackIframeEl) {
    shellEl.classList.add("hidden");
    fcShellEl?.classList.add("hidden");
    loopbackShellEl.classList.remove("hidden");
    if (forceReloadIframe || lastRenderedLoopbackUrl !== validLoopbackUrl) {
      loopbackIframeEl.src = validLoopbackUrl;
      lastRenderedLoopbackUrl = validLoopbackUrl;
    }
    return;
  }

  loopbackShellEl?.classList.add("hidden");
  if (canvasSource === "figcraft" && hasFigcraftPreview && fcShellEl && fcIframeEl) {
    shellEl.classList.add("hidden");
    fcShellEl.classList.remove("hidden");
    if (
      forceReloadIframe ||
      lastRenderedFigcraftSlug !== activeDetail.board.slug ||
      lastRenderedFigcraftContent !== fcPreviewContent
    ) {
      fcIframeEl.srcdoc = prepareSandboxedFigcraftDoc(fcPreviewContent, fcMeta?.previewMime);
      lastRenderedFigcraftSlug = activeDetail.board.slug;
      lastRenderedFigcraftContent = fcPreviewContent;
    }
    return;
  }

  fcShellEl?.classList.add("hidden");
  shellEl.classList.remove("hidden");
  if (
    forceReloadIframe ||
    lastRenderedCanvasSlug !== activeDetail.board.slug ||
    lastRenderedCanvasHtml !== previewHtml
  ) {
    iframeEl.srcdoc = prepareSandboxedCanvasHtml(previewHtml);
    lastRenderedCanvasSlug = activeDetail.board.slug;
    lastRenderedCanvasHtml = previewHtml;
  }
}

function renderViewer(): void {
  const body = document.getElementById("squad-viewer-body");
  const roleLabel = document.getElementById("squad-active-role-label");
  const openBtn = document.getElementById("squad-open-editor-btn") as HTMLButtonElement | null;
  const runBtn = document.getElementById("squad-run-stage-btn") as HTMLButtonElement | null;
  const approveBtn = document.getElementById("squad-approve-stage-btn") as HTMLButtonElement | null;

  const openIssueCount = activeDetail
    ? activeDetail.issues.filter((i) => i.status === "open").length
    : 0;

  document.querySelectorAll<HTMLButtonElement>(".squad-view-btn").forEach((btn) => {
    const active = btn.dataset.squadView === activeView;
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("btn-neutral", !active);
    btn.setAttribute("aria-selected", String(active));
    if (btn.dataset.squadView === "issues") {
      btn.textContent = openIssueCount > 0 ? `Issues (${openIssueCount})` : "Issues";
    }
  });

  const instrEl = document.getElementById("squad-stage-instruction") as HTMLInputElement | null;
  if (instrEl) {
    instrEl.placeholder =
      selectedRole === "ui_ux"
        ? "Optional design notes or Figma/FigCraft instructions before running UI/UX"
        : "Optional instructions before running this role";
  }

  body?.classList.toggle("hidden", activeView === "canvas");
  renderCanvasView();
  if (activeView === "canvas") {
    if (!activeDetail) {
      if (runBtn) runBtn.disabled = true;
      if (approveBtn) approveBtn.disabled = true;
      return;
    }
  }

  if (!body) return;
  if (!activeDetail) {
    body.innerHTML =
      '<p class="text-[#85858b]">Create or select a Senior Squad session to start PM → UI/UX → Architect → Engineer → Reviewer → QA.</p>';
    if (openBtn) openBtn.disabled = true;
    if (runBtn) runBtn.disabled = true;
    if (approveBtn) approveBtn.disabled = true;
    return;
  }

  const board = activeDetail.board;
  const stage = board.stages.find((s) => s.role === selectedRole);
  const mode = getHandoffMode(board);
  const roleSkillStates = listRoleSkills(selectedRole);
  const loadedRoleSkills = roleSkillStates.filter((state) => Boolean(state.skill)).length;
  if (roleLabel) {
    const skillNote =
      roleSkillStates.length === 0
        ? ""
        : loadedRoleSkills === roleSkillStates.length
          ? ` · ${loadedRoleSkills} skill${loadedRoleSkills === 1 ? "" : "s"}`
          : ` · ${loadedRoleSkills}/${roleSkillStates.length} skills`;
    roleLabel.textContent = `${ROLE_LABELS[selectedRole]}${skillNote}`;
  }
  if (runBtn) {
    const isRerun = stage?.status === "approved";
    runBtn.disabled = isRunningStage || stage?.status === "skipped";
    runBtn.textContent = isRerun
      ? `Re-run ${ROLE_LABELS[selectedRole]}`
      : `Run ${ROLE_LABELS[selectedRole]}`;
    runBtn.title = isRerun
      ? "Re-running resets downstream stages to Pending"
      : "";
  }
  if (approveBtn) {
    const hasNextStage = board.stages.some(
      (s) =>
        s.role !== selectedRole &&
        s.status !== "skipped" &&
        s.status !== "approved"
    );
    approveBtn.textContent = hasNextStage ? "Approve & Continue" : "Approve & Finish";
    approveBtn.disabled =
      isRunningStage ||
      stage?.status === "skipped" ||
      stage?.status === "approved" ||
      (mode === "auto" && stage?.status !== "waiting_approval");
  }

  if (activeView === "canvas") {
    return;
  }

  if (activeView === "decisions") {
    if (openBtn) openBtn.disabled = false;
    const raw = activeDetail.decisions.trim();
    body.innerHTML = raw
      ? renderMarkdownToHtml(raw)
      : '<p class="text-[#85858b]">No cross-role discussion entries in decisions.md yet.</p>';
    return;
  }

  if (activeView === "issues") {
    if (openBtn) openBtn.disabled = false;
    if (activeDetail.issues.length === 0) {
      body.innerHTML =
        '<p class="text-[#85858b]">No review findings or QA issues recorded.</p>';
      return;
    }
    body.innerHTML = renderMarkdownToHtml(
      formatIssuesAsMarkdown(board.title, activeDetail.issues)
    );
    return;
  }

  // Artifact view
  const artifactFile = stage?.artifactFile ?? "01_prd.md";
  const content = activeDetail.artifacts[artifactFile];
  if (openBtn) openBtn.disabled = !content;

  if (!content) {
    body.innerHTML = `
      <div class="space-y-2 rounded-lg border border-white/[0.08] bg-[#19191b] p-3">
        <p class="font-medium text-[#ededed]">${escapeHtml(ROLE_LABELS[selectedRole])} (${escapeHtml(artifactFile)})</p>
        <p class="text-[#a1a1a6]">Artifact not created yet. Click <b>Run ${escapeHtml(ROLE_LABELS[selectedRole])}</b> to generate output for this role.</p>
        <p class="text-[11px] text-[#85858b]"><b>Brief:</b> ${escapeHtml(activeDetail.board.brief)}</p>
      </div>`;
    return;
  }

  body.innerHTML = renderMarkdownToHtml(content);
}

async function openSessionBySlug(
  slug: string,
  opts: { preserveThread?: boolean } = {}
): Promise<void> {
  if (!slug) {
    activeDetail = null;
    hydratedSlug = null;
    canvasSourceSlug = null;
    figcraftLiveStatus = "stopped";
    figcraftLiveUpdatedAtMs = 0;
    figcraftLiveError = "";
    figcraftLivePaused = false;
    void stopFigcraftWatch();
    renderStepper();
    renderViewer();
    renderSessionFigcraftConfig();
    renderEmptyThread(false);
    setBusyUi(false);
    return;
  }
  try {
    const detail = await invoke<SquadSessionDetail>("squad_get_session", { slug });
    const slugChanged = hydratedSlug !== detail.board.slug;
    if (slugChanged) {
      canvasSourceSlug = null;
      figcraftLiveStatus = "stopped";
      figcraftLiveUpdatedAtMs = 0;
      figcraftLiveError = "";
      figcraftLivePaused = false;
      void stopFigcraftWatch();
    }
    activeDetail = detail;
    selectedRole = detail.board.activeStage;
    syncAskRole(selectedRole);
    renderSessionSelector();
    renderStepper();
    renderViewer();
    renderRoleAiConfig();
    renderSessionFigcraftConfig();
    if (!opts.preserveThread || slugChanged) {
      hydrateChatThread(detail.board.slug, detail.decisions);
    }
    setBusyUi(isRunningStage);
  } catch (err) {
    showToast(`Gagal memuat sesi Squad: ${String(err)}`, true);
  }
}

export async function loadSquadData(): Promise<void> {
  try {
    const [list, skills] = await Promise.all([
      invoke<SquadBoard[]>("squad_list_sessions"),
      invoke<SquadSkillInfo[]>("squad_list_skills"),
      ensureGlobalAiConfig(true),
    ]);
    sessions = list;
    discoveredSkills = skills;
    renderSkillsDrawer();
    renderRoleAiConfig();
    renderSessionSelector();

    const firstSession = sessions[0];
    if (activeDetail && sessions.some((s) => s.slug === activeDetail!.board.slug)) {
      await openSessionBySlug(activeDetail.board.slug, { preserveThread: isRunningStage });
    } else if (firstSession) {
      await openSessionBySlug(firstSession.slug);
    } else {
      activeDetail = null;
      hydratedSlug = null;
      renderStepper();
      renderViewer();
      renderEmptyThread(false);
      setBusyUi(false);
    }
  } catch (err) {
    showToast(`Gagal memuat Senior Squad: ${String(err)}`, true);
  }
}

async function executeStage(
  slug: string,
  role: SquadRole,
  instruction: string | null
): Promise<void> {
  if (isRunningStage) return;
  setBusyUi(true, role);
  ensureRoleStreamBubble(slug, role, "stage");

  try {
    const result = await invoke<SquadStageResult>("squad_run_stage", {
      slug,
      role,
      instruction,
    });
    finalizeActiveStreamBubble();
    const maxLoops = getMaxLoops(result.board);
    const allDone = result.board.stages.every(
      (s) => s.status === "approved" || s.status === "skipped"
    );

    if (result.loopLimitReached) {
      appendLoopEscalationCard(slug, result.board.autoLoopCount, maxLoops);
      showToast(
        `Batas loop revisi (${result.board.autoLoopCount}/${maxLoops}) tercapai.`,
        true
      );
    } else if (allDone) {
      appendSystemNotice(
        "info",
        "Pipeline Senior Squad selesai — semua tahap terverifikasi."
      );
      showToast("Pipeline Senior Squad selesai!");
    } else if (result.handoff) {
      const h = result.handoff;
      const msg = h.isRevision
        ? `Loop Revisi @${h.fromRole} → @${h.toRole} selesai (Loop ${h.loopCount}/${h.maxLoops ?? maxLoops}).`
        : `Handoff Maju @${h.fromRole} → @${h.toRole} selesai.`;
      showToast(msg);
    } else {
      showToast(
        `${ROLE_LABELS[result.role]} selesai${result.verdict ? ` (${result.verdict})` : ""}.`
      );
    }
    await openSessionBySlug(slug, { preserveThread: true });
    if (
      role === "ui_ux" ||
      role === "engineer" ||
      role === "qa" ||
      result.role === "ui_ux" ||
      result.role === "engineer" ||
      result.role === "qa" ||
      result.handoff
    ) {
      await refreshWorkspace();
      await reloadOpenTabsFromDisk();
    }
  } catch (err) {
    finalizeActiveStreamBubble("Gagal");
    appendSystemNotice("error", String(err));
    showToast(String(err), true);
  } finally {
    finalizeActiveStreamBubble();
    setBusyUi(false);
  }
}

export async function setupSquadEvents(): Promise<void> {
  document.getElementById("squad-new-toggle-btn")?.addEventListener("click", () => {
    const form = document.getElementById("squad-create-form");
    const isNowHidden = form?.classList.toggle("hidden") ?? true;
    if (!isNowHidden) {
      void checkFigcraftStatus();
    }
  });

  document.querySelectorAll<HTMLButtonElement>(".squad-new-engine-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const next = btn.dataset.engine as UiUxEngine | undefined;
      if (!next) return;
      newUiUxEngine = next;
      document.querySelectorAll<HTMLButtonElement>(".squad-new-engine-btn").forEach((b) => {
        const active = b.dataset.engine === next;
        b.setAttribute("aria-checked", String(active));
        b.classList.toggle("btn-primary", active);
        b.classList.toggle("text-slate-400", !active);
        b.classList.toggle("hover:text-slate-100", !active);
      });
    });
  });

  document.getElementById("squad-figcraft-recheck-btn")?.addEventListener("click", () => {
    void checkFigcraftStatus();
  });

  document.getElementById("squad-new-cancel-btn")?.addEventListener("click", () => {
    document.getElementById("squad-create-form")?.classList.add("hidden");
  });

  document.getElementById("squad-config-toggle-btn")?.addEventListener("click", () => {
    const drawer = document.getElementById("squad-config-drawer");
    const btn = document.getElementById("squad-config-toggle-btn");
    if (!drawer) return;
    const isNowHidden = drawer.classList.toggle("hidden");
    btn?.setAttribute("aria-expanded", String(!isNowHidden));
    if (!isNowHidden) {
      void ensureGlobalAiConfig().then(() => renderRoleAiConfig());
      void refreshSquadProviderMetadata(false);
      renderSessionFigcraftConfig();
      void checkFigcraftStatus("squad-session-figcraft-status", "squad-session-figcraft-bin");
    }
  });

  document.getElementById("squad-ai-refresh-providers")?.addEventListener("click", () => {
    void refreshSquadProviderMetadata(true);
  });

  document.querySelectorAll<HTMLButtonElement>(".squad-session-engine-btn").forEach((btn) => {
    btn.addEventListener("click", async () => {
      if (!activeDetail || isRunningStage) return;
      const nextEngine = btn.dataset.sessionEngine as UiUxEngine | undefined;
      if (!nextEngine || nextEngine === (activeDetail.board.uiUxEngine ?? "auto")) return;
      try {
        const updated = await invoke<SquadBoard>("squad_update_session_settings", {
          slug: activeDetail.board.slug,
          handoffMode: null,
          maxRevisionLoops: null,
          resetLoopCount: false,
          uiUxEngine: nextEngine,
        });
        activeDetail.board = updated;
        renderSessionFigcraftConfig();
        renderCanvasView();
        showToast(`Engine UI/UX diubah ke ${nextEngine === "figcraft" ? "FigCraft" : nextEngine === "local_canvas" ? "Local Canvas" : "Auto"}.`);
      } catch (err) {
        showToast(String(err), true);
      }
    });
  });

  document.getElementById("squad-session-figcraft-save")?.addEventListener("click", async () => {
    if (!activeDetail || isRunningStage) return;
    const binInput = document.getElementById("squad-session-figcraft-bin") as HTMLInputElement | null;
    try {
      const updated = await invoke<SquadBoard>("squad_update_session_settings", {
        slug: activeDetail.board.slug,
        handoffMode: null,
        maxRevisionLoops: null,
        resetLoopCount: false,
        figcraftBinPath: binInput?.value.trim() ?? "",
      });
      activeDetail.board = updated;
      renderSessionFigcraftConfig();
      void checkFigcraftStatus("squad-session-figcraft-status", "squad-session-figcraft-bin");
      showToast(updated.figcraftBinPath ? "Path figcraft-cli sesi disimpan." : "Path figcraft-cli direset ke auto-detect.");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("squad-session-figcraft-recheck")?.addEventListener("click", () => {
    void checkFigcraftStatus("squad-session-figcraft-status", "squad-session-figcraft-bin");
  });

  document.getElementById("squad-ai-reset-all")?.addEventListener("click", () => {
    if (!activeDetail || isRunningStage || isSavingRoleAi) return;
    setResetAllConfirmVisible(true);
  });

  document.getElementById("squad-ai-reset-confirm-no")?.addEventListener("click", () => {
    setResetAllConfirmVisible(false, true);
  });

  document.getElementById("squad-ai-reset-confirm-yes")?.addEventListener("click", () => {
    void saveRoleAi({}, "Semua peran di-reset ke konfigurasi global.");
  });

  document.getElementById("squad-ai-reset-confirm")?.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      setResetAllConfirmVisible(false, true);
    }
  });

  document.getElementById("squad-refresh-btn")?.addEventListener("click", () => {
    void loadSquadData();
  });

  document.getElementById("squad-session-select")?.addEventListener("change", (event) => {
    const sel = event.target as HTMLSelectElement;
    void openSessionBySlug(sel.value);
  });

  document.getElementById("squad-ask-role")?.addEventListener("change", (event) => {
    const sel = event.target as HTMLSelectElement;
    syncAskRole(sel.value as SquadRole);
  });

  document.querySelectorAll<HTMLButtonElement>(".squad-view-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const view = btn.dataset.squadView as "artifact" | "canvas" | "decisions" | "issues" | undefined;
      if (view) {
        activeView = view;
        renderViewer();
      }
    });
  });

  document.querySelectorAll<HTMLButtonElement>(".squad-canvas-source-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const next = btn.dataset.source as "figcraft" | "html" | "loopback" | undefined;
      if (!next || next === canvasSource) return;
      canvasSource = next;
      renderCanvasView();
      announceCanvasStatus(
        next === "figcraft"
          ? "Menampilkan pratinjau render deterministik FigCraft."
          : next === "loopback"
            ? "Menampilkan pratinjau loopback lokal FigCraft."
            : "Menampilkan pratinjau HTML interaktif."
      );
    });
  });

  let isOpeningFigcraft = false;
  document.getElementById("squad-figcraft-open-btn")?.addEventListener("click", async () => {
    if (!activeDetail || isOpeningFigcraft) return;
    isOpeningFigcraft = true;
    const openFcBtn = document.getElementById("squad-figcraft-open-btn") as HTMLButtonElement | null;
    if (openFcBtn) openFcBtn.disabled = true;
    try {
      await invoke("squad_open_figcraft_file", { slug: activeDetail.board.slug });
      figcraftLivePaused = false;
      figcraftLiveError = "";
      void syncFigcraftWatcherState();
      showToast("Opened 02_design.figcraft in FigCraft (Live Sync active)");
    } catch (err) {
      showToast(String(err), true);
    } finally {
      isOpeningFigcraft = false;
      if (openFcBtn) openFcBtn.disabled = false;
    }
  });

  document.getElementById("squad-figcraft-live-toggle")?.addEventListener("click", async () => {
    if (!activeDetail) return;
    figcraftLivePaused = !figcraftLivePaused;
    if (figcraftLivePaused) {
      await stopFigcraftWatch();
      showToast("Live Sync FigCraft dijeda.");
    } else {
      figcraftLiveError = "";
      await syncFigcraftWatcherState();
      showToast("Live Sync FigCraft diaktifkan.");
    }
    renderFigcraftLiveControls();
  });

  document.getElementById("squad-figcraft-reexport-btn")?.addEventListener("click", async () => {
    if (!activeDetail || isReexportingFigcraft) return;
    isReexportingFigcraft = true;
    figcraftLiveStatus = "exporting";
    renderFigcraftLiveControls();
    try {
      const payload = await invoke<FigcraftLiveEventPayload>("squad_figcraft_reexport", {
        slug: activeDetail.board.slug,
      });
      if (payload.status === "ready") {
        figcraftLiveError = "";
        figcraftLiveStatus = "ready";
        figcraftLiveUpdatedAtMs = payload.updatedAtMs;
        if (payload.previewFile && payload.previewContent) {
          activeDetail.artifacts[payload.previewFile] = payload.previewContent;
        }
        activeDetail.figcraft =
          payload.artifacts ?? {
            ...(activeDetail.figcraft ?? {
              hasDesignFile: true,
              previewOversized: false,
              summaryReady: true,
            }),
            hasDesignFile: true,
            previewFile: payload.previewFile ?? activeDetail.figcraft?.previewFile,
          };
        if (payload.previewContent) {
          canvasSource = "figcraft";
          showToast("Pratinjau FigCraft berhasil diekspor ulang.");
        } else if (activeDetail.figcraft.previewOversized) {
          showToast(
            "Ekspor FigCraft selesai, namun pratinjau melebihi batas ukuran WebView; gunakan Buka di FigCraft."
          );
        }
        renderCanvasView(true);
      } else if (payload.status === "offline") {
        figcraftLiveStatus = "offline";
        figcraftLiveError = "";
        renderFigcraftLiveControls();
        showToast(payload.error ?? "figcraft-cli tidak tersedia di mesin ini.");
      } else {
        figcraftLiveStatus = "error";
        figcraftLiveError = payload.error ?? "Gagal mengekspor ulang FigCraft.";
        renderFigcraftLiveControls();
        showToast(figcraftLiveError, true);
      }
    } catch (err) {
      figcraftLiveStatus = "error";
      figcraftLiveError = String(err);
      renderFigcraftLiveControls();
      showToast(String(err), true);
    } finally {
      isReexportingFigcraft = false;
      renderFigcraftLiveControls();
    }
  });

  document.getElementById("squad-figcraft-live-url-save")?.addEventListener("click", async () => {
    if (!activeDetail) return;
    const inputEl = document.getElementById(
      "squad-figcraft-live-url-input"
    ) as HTMLInputElement | null;
    const errEl = document.getElementById("squad-figcraft-live-url-error");
    const raw = inputEl?.value.trim() ?? "";
    const check = validateFigcraftLoopbackUrl(raw, window.location.origin);
    if (!check.valid) {
      if (errEl) {
        errEl.textContent = check.error ?? "URL loopback tidak valid.";
        errEl.classList.remove("hidden");
      }
      showToast(check.error ?? "URL loopback tidak valid.", true);
      return;
    }
    if (errEl) {
      errEl.textContent = "";
      errEl.classList.add("hidden");
    }
    try {
      const updated = await invoke<SquadBoard>("squad_update_session_settings", {
        slug: activeDetail.board.slug,
        handoffMode: null,
        maxRevisionLoops: null,
        resetLoopCount: false,
        figcraftLiveUrl: check.url ?? "",
      });
      activeDetail.board = updated;
      if (check.url) {
        canvasSource = "loopback";
        showToast("Loopback URL FigCraft disimpan.");
      } else {
        if (canvasSource === "loopback") canvasSource = "figcraft";
        showToast("Loopback URL FigCraft dikosongkan.");
      }
      renderCanvasView(true);
    } catch (err) {
      if (errEl) {
        errEl.textContent = String(err);
        errEl.classList.remove("hidden");
      }
      showToast(String(err), true);
    }
  });

  document.querySelectorAll<HTMLButtonElement>(".squad-canvas-viewport-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const next = btn.dataset.viewport as CanvasViewport | undefined;
      if (!next || next === canvasViewport) return;
      canvasViewport = next;
      applyCanvasViewportUi();
      const spec = CANVAS_VIEWPORTS[next];
      announceCanvasStatus(`Viewport diubah ke ${spec.label} ${spec.readout}`);
    });
  });

  document.getElementById("squad-slop-badge-btn")?.addEventListener("click", () => {
    slopDrawerOpen = !slopDrawerOpen;
    renderCanvasView();
  });

  document.getElementById("squad-canvas-reload-btn")?.addEventListener("click", async () => {
    if (!activeDetail) return;
    await openSessionBySlug(activeDetail.board.slug, { preserveThread: true });
    renderCanvasView(true);
    announceCanvasStatus("Canvas dimuat ulang");
    showToast("Pratinjau Canvas dimuat ulang dari disk.");
  });

  document.querySelectorAll<HTMLButtonElement>(".squad-mode-btn").forEach((btn) => {
    btn.addEventListener("click", async () => {
      if (!activeDetail || isRunningStage) return;
      const nextMode = btn.dataset.mode as SquadHandoffMode | undefined;
      if (!nextMode || nextMode === getHandoffMode(activeDetail.board)) return;
      try {
        const updated = await invoke<SquadBoard>("squad_update_session_settings", {
          slug: activeDetail.board.slug,
          handoffMode: nextMode,
          maxRevisionLoops: null,
          resetLoopCount: false,
        });
        activeDetail.board = updated;
        renderTopControls();
        renderViewer();
        showToast(
          nextMode === "auto"
            ? "Mode diubah ke Auto-Handoff (Autopilot)."
            : "Mode diubah ke Manual Gate (Setujui & Lanjut)."
        );
      } catch (err) {
        showToast(String(err), true);
      }
    });
  });

  document.getElementById("squad-max-loops-select")?.addEventListener("change", async (event) => {
    if (!activeDetail || isRunningStage) return;
    const sel = event.target as HTMLSelectElement;
    const nextMax = Number(sel.value);
    if (!Number.isFinite(nextMax)) return;
    try {
      const updated = await invoke<SquadBoard>("squad_update_session_settings", {
        slug: activeDetail.board.slug,
        handoffMode: null,
        maxRevisionLoops: nextMax,
        resetLoopCount: false,
      });
      activeDetail.board = updated;
      renderTopControls();
      showToast(`Batas maksimal loop revisi diatur ke ${getMaxLoops(updated)}.`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("squad-create-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const titleEl = document.getElementById("squad-new-title") as HTMLInputElement | null;
    const presetEl = document.getElementById("squad-new-preset") as HTMLSelectElement | null;
    const briefEl = document.getElementById("squad-new-brief") as HTMLTextAreaElement | null;
    const designRefEl = document.getElementById("squad-new-design-ref") as HTMLInputElement | null;
    const figcraftBinEl = document.getElementById("squad-new-figcraft-bin") as HTMLInputElement | null;
    const modeEl = document.getElementById("squad-new-handoff-mode") as HTMLSelectElement | null;
    const maxLoopsEl = document.getElementById("squad-new-max-loops") as HTMLSelectElement | null;
    if (!titleEl || !presetEl || !briefEl) return;

    try {
      const board = await invoke<SquadBoard>("squad_create_session", {
        title: titleEl.value.trim(),
        brief: briefEl.value.trim(),
        preset: presetEl.value as SquadPreset,
        roleAi: null,
        roleSkills: null,
        handoffMode: (modeEl?.value as SquadHandoffMode) || "auto",
        maxRevisionLoops: maxLoopsEl ? Number(maxLoopsEl.value) : DEFAULT_MAX_LOOPS,
        designRef: designRefEl?.value.trim() || null,
        uiUxEngine: newUiUxEngine,
        figcraftBinPath: figcraftBinEl?.value.trim() || null,
      });
      titleEl.value = "";
      briefEl.value = "";
      if (designRefEl) designRefEl.value = "";
      document.getElementById("squad-create-form")?.classList.add("hidden");
      showToast(`Sesi Senior Squad '${board.title}' dibuat.`);
      await loadSquadData();
      await openSessionBySlug(board.slug);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("squad-open-editor-btn")?.addEventListener("click", async () => {
    if (!activeDetail) return;
    const slug = activeDetail.board.slug;
    const stage = activeDetail.board.stages.find((s) => s.role === selectedRole);
    const hasHtmlPreview = Boolean(activeDetail.artifacts["02_design_preview.html"]?.trim());
    const hasDesignSpec = Boolean(activeDetail.artifacts["02_design_spec.md"]?.trim());
    let relFile: string;
    if (activeView === "canvas") {
      if (hasHtmlPreview) {
        relFile = `.darkdev/squad/${slug}/02_design_preview.html`;
      } else if (hasDesignSpec) {
        relFile = `.darkdev/squad/${slug}/02_design_spec.md`;
      } else {
        showToast("No editable Canvas file available yet", true);
        return;
      }
    } else if (activeView === "decisions") {
      relFile = `.darkdev/squad/${slug}/decisions.md`;
    } else if (activeView === "issues") {
      relFile = `.darkdev/squad/${slug}/issues.json`;
    } else {
      relFile = `.darkdev/squad/${slug}/${stage?.artifactFile ?? "01_prd.md"}`;
    }
    try {
      await openFileInEditor(relFile, true);
      switchTab("editor");
    } catch (err) {
      showToast(`Failed to open file in editor: ${String(err)}`, true);
    }
  });

  document.getElementById("squad-run-stage-btn")?.addEventListener("click", async () => {
    if (!activeDetail || isRunningStage) return;
    const slug = activeDetail.board.slug;
    const role = selectedRole;
    const instrEl = document.getElementById("squad-stage-instruction") as HTMLInputElement | null;
    const instruction = instrEl?.value.trim() || null;
    if (instrEl) instrEl.value = "";
    await executeStage(slug, role, instruction);
  });

  document.getElementById("squad-approve-stage-btn")?.addEventListener("click", async () => {
    if (!activeDetail || isRunningStage) return;
    const approvedRole = selectedRole;
    try {
      const board = await invoke<SquadBoard>("squad_approve_stage", {
        slug: activeDetail.board.slug,
        role: approvedRole,
      });
      await openSessionBySlug(board.slug, { preserveThread: true });
      const nextStage = board.stages.find((s) => s.role === board.activeStage);
      const shouldRunNext =
        board.activeStage !== approvedRole &&
        nextStage &&
        nextStage.status !== "approved" &&
        nextStage.status !== "skipped";
      if (shouldRunNext) {
        showToast(
          `${ROLE_LABELS[approvedRole]} disetujui — menjalankan ${ROLE_LABELS[board.activeStage]}...`
        );
        await executeStage(board.slug, board.activeStage, null);
      } else {
        showToast(`${ROLE_LABELS[approvedRole]} disetujui.`);
      }
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("squad-stop-btn")?.addEventListener("click", async () => {
    try {
      await invoke("squad_cancel");
      dismissActiveModal();
      finalizeActiveStreamBubble("Dibatalkan oleh pengguna");
      showToast("Permintaan hentikan Squad dikirim.");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  const briefTextarea = document.getElementById("squad-new-brief") as HTMLTextAreaElement | null;
  const briefMentionCtrl = briefTextarea
    ? attachFileMentionAutocomplete(
        briefTextarea,
        document.getElementById("squad-new-brief-mention-menu")
      )
    : null;

  const stageInstrInput = document.getElementById("squad-stage-instruction") as HTMLInputElement | null;
  const stageInstrMentionCtrl = stageInstrInput
    ? attachFileMentionAutocomplete(
        stageInstrInput,
        document.getElementById("squad-stage-instruction-mention-menu")
      )
    : null;

  const askTextarea = document.getElementById("squad-ask-input") as HTMLTextAreaElement | null;
  let askMentionCtrl: { close: () => void } | null = null;
  if (askTextarea) {
    const autoResizeAsk = () => {
      askTextarea.style.height = "auto";
      askTextarea.style.height = `${Math.min(askTextarea.scrollHeight, 144)}px`;
    };
    askMentionCtrl = attachFileMentionAutocomplete(
      askTextarea,
      document.getElementById("squad-ask-mention-menu"),
      autoResizeAsk
    );
    askTextarea.addEventListener("input", autoResizeAsk);
    askTextarea.addEventListener("keydown", (event) => {
      if (event.defaultPrevented) return;
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        (document.getElementById("squad-ask-form") as HTMLFormElement | null)?.requestSubmit();
      }
    });
  }

  document.getElementById("squad-ask-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!activeDetail || isRunningStage) return;
    const roleEl = document.getElementById("squad-ask-role") as HTMLSelectElement | null;
    const inputEl = document.getElementById("squad-ask-input") as HTMLTextAreaElement | null;
    if (!roleEl || !inputEl) return;

    const rawInput = inputEl.value.trim();
    if (!rawInput) return;
    askMentionCtrl?.close();
    briefMentionCtrl?.close();
    stageInstrMentionCtrl?.close();

    const parsed = parseAskMention(rawInput, roleEl.value as SquadRole);
    if (!parsed.question) {
      if (parsed.mentioned) {
        syncAskRole(parsed.role);
        inputEl.value = "";
        inputEl.style.height = "";
      }
      return;
    }

    const slug = activeDetail.board.slug;
    const role = parsed.role;
    const question = parsed.question;

    // Instant clear synchronously before awaiting IPC (AC-1)
    inputEl.value = "";
    inputEl.style.height = "";
    syncAskRole(role);
    setBusyUi(true, role);
    appendUserBubble(role, question);
    const askBubble = ensureRoleStreamBubble(slug, role, "ask");

    try {
      const result = await invoke<SquadAskResult>("squad_ask_role", {
        slug,
        role,
        question,
      });
      if (!askBubble.buffer && result.answer) {
        askBubble.buffer = result.answer;
        askBubble.bodyEl.innerHTML = renderMarkdownToHtml(result.answer);
      }
      finalizeActiveStreamBubble();

      const maxLoops = getMaxLoops(result.board);
      if (result.loopLimitReached) {
        appendLoopEscalationCard(slug, result.board.autoLoopCount, maxLoops);
        showToast(
          `Batas loop revisi (${result.board.autoLoopCount}/${maxLoops}) tercapai.`,
          true
        );
      } else if (result.handoff) {
        const h = result.handoff;
        showToast(
          h.isRevision
            ? `Loop Revisi @${h.fromRole} → @${h.toRole} selesai (Loop ${h.loopCount}/${h.maxLoops ?? maxLoops}).`
            : `Handoff Maju @${h.fromRole} → @${h.toRole} selesai.`
        );
        await refreshWorkspace();
        await reloadOpenTabsFromDisk();
      } else {
        showToast(`Jawaban @${role} tersimpan ke decisions.md.`);
      }
      await openSessionBySlug(slug, { preserveThread: true });
    } catch (err) {
      finalizeActiveStreamBubble("Failed");
      appendSystemNotice("error", String(err));
      showToast(String(err), true);
    } finally {
      finalizeActiveStreamBubble();
      setBusyUi(false);
      refocusAskInputIfSafe();
    }
  });

  await Promise.all([
    listen<AiConfig>(EVENT_AI_CONFIG_CHANGED, (event) => {
      globalAiConfig = event.payload;
      renderRoleAiConfig();
      renderStepper();
      renderCanvasView();
    }),
    listen<ChatStreamPayload>(EVENT_CHAT_STREAM, (event) => {
      const { streamId, chunk } = event.payload;
      const bubble = activeStreamBubble;
      if (
        !activeDetail ||
        !bubble ||
        !streamId.startsWith(`squad-${activeDetail.board.slug}-${bubble.role}-`) ||
        !chunk
      ) {
        return;
      }
      bubble.buffer += chunk;
      bubble.bodyEl.innerHTML = renderMarkdownToHtml(bubble.buffer);
      scrollThreadIfNearBottom(48);
    }),
    listen<SquadBoard>(EVENT_SQUAD_UPDATE, (event) => {
      const updated = event.payload;
      if (activeDetail && activeDetail.board.slug === updated.slug) {
        const stageChanged = activeDetail.board.activeStage !== updated.activeStage;
        const anyStageFinished = updated.stages.some((nextStage) => {
          const prev = activeDetail?.board.stages.find((s) => s.role === nextStage.role);
          return (
            prev?.status === "running" &&
            nextStage.status !== "running"
          );
        });
        activeDetail.board = updated;
        if (stageChanged) {
          selectedRole = updated.activeStage;
          syncAskRole(updated.activeStage);
          if (isRunningStage) {
            setBusyUi(true, updated.activeStage);
          }
        }
        renderStepper();
        renderViewer();
        renderRoleAiConfig();
        if (anyStageFinished || stageChanged) {
          // Refresh artifacts/decisions/issues from disk so newly written `.md` files (e.g. 05_dev_handoff.md)
          // appear immediately even mid-handoff without clobbering the user's selected role.
          const keepRole = stageChanged ? updated.activeStage : selectedRole;
          void invoke<SquadSessionDetail>("squad_get_session", { slug: updated.slug })
            .then((fresh) => {
              if (!activeDetail || activeDetail.board.slug !== fresh.board.slug) return;
              activeDetail = fresh;
              selectedRole = keepRole;
              renderStepper();
              renderViewer();
            })
            .catch(() => {});
        }
      }
    }),
    listen<SquadStreamPayload>(EVENT_SQUAD_STREAM, (event) => {
      const p = event.payload;
      if (!activeDetail || activeDetail.board.slug !== p.slug) return;
      const kind: SquadStreamKind = p.kind ?? "stage";

      if (kind === "handoff") {
        finalizeActiveStreamBubble();
        const dir = p.direction === "forward" ? "forward" : "revision";
        appendHandoffCard(
          p.fromRole ?? "reviewer",
          p.role,
          dir,
          p.loopCount ?? activeDetail.board.autoLoopCount,
          p.maxLoops ?? getMaxLoops(activeDetail.board),
          p.chunk
        );
        ensureRoleStreamBubble(p.slug, p.role, "stage");
        setBusyUi(true, p.role);
        return;
      }

      if (!p.chunk) {
        if (p.done) finalizeActiveStreamBubble();
        return;
      }

      const bubble = ensureRoleStreamBubble(p.slug, p.role, kind);
      bubble.buffer += p.chunk;
      bubble.bodyEl.innerHTML = renderMarkdownToHtml(bubble.buffer);
      scrollThreadIfNearBottom(48);
      if (p.done) {
        finalizeActiveStreamBubble();
      }
    }),
    listen<FigcraftLiveEventPayload>(EVENT_SQUAD_FIGCRAFT_UPDATED, (event) => {
      const p = event.payload;
      if (!activeDetail || activeDetail.board.slug !== p.slug) return;
      figcraftLiveStatus = p.status;
      figcraftLiveUpdatedAtMs = p.updatedAtMs;
      if (p.status === "ready") {
        figcraftLiveError = "";
        if (p.previewFile && p.previewContent) {
          activeDetail.artifacts[p.previewFile] = p.previewContent;
        }
        activeDetail.figcraft =
          p.artifacts ?? {
            ...(activeDetail.figcraft ?? {
              hasDesignFile: true,
              previewOversized: false,
              summaryReady: true,
            }),
            hasDesignFile: true,
            previewFile: p.previewFile ?? activeDetail.figcraft?.previewFile,
          };
        renderCanvasView(true);
        announceCanvasStatus("Pratinjau FigCraft diperbarui secara realtime.");
      } else if (p.status === "offline") {
        figcraftWatchedSlug = null;
        figcraftLiveError = "";
        renderFigcraftLiveControls();
      } else if (p.status === "error") {
        figcraftLiveError = p.error ?? "Gagal mengekspor ulang FigCraft.";
        renderFigcraftLiveControls();
      } else {
        renderFigcraftLiveControls();
      }
    }),
  ]);
}

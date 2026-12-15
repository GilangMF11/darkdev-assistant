import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  AiConfig,
  ChatStreamPayload,
  EVENT_AI_CONFIG_CHANGED,
  EVENT_CHAT_STREAM,
  EVENT_SQUAD_STREAM,
  EVENT_SQUAD_UPDATE,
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
} from "../types";
import { openFileInEditor, reloadOpenTabsFromDisk } from "./editor";
import { dismissActiveModal } from "./modals";
import {
  formatIssuesAsMarkdown,
  parseAskMention,
  parseDecisionsHistory,
  resolveEffectiveProfile,
} from "./squadChatHelpers";
import {
  CANVAS_VIEWPORTS,
  CanvasViewport,
  SlopWarning,
  analyzeAntiSlop,
  formatCanvasModeBadge,
  prepareSandboxedCanvasHtml,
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
  { value: "", label: "Ikuti Global" },
  { value: "gemini", label: "Gemini" },
  { value: "openai", label: "OpenAI" },
  { value: "anthropic", label: "Anthropic" },
  { value: "ollama", label: "Ollama" },
  { value: "antigravity", label: "Antigravity (agy)" },
  { value: "copilot", label: "GitHub Copilot" },
  { value: "commandcode", label: "Command Code" },
];

const ROLE_LABELS: Record<SquadRole, string> = {
  pm: "1. Senior PM",
  ui_ux: "2. UI/UX",
  architect: "3. Architect",
  engineer: "4. Engineer",
  reviewer: "5. Reviewer",
  qa: "6. QA",
};

const DEFAULT_MAX_LOOPS = 5;

const STATUS_BADGE: Record<StageStatus, { label: string; cls: string }> = {
  pending: { label: "Pending", cls: "border-slate-700 bg-slate-800/80 text-slate-300" },
  running: {
    label: "Berjalan...",
    cls: "border-[var(--studio-primary-border)] bg-slate-900 text-slate-100",
  },
  waiting_approval: {
    label: "Perlu Approve",
    cls: "border-amber-500/45 bg-amber-950/35 text-amber-200",
  },
  changes_requested: {
    label: "Perlu Revisi",
    cls: "border-rose-500/45 bg-rose-950/35 text-rose-200",
  },
  approved: {
    label: "Approved",
    cls: "border-emerald-500/40 bg-emerald-950/30 text-emerald-200",
  },
  skipped: { label: "Skip", cls: "border-slate-800 bg-slate-900/50 text-slate-500" },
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
let slopDrawerOpen = false;
let lastRenderedCanvasSlug: string | null = null;
let lastRenderedCanvasHtml: string | null = null;
let discoveredSkills: SquadSkillInfo[] = [];
let globalAiConfig: AiConfig | null = null;
let isRunningStage = false;
let isSavingRoleAi = false;
let hydratedSlug: string | null = null;
let activeStreamBubble: ActiveStreamBubble | null = null;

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
  const lockNoteEl = document.getElementById("squad-ai-lock-note");
  const emptyEl = document.getElementById("squad-ai-empty");
  const bulkBarEl = document.getElementById("squad-ai-bulk-bar");
  const resetAllBtn = document.getElementById("squad-ai-reset-all") as HTMLButtonElement | null;
  const listEl = document.getElementById("squad-ai-role-list");

  const globalProvider = (globalAiConfig?.llmProvider ?? "").trim().toLowerCase() || "gemini";
  const globalModel =
    (globalProvider === "gemini" ? globalAiConfig?.geminiModel : globalAiConfig?.llmModel)?.trim() ||
    "(default provider)";
  if (summaryEl) {
    summaryEl.textContent = `Global: ${globalProvider} · ${globalModel}`;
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
    const isCustom = !eff.providerInherited || !eff.modelInherited;

    const row = document.createElement("div");
    row.className =
      "space-y-1.5 rounded border border-slate-800 bg-slate-900/60 px-2.5 py-2";

    const top = document.createElement("div");
    top.className = "flex flex-wrap items-center gap-2";

    const roleMeta = document.createElement("div");
    roleMeta.className = "flex min-w-[118px] items-center gap-2";
    const dot = document.createElement("span");
    dot.setAttribute("aria-hidden", "true");
    dot.className = isCustom
      ? "inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--studio-primary-border)]"
      : "inline-block h-1.5 w-1.5 shrink-0 rounded-full border border-slate-600";
    const nameSpan = document.createElement("span");
    nameSpan.className = "text-[11px] font-medium text-slate-200";
    nameSpan.textContent = ROLE_LABELS[role];
    roleMeta.append(dot, nameSpan);

    const providerSel = document.createElement("select");
    providerSel.className =
      "h-7 min-w-[132px] rounded border border-slate-700 bg-slate-950 px-2 text-[11px] text-slate-100 outline-none focus:border-[var(--studio-primary-border)] disabled:opacity-50";
    providerSel.setAttribute("aria-label", `Provider AI untuk ${ROLE_LABELS[role]}`);
    providerSel.disabled = locked;
    for (const optDef of ROLE_AI_PROVIDERS) {
      const opt = document.createElement("option");
      opt.value = optDef.value;
      opt.textContent = optDef.label;
      providerSel.appendChild(opt);
    }
    providerSel.value = explicitProvider;

    const modelInput = document.createElement("input");
    modelInput.type = "text";
    modelInput.maxLength = 120;
    modelInput.value = explicitModel;
    modelInput.placeholder = `Ikuti global (${eff.model || "default"})`;
    modelInput.disabled = locked;
    modelInput.setAttribute("aria-label", `Model kustom untuk ${ROLE_LABELS[role]}`);
    modelInput.className =
      "h-7 min-w-[160px] flex-1 rounded border border-slate-700 bg-slate-950 px-2 font-mono text-[11px] text-slate-100 placeholder:text-slate-500 outline-none focus:border-[var(--studio-primary-border)] disabled:opacity-50";

    const resetBtn = document.createElement("button");
    resetBtn.type = "button";
    resetBtn.textContent = "Reset";
    resetBtn.disabled = locked || !isCustom;
    resetBtn.className = "btn-neutral h-7 rounded px-2 text-[11px] font-medium disabled:opacity-40";

    const applyAllBtn = document.createElement("button");
    applyAllBtn.type = "button";
    applyAllBtn.textContent = "Terapkan ke semua";
    applyAllBtn.disabled = locked;
    applyAllBtn.className =
      "btn-neutral h-7 rounded px-2 text-[11px] font-medium disabled:opacity-40";

    const footer = document.createElement("div");
    footer.className = "flex flex-wrap items-center justify-between gap-2 pl-3.5 text-[10px]";
    const readout = document.createElement("span");
    readout.className = "font-mono text-slate-400";
    const provTag = eff.providerInherited ? " (global)" : "";
    const modelTag = eff.modelInherited ? " (global)" : "";
    readout.textContent = `Aktif: ${eff.provider}${provTag} / ${eff.model || "(default provider)"}${modelTag}`;

    const errorEl = document.createElement("span");
    errorEl.setAttribute("role", "alert");
    errorEl.className = "hidden text-[10px] text-rose-300";

    providerSel.addEventListener("change", () => {
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      const nextProv = providerSel.value.trim() || null;
      const curModel = next[role]?.model?.trim() || null;
      if (nextProv || curModel) {
        next[role] = { provider: nextProv, model: curModel };
      } else {
        delete next[role];
      }
      void saveRoleAi(next, `Provider @${role} diperbarui.`);
    });

    const commitModel = () => {
      const raw = modelInput.value;
      if (raw.length > 0 && raw.trim().length === 0) {
        modelInput.setAttribute("aria-invalid", "true");
        errorEl.textContent = "Nama model tidak boleh hanya spasi.";
        errorEl.classList.remove("hidden");
        return;
      }
      modelInput.removeAttribute("aria-invalid");
      errorEl.textContent = "";
      errorEl.classList.add("hidden");

      const trimmed = raw.trim();
      if (trimmed === explicitModel) return;
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      const curProv = next[role]?.provider?.trim() || null;
      if (curProv || trimmed) {
        next[role] = { provider: curProv, model: trimmed || null };
      } else {
        delete next[role];
      }
      void saveRoleAi(next, `Model @${role} diperbarui.`);
    };

    modelInput.addEventListener("blur", (event) => {
      // Do not destroy row DOM before click fires when moving focus directly to row action buttons.
      if (event.relatedTarget === applyAllBtn || event.relatedTarget === resetBtn) {
        return;
      }
      commitModel();
    });
    modelInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        modelInput.blur();
      } else if (event.key === "Escape") {
        event.preventDefault();
        modelInput.value = explicitModel;
        modelInput.removeAttribute("aria-invalid");
        errorEl.textContent = "";
        errorEl.classList.add("hidden");
      }
    });

    resetBtn.addEventListener("click", () => {
      const next = cloneRoleAiMap(activeDetail?.board.roleAi);
      delete next[role];
      void saveRoleAi(next, `Konfigurasi @${role} di-reset ke global.`);
    });

    applyAllBtn.addEventListener("click", () => {
      if (modelInput.value.length > 0 && !modelInput.value.trim()) {
        modelInput.setAttribute("aria-invalid", "true");
        errorEl.textContent = "Nama model tidak boleh hanya spasi.";
        errorEl.classList.remove("hidden");
        modelInput.focus();
        return;
      }
      const next: Record<string, RoleAiProfile> = {};
      const prov = providerSel.value.trim() || null;
      const mod = modelInput.value.trim() || null;
      if (prov || mod) {
        for (const r of SQUAD_ROLES) {
          next[r] = { provider: prov, model: mod };
        }
      }
      void saveRoleAi(next, `Konfigurasi @${role} diterapkan ke semua peran.`);
    });

    top.append(roleMeta, providerSel, modelInput, resetBtn, applyAllBtn);
    footer.append(readout, errorEl);
    row.append(top, footer);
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
    ? `<div data-squad-empty="1" class="rounded-lg border border-slate-800 bg-slate-900/50 px-3 py-2 text-xs text-slate-400">Belum ada percakapan. Pilih peran atau ketik <span class="font-mono text-slate-200">@reviewer</span> untuk bertanya; hasil tersimpan ke <span class="font-mono text-slate-200">decisions.md</span>.</div>`
    : `<div data-squad-empty="1" class="rounded-lg border border-slate-800 bg-slate-900/50 px-3 py-2 text-xs text-slate-400">Pilih atau buat sesi Senior Squad untuk memulai diskusi lintas peran.</div>`;
}

function appendUserBubble(role: SquadRole, question: string, timeLabel = formatShortTime()): void {
  const threadEl = document.getElementById("squad-stream-body");
  if (!threadEl) return;
  clearThreadEmptyPlaceholder(threadEl);
  const wrap = document.createElement("div");
  wrap.className = "self-end max-w-[88%] rounded-lg border border-slate-700 bg-slate-800/90 px-3 py-2";
  wrap.innerHTML = `
    <div class="mb-1 flex items-center justify-between gap-3 font-mono text-[11px] text-slate-400">
      <span>Ke @${escapeHtml(role)}</span>
      <span>${escapeHtml(timeLabel)}</span>
    </div>
    <p class="whitespace-pre-wrap break-words text-xs leading-5 text-slate-100">${escapeHtml(question)}</p>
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
  wrap.className = `self-start w-full rounded-lg border border-slate-800 bg-slate-900/90 px-3 py-2 ${
    streaming ? "border-l-2 border-l-[var(--studio-primary)]" : ""
  }`;

  const header = document.createElement("div");
  header.className = "mb-1.5 flex items-center justify-between gap-2";
  header.innerHTML = `
    <div class="flex items-center gap-2">
      <span class="rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5 font-mono text-[11px] font-medium text-slate-200">@${escapeHtml(role)}</span>
      <span class="text-[11px] text-slate-400">${escapeHtml(sourceLabel)}</span>
    </div>
  `;

  const statusEl = document.createElement("span");
  statusEl.className = `font-mono text-[11px] ${streaming ? "text-cyan-300" : "text-slate-400"}`;
  statusEl.textContent = streaming ? "Menulis..." : timeLabel;
  header.appendChild(statusEl);

  const bodyEl = document.createElement("div");
  bodyEl.className = "break-words text-xs leading-5 text-slate-100 [&_pre]:overflow-x-auto";
  bodyEl.innerHTML = initialMarkdown
    ? renderMarkdownToHtml(initialMarkdown)
    : '<span class="text-slate-400">Menunggu respon...</span>';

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
  const sourceLabel = kind === "ask" ? "Klarifikasi" : "Eksekusi Stage";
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
      "w-full rounded-lg border border-slate-800 border-l-2 border-l-[var(--studio-primary-border)] bg-slate-900/80 px-3 py-2 text-xs text-slate-200";
    card.innerHTML = `
      <div class="mb-1 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px]">
        <span class="font-semibold text-slate-100">HANDOFF MAJU · @${escapeHtml(fromRole)} → @${escapeHtml(toRole)}</span>
      </div>
      <p class="leading-5 text-slate-300">${escapeHtml(reason)}</p>
    `;
  } else {
    card.className =
      "w-full rounded-lg border border-amber-500/35 bg-amber-950/25 px-3 py-2 text-xs text-amber-100";
    card.innerHTML = `
      <div class="mb-1 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] tabular-nums">
        <span class="font-semibold text-amber-200">LOOP REVISI · @${escapeHtml(fromRole)} → @${escapeHtml(toRole)}</span>
        <span class="rounded border border-amber-500/40 bg-slate-950/80 px-1.5 py-0.5 text-amber-200">Loop ${loopCount}/${maxLoops}</span>
      </div>
      <p class="leading-5 text-amber-100/90">${escapeHtml(reason)}</p>
      <div class="mt-2">
        <button type="button" data-open-issues class="font-mono text-[11px] text-slate-200 underline hover:text-white">Buka Issues</button>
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
    createRoleBubble(item.role, "Klarifikasi", item.answer, false, t);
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
    inputEl.placeholder = `Tanya @${role}... (bisa ketik @role di awal pesan)`;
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
      ? `Loop ${currentLoops}/${maxLoops} · Batas`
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
    askBtn.textContent = busy ? "Berjalan..." : "Tanya";
  }
  if (askInput) askInput.disabled = disabled;
  if (askRole) askRole.disabled = disabled;
  if (sessionSel) sessionSel.disabled = busy;
  stopBtn?.classList.toggle("hidden", !busy);
  if (statusEl) {
    const modeTag = getHandoffMode(activeDetail?.board) === "auto" ? "Auto" : "Gate";
    const targetRole = liveRole ?? selectedRole;
    statusEl.textContent = busy
      ? `Live @${targetRole} · ${formatEffectiveAiTag(targetRole)} · ${modeTag}`
      : "Idle";
    statusEl.className = `shrink-0 font-mono text-[11px] ${busy ? "text-slate-100" : "text-slate-400"}`;
  }
  renderTopControls();
  renderRoleAiConfig();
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

  countEl.textContent = `${discoveredSkills.length} skill terdeteksi`;
  if (discoveredSkills.length === 0) {
    listEl.innerHTML =
      '<span class="text-[10px] text-slate-400">Belum ada SKILL.md terdeteksi; Squad akan menggunakan standar senior bawaan.</span>';
    return;
  }

  listEl.innerHTML = discoveredSkills
    .map(
      (s) =>
        `<span title="${escapeHtml(s.description || s.path)}" class="rounded-full border border-slate-700 bg-slate-900 px-2 py-0.5 font-mono text-[10px] text-cyan-200">${escapeHtml(s.name)} <span class="text-slate-500">(${escapeHtml(s.source)})</span></span>`
    )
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
    opt.textContent = "Belum ada sesi Squad...";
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
    const isRunning = stage.status === "running";
    const btn = document.createElement("button");
    btn.type = "button";
    const effTag = formatEffectiveAiTag(stage.role);
    btn.title = `${ROLE_LABELS[stage.role]} · ${effTag}`;
    btn.setAttribute("aria-label", `${ROLE_LABELS[stage.role]}, ${badge.label}, ${effTag}`);
    btn.setAttribute("aria-pressed", String(isSelected));
    if (isCurrent) {
      btn.setAttribute("aria-current", "step");
    }
    btn.className = `flex flex-col items-start gap-1 rounded-lg border px-3 py-2 text-left transition ${
      isSelected
        ? "border-[var(--studio-primary-border)] bg-slate-900"
        : isCurrent
          ? "border-slate-600 bg-slate-900/90 hover:border-slate-500"
          : "border-slate-800 bg-slate-950/70 hover:border-slate-600"
    }`;
    const verdictSuffix = stage.verdict ? ` · ${stage.verdict}` : "";
    const runningDot = isRunning
      ? '<span class="inline-block h-1.5 w-1.5 rounded-full bg-[var(--studio-primary-border)]" aria-hidden="true"></span>'
      : "";
    btn.innerHTML = `
      <span class="flex w-full items-center justify-between gap-1 truncate text-[11px] font-semibold text-slate-100">
        <span class="truncate">${escapeHtml(ROLE_LABELS[stage.role])}</span>
        ${runningDot}
      </span>
      <span class="rounded border px-1.5 py-0.5 text-[10px] font-medium ${badge.cls}">${escapeHtml(badge.label + verdictSuffix)}</span>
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
      "h-7 rounded border border-emerald-500/40 bg-emerald-950/30 px-2 text-[11px] font-medium text-emerald-200";
    badgeBtn.textContent = "Anti-Slop: Lolos";
    drawerEl.classList.add("hidden");
    drawerEl.innerHTML = "";
    return;
  }

  badgeBtn.disabled = false;
  badgeBtn.setAttribute("aria-expanded", String(slopDrawerOpen));
  badgeBtn.className =
    "h-7 rounded border border-amber-500/45 bg-amber-950/35 px-2 text-[11px] font-medium text-amber-200 hover:bg-amber-950/55";
  badgeBtn.textContent = `Anti-Slop: ${warnings.length} Peringatan`;

  drawerEl.classList.toggle("hidden", !slopDrawerOpen);
  drawerEl.innerHTML = `
    <div class="flex items-center justify-between gap-2 text-slate-300">
      <span class="font-semibold">Pemeriksaan Anti-AI-Slop (Advisory)</span>
      <span class="text-[10px] text-slate-400">Tidak memblokir Approve jika disengaja</span>
    </div>
    <ul class="space-y-1">
      ${warnings
        .map(
          (w) => `<li class="flex flex-wrap items-center gap-2 rounded border border-slate-800 bg-slate-950/80 px-2 py-1">
            <span class="font-mono text-[10px] text-amber-200">${escapeHtml(w.rule)}</span>
            <span class="text-slate-200">${escapeHtml(w.label)}</span>
            <span class="font-mono text-[10px] text-slate-400">${escapeHtml(w.snippet)}</span>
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
  const modeBadgeEl = document.getElementById("squad-canvas-mode-badge");
  const openBtn = document.getElementById("squad-open-editor-btn") as HTMLButtonElement | null;

  const previewHtml = activeDetail?.artifacts["02_design_preview.html"] ?? "";
  const hasPreview = Boolean(previewHtml.trim());
  const warnings = hasPreview ? analyzeAntiSlop(previewHtml, getActiveStudioTheme()) : [];

  // Always keep tab indicator dot synced even when on another tab
  const tabDot = document.getElementById("squad-canvas-tab-dot");
  tabDot?.classList.toggle("hidden", !hasPreview || warnings.length === 0);

  if (activeView !== "canvas") {
    toolbarEl?.classList.add("hidden");
    toolbarEl?.classList.remove("flex");
    stageEl?.classList.add("hidden");
    document.getElementById("squad-slop-drawer")?.classList.add("hidden");
    return;
  }

  toolbarEl?.classList.remove("hidden");
  toolbarEl?.classList.add("flex");
  stageEl?.classList.remove("hidden");
  applyCanvasViewportUi();
  if (openBtn) openBtn.disabled = !hasPreview;

  const uiStage = activeDetail?.board.stages.find((s) => s.role === "ui_ux");
  const effUi = resolveEffectiveProfile("ui_ux", activeDetail?.board.roleAi, globalAiConfig);
  const badge = formatCanvasModeBadge(activeDetail?.board.uiUxExecMode, effUi.provider);
  if (modeBadgeEl) {
    modeBadgeEl.textContent = badge.label;
    modeBadgeEl.title = badge.title;
    modeBadgeEl.className = badge.isMcp
      ? "rounded border border-[var(--studio-primary-border)] bg-slate-900 px-2 py-0.5 font-mono text-[10px] text-slate-100"
      : "rounded border border-slate-700 bg-slate-900 px-2 py-0.5 font-mono text-[10px] text-slate-300";
  }

  renderSlopControls(warnings, hasPreview);

  if (!stateEl || !shellEl || !iframeEl) return;

  if (!activeDetail) {
    shellEl.classList.add("hidden");
    stateEl.classList.remove("hidden");
    lastRenderedCanvasSlug = null;
    lastRenderedCanvasHtml = null;
    stateEl.innerHTML = `
      <div class="max-w-sm space-y-1 text-center">
        <p class="text-xs font-semibold text-slate-100">Belum ada sesi Squad aktif</p>
        <p class="text-xs text-slate-400">Buat atau pilih sesi Senior Squad untuk melihat pratinjau desain di Canvas.</p>
      </div>`;
    return;
  }

  if (uiStage?.status === "running" && !hasPreview) {
    shellEl.classList.add("hidden");
    stateEl.classList.remove("hidden");
    stateEl.innerHTML = `
      <div class="w-full max-w-md space-y-3 rounded-lg border border-slate-800 bg-slate-900/50 p-4">
        <div class="h-3 w-40 rounded bg-slate-800"></div>
        <div class="h-24 w-full rounded border border-slate-800 bg-slate-950"></div>
        <p class="font-mono text-[11px] text-slate-400">Menyusun spesifikasi dan prototipe UI/UX...</p>
      </div>`;
    return;
  }

  if (!hasPreview) {
    shellEl.classList.add("hidden");
    stateEl.classList.remove("hidden");
    lastRenderedCanvasSlug = null;
    lastRenderedCanvasHtml = null;
    if (uiStage?.status === "skipped") {
      stateEl.innerHTML = `
        <div class="max-w-sm space-y-1 rounded-lg border border-slate-800 bg-slate-900/40 p-5 text-center">
          <p class="text-xs font-semibold text-slate-100">Tahap UI/UX dilewati pada sesi ini</p>
          <p class="text-xs text-slate-400">Preset sesi ini tidak menyertakan tahap desain antarmuka.</p>
        </div>`;
      return;
    }
    stateEl.innerHTML = `
      <div class="max-w-sm space-y-3 rounded-lg border border-slate-800 bg-slate-900/50 p-5 text-center">
        <div class="space-y-1">
          <p class="text-xs font-semibold text-slate-100">Pratinjau desain belum tersedia</p>
          <p class="text-xs text-slate-400">Jalankan tahap 2. UI/UX untuk menghasilkan <span class="font-mono text-slate-200">02_design_spec.md</span> dan prototipe interaktif <span class="font-mono text-slate-200">02_design_preview.html</span>.</p>
        </div>
        <button type="button" data-canvas-run-uiux class="btn-primary h-7 rounded px-3 text-[11px] font-medium" ${isRunningStage ? "disabled" : ""}>
          Jalankan 2. UI/UX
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
        ? "Instruksi tambahan atau referensi Figma/Stitch MCP sebelum 'Jalankan 2. UI/UX'..."
        : "Instruksi tambahan opsional sebelum klik 'Jalankan Peran'...";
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
      '<p class="text-slate-400">Buat atau pilih sesi Senior Squad untuk memulai kolaborasi PM → UI/UX → Architect → Engineer → Reviewer → QA.</p>';
    if (openBtn) openBtn.disabled = true;
    if (runBtn) runBtn.disabled = true;
    if (approveBtn) approveBtn.disabled = true;
    return;
  }

  const board = activeDetail.board;
  const stage = board.stages.find((s) => s.role === selectedRole);
  const mode = getHandoffMode(board);
  const activeSkills = board.roleSkills[selectedRole] ?? [];
  if (roleLabel) {
    const skillNote = activeSkills.length > 0 ? ` · ${activeSkills.length} skill` : "";
    roleLabel.textContent = `${ROLE_LABELS[selectedRole]}${skillNote}`;
  }
  if (runBtn) {
    const isRerun = stage?.status === "approved";
    runBtn.disabled = isRunningStage || stage?.status === "skipped";
    runBtn.textContent = isRerun
      ? `Jalankan Ulang ${ROLE_LABELS[selectedRole]}`
      : `Jalankan ${ROLE_LABELS[selectedRole]}`;
    runBtn.title = isRerun
      ? "Menjalankan ulang akan me-reset tahap sesudahnya ke Pending"
      : "";
  }
  if (approveBtn) {
    const hasNextStage = board.stages.some(
      (s) =>
        s.role !== selectedRole &&
        s.status !== "skipped" &&
        s.status !== "approved"
    );
    approveBtn.textContent = hasNextStage ? "Setujui & Lanjut" : "Setujui & Selesai";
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
      : '<p class="text-slate-400">Belum ada catatan diskusi lintas peran di decisions.md.</p>';
    return;
  }

  if (activeView === "issues") {
    if (openBtn) openBtn.disabled = false;
    if (activeDetail.issues.length === 0) {
      body.innerHTML =
        '<p class="text-slate-400">Belum ada temuan review atau bug QA.</p>';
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
      <div class="space-y-2 rounded-lg border border-slate-800 bg-slate-900/50 p-3">
        <p class="font-semibold text-slate-200">${escapeHtml(ROLE_LABELS[selectedRole])} (${escapeHtml(artifactFile)})</p>
        <p class="text-slate-400">Artefak belum dibuat. Klik <b>Jalankan ${escapeHtml(ROLE_LABELS[selectedRole])}</b> untuk menghasilkan dokumen/implementasi dari peran ini.</p>
        <p class="text-[11px] text-slate-400"><b>Brief:</b> ${escapeHtml(activeDetail.board.brief)}</p>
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
    renderStepper();
    renderViewer();
    renderEmptyThread(false);
    setBusyUi(false);
    return;
  }
  try {
    const detail = await invoke<SquadSessionDetail>("squad_get_session", { slug });
    const slugChanged = hydratedSlug !== detail.board.slug;
    activeDetail = detail;
    selectedRole = detail.board.activeStage;
    syncAskRole(selectedRole);
    renderSessionSelector();
    renderStepper();
    renderViewer();
    renderRoleAiConfig();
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
    document.getElementById("squad-create-form")?.classList.toggle("hidden");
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
    }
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
    const relFile =
      activeView === "canvas"
        ? `.darkdev/squad/${slug}/02_design_preview.html`
        : activeView === "decisions"
          ? `.darkdev/squad/${slug}/decisions.md`
          : activeView === "issues"
            ? `.darkdev/squad/${slug}/issues.json`
            : `.darkdev/squad/${slug}/${stage?.artifactFile ?? "01_prd.md"}`;
    await openFileInEditor(relFile, true);
    switchTab("editor");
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

  document.getElementById("squad-ask-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!activeDetail || isRunningStage) return;
    const roleEl = document.getElementById("squad-ask-role") as HTMLSelectElement | null;
    const inputEl = document.getElementById("squad-ask-input") as HTMLInputElement | null;
    if (!roleEl || !inputEl) return;

    const rawInput = inputEl.value.trim();
    if (!rawInput) return;

    const parsed = parseAskMention(rawInput, roleEl.value as SquadRole);
    if (!parsed.question) {
      if (parsed.mentioned) {
        syncAskRole(parsed.role);
        inputEl.value = "";
      }
      return;
    }

    const slug = activeDetail.board.slug;
    const role = parsed.role;
    const question = parsed.question;

    // Instant clear synchronously before awaiting IPC (AC-1)
    inputEl.value = "";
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
      finalizeActiveStreamBubble("Gagal");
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
  ]);
}

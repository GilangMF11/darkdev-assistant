import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  EVENT_SQUAD_STREAM,
  EVENT_SQUAD_UPDATE,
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
import { parseAskMention, parseDecisionsHistory } from "./squadChatHelpers";
import { escapeHtml, showToast, switchTab } from "./state";
import { refreshWorkspace } from "./workspace";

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
  buffer: string;
  el: HTMLElement;
  bodyEl: HTMLElement;
  statusEl: HTMLElement;
}

let sessions: SquadBoard[] = [];
let activeDetail: SquadSessionDetail | null = null;
let selectedRole: SquadRole = "pm";
let activeView: "artifact" | "decisions" | "issues" = "artifact";
let discoveredSkills: SquadSkillInfo[] = [];
let isRunningStage = false;
let hydratedSlug: string | null = null;
let activeStreamBubble: ActiveStreamBubble | null = null;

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
  activeStreamBubble = { key, buffer: "", ...created };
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
    statusEl.textContent = busy ? `Live @${liveRole ?? selectedRole} · ${modeTag}` : "Idle";
    statusEl.className = `shrink-0 font-mono text-[11px] ${busy ? "text-slate-100" : "text-slate-400"}`;
  }
  renderTopControls();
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
    if (btn.dataset.squadView === "issues") {
      btn.textContent = openIssueCount > 0 ? `Issues (${openIssueCount})` : "Issues";
    }
  });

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
    const allResolvedBanner =
      openIssueCount === 0
        ? `<div class="mb-2 rounded-lg border border-emerald-500/35 bg-emerald-950/25 px-3 py-2 text-xs text-emerald-200">Semua temuan (${activeDetail.issues.length}) telah terselesaikan.</div>`
        : "";
    body.innerHTML =
      allResolvedBanner +
      activeDetail.issues
        .map((iss) => {
          const resolved = iss.status !== "open";
          return `
        <div class="mb-2 rounded-lg border p-3 ${
          resolved
            ? "border-slate-800 bg-slate-900/40 text-slate-400"
            : "border-rose-500/35 bg-rose-950/20 text-rose-200"
        }">
          <div class="mb-1 flex items-center justify-between gap-2">
            <span class="font-mono text-[11px] font-semibold ${resolved ? "text-slate-300" : "text-rose-200"}">${escapeHtml(iss.id)} · ${escapeHtml(iss.title)}</span>
            <span class="rounded bg-slate-900 px-1.5 py-0.5 font-mono text-[10px] ${
              resolved ? "text-emerald-300" : "text-amber-300"
            }">${escapeHtml(iss.severity)} · ${escapeHtml(iss.status)}</span>
          </div>
          <p class="whitespace-pre-wrap text-[11px] ${resolved ? "text-slate-400" : "text-slate-200"}">${escapeHtml(iss.detail)}</p>
        </div>`;
        })
        .join("");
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
    ]);
    sessions = list;
    discoveredSkills = skills;
    renderSkillsDrawer();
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
      role === "engineer" ||
      role === "qa" ||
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
    document.getElementById("squad-config-drawer")?.classList.toggle("hidden");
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
      const view = btn.dataset.squadView as "artifact" | "decisions" | "issues" | undefined;
      if (view) {
        activeView = view;
        renderViewer();
      }
    });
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
    const modeEl = document.getElementById("squad-new-handoff-mode") as HTMLSelectElement | null;
    const maxLoopsEl = document.getElementById("squad-new-max-loops") as HTMLSelectElement | null;
    if (!titleEl || !presetEl || !briefEl) return;

    try {
      const board = await invoke<SquadBoard>("squad_create_session", {
        title: titleEl.value.trim(),
        brief: briefEl.value.trim(),
        preset: presetEl.value as SquadPreset,
        roleModels: null,
        roleSkills: null,
        handoffMode: (modeEl?.value as SquadHandoffMode) || "auto",
        maxRevisionLoops: maxLoopsEl ? Number(maxLoopsEl.value) : DEFAULT_MAX_LOOPS,
      });
      titleEl.value = "";
      briefEl.value = "";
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
      activeView === "decisions"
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

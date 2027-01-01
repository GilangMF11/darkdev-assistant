import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import {
  EVENT_TERMINAL_EXIT,
  EVENT_TERMINAL_OUTPUT,
  ProjectScript,
  TerminalAiAssistResult,
  TerminalExitPayload,
  TerminalOutputPayload,
  TerminalStatus,
} from "../types";
import { openFileAtLine } from "./editor";
import { openConfirmModal } from "./modals";
import {
  escapeHtml,
  normalizeWorkspacePath,
  showToast,
  studioState,
  triggerChatPromptImmediately,
} from "./state";
import {
  detectDangerousCommand,
  extractTerminalLinks,
  findMatchesInLines,
  formatDurationSeconds,
  getXtermTheme,
  hasTerminalErrorIndicator,
  parseOsc7Cwd,
  redactSensitiveOutput,
  resolveWorkspaceRelativePath,
  TerminalFindMatch,
} from "./terminalHelpers";

const MAX_TABS = 6;
const LONG_COMMAND_MS = 10_000;
const LONG_COMMAND_IDLE_MS = 1_200;

interface TerminalTab {
  sessionId: number;
  title: string;
  shell: string;
  cwd: string;
  running: boolean;
  lastHadError: boolean;
  term: Terminal;
  fitAddon: FitAddon;
  container: HTMLDivElement;
  commandStartedAt: number | null;
  idleTimer: number | null;
}

const tabs = new Map<number, TerminalTab>();
const pendingOutputBySession = new Map<number, string[]>();
const closedSessionIds = new Set<number>();
const exitedBeforeReady = new Map<number, number | null>();
let activeSessionId: number | null = null;
let tabCounter = 0;
let listenersBound = false;
let currentAiSuggestion: TerminalAiAssistResult | null = null;
let cachedScripts: ProjectScript[] | null = null;
let findMatches: TerminalFindMatch[] = [];
let findIdx = -1;
let resizeObserver: ResizeObserver | null = null;
let pendingLongNotification = false;

function shortCwdLabel(cwd: string): string {
  const clean = cwd.replace(/[\\/]+$/, "");
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts.slice(-2).join("/") || clean;
}

function shellBasename(shell: string): string {
  return shell.split(/[\\/]/).pop() || "shell";
}

function getActiveTab(): TerminalTab | null {
  if (activeSessionId === null) return null;
  return tabs.get(activeSessionId) ?? null;
}

export function isTerminalFocused(): boolean {
  const drawer = document.getElementById("terminal-drawer");
  const active = document.activeElement;
  return Boolean(drawer && active && drawer.contains(active));
}

function isDrawerHidden(): boolean {
  const drawer = document.getElementById("terminal-drawer");
  return !drawer || drawer.classList.contains("hidden");
}

function updateToggleDot(): void {
  const dot = document.getElementById("toggle-terminal-dot");
  if (!dot) return;
  const hidden = isDrawerHidden();
  dot.classList.remove("bg-emerald-400", "bg-slate-600", "bg-amber-400");
  if (pendingLongNotification && hidden) {
    dot.classList.add("bg-amber-400");
  } else if (!hidden) {
    dot.classList.add("bg-emerald-400");
  } else {
    dot.classList.add("bg-slate-600");
  }
}

function updateDiagnoseIndicator(): void {
  const dot = document.getElementById("term-diagnose-dot");
  if (!dot) return;
  const tab = getActiveTab();
  const hasSelection = Boolean(tab?.term.hasSelection());
  const shouldHighlight = Boolean(tab && (tab.lastHadError || hasSelection));
  dot.classList.toggle("hidden", !shouldHighlight);
}

export function appendTerminalLine(
  data: string,
  stream: "stdout" | "stderr" | "input" | "system" = "stdout"
): void {
  const tab = getActiveTab();
  if (!tab) return;
  const formatted = data.replace(/\r?\n/g, "\r\n");
  if (stream === "stderr") {
    tab.term.write(`\x1b[31m${formatted}\x1b[0m`);
  } else if (stream === "system") {
    tab.term.write(`\x1b[32m${formatted}\x1b[0m`);
  } else {
    tab.term.write(formatted);
  }
}

function updateTerminalBadge(status: TerminalStatus): void {
  const badge = document.getElementById("terminal-status-badge");
  const cwdEl = document.getElementById("terminal-cwd-label");
  if (cwdEl && status.cwd) {
    cwdEl.textContent = shortCwdLabel(status.cwd);
    cwdEl.title = status.cwd;
  }
  if (!badge) return;
  if (status.running) {
    badge.textContent = `Active (${shellBasename(status.shell)})`;
    badge.className =
      "shrink-0 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-0.5 font-mono text-[10px] text-[#4cc38a]";
  } else {
    badge.textContent = "Stopped";
    badge.className =
      "shrink-0 rounded-md border border-white/[0.08] bg-[#19191b] px-2 py-0.5 font-mono text-[10px] text-[#85858b]";
  }
}

function syncHeaderFromActiveTab(): void {
  const tab = getActiveTab();
  const emptyEl = document.getElementById("term-empty-state");
  if (!tab) {
    emptyEl?.classList.remove("hidden");
    updateTerminalBadge({ running: false, sessionId: null, cwd: "", shell: "shell" });
    updateDiagnoseIndicator();
    return;
  }
  emptyEl?.classList.add("hidden");
  updateTerminalBadge({
    running: tab.running,
    sessionId: tab.sessionId,
    cwd: tab.cwd,
    shell: tab.shell,
  });
  updateDiagnoseIndicator();
}

function renderTabStrip(): void {
  const strip = document.getElementById("terminal-tabs");
  const newBtn = document.getElementById("term-new-tab-btn") as HTMLButtonElement | null;
  if (newBtn) {
    newBtn.disabled = tabs.size >= MAX_TABS;
  }
  if (!strip) return;
  strip.innerHTML = "";

  for (const tab of tabs.values()) {
    const isActive = tab.sessionId === activeSessionId;
    const item = document.createElement("div");
    item.setAttribute("role", "tab");
    item.setAttribute("aria-selected", isActive ? "true" : "false");
    item.tabIndex = isActive ? 0 : -1;
    item.className = `group flex h-6 max-w-[144px] shrink-0 cursor-pointer items-center gap-1.5 rounded-md px-2 text-[11px] font-medium transition-colors duration-150 ${
      isActive ? "term-tab-active" : "text-[#85858b] hover:bg-[#19191b] hover:text-[#ededed]"
    }`;

    const dotClass = !tab.running
      ? "bg-[#85858b]"
      : tab.lastHadError
        ? "bg-[#e5484d]"
        : "bg-[#4cc38a]";

    item.innerHTML = `
      <span class="h-1.5 w-1.5 shrink-0 rounded-full ${dotClass}" aria-hidden="true"></span>
      <span class="truncate">${escapeHtml(tab.title)}</span>
      <button type="button" data-close-session="${tab.sessionId}" title="Close tab ${escapeHtml(tab.title)}" aria-label="Close tab ${escapeHtml(tab.title)}" class="ml-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded text-[#85858b] opacity-70 transition-colors duration-150 hover:bg-white/10 hover:text-[#ededed] group-hover:opacity-100"><svg class="pointer-events-none h-3 w-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg></button>
    `;

    item.addEventListener("click", (e) => {
      const target = e.target as HTMLElement | null;
      if (target?.dataset.closeSession) {
        e.stopPropagation();
        void closeTerminalTab(tab.sessionId);
        return;
      }
      selectTerminalTab(tab.sessionId);
    });

    item.addEventListener("keydown", (e) => {
      const ids = Array.from(tabs.keys());
      const idx = ids.indexOf(tab.sessionId);
      if (e.key === "ArrowRight" && ids.length > 1) {
        e.preventDefault();
        const nextId = ids[(idx + 1) % ids.length];
        if (nextId !== undefined) selectTerminalTab(nextId);
      } else if (e.key === "ArrowLeft" && ids.length > 1) {
        e.preventDefault();
        const prevId = ids[(idx - 1 + ids.length) % ids.length];
        if (prevId !== undefined) selectTerminalTab(prevId);
      }
    });

    strip.appendChild(item);
  }
}

function fitActiveTerminal(): void {
  const tab = getActiveTab();
  if (!tab || isDrawerHidden()) return;
  try {
    tab.fitAddon.fit();
    if (tab.running && tab.term.cols > 0 && tab.term.rows > 0) {
      void invoke("terminal_resize", {
        sessionId: tab.sessionId,
        cols: tab.term.cols,
        rows: tab.term.rows,
      });
    }
  } catch {
    // ignore transient layout measurements
  }
}

export function applyTerminalTheme(studioTheme: string): void {
  const palette = getXtermTheme(studioTheme);
  for (const tab of tabs.values()) {
    tab.term.options.theme = palette;
  }
}

function selectTerminalTab(sessionId: number): void {
  if (!tabs.has(sessionId)) return;
  activeSessionId = sessionId;
  for (const tab of tabs.values()) {
    tab.container.classList.toggle("hidden", tab.sessionId !== sessionId);
  }
  renderTabStrip();
  syncHeaderFromActiveTab();
  requestAnimationFrame(() => {
    fitActiveTerminal();
    getActiveTab()?.term.focus();
  });
}

async function confirmAndWriteCommand(
  tab: TerminalTab,
  command: string,
  execute: boolean
): Promise<boolean> {
  const check = detectDangerousCommand(command);
  if (check.dangerous) {
    const fallbackReason = execute
      ? "Perintah ini berpotensi merusak data."
      : "Teks yang ditempel mengandung perintah berisiko.";
    const ok = await openConfirmModal(
      "Konfirmasi Perintah Berisiko",
      `${check.reason ?? fallbackReason}\n\n${command}`,
      execute ? "Run Anyway" : "Paste Anyway"
    );
    if (!ok) {
      tab.term.focus();
      return false;
    }
  }

  if (execute) {
    tab.commandStartedAt = Date.now();
    tab.lastHadError = false;
    renderTabStrip();
    updateDiagnoseIndicator();
    const payload = `${command.replace(/[\r\n]+$/, "")}\r`;
    await invoke("terminal_write", { sessionId: tab.sessionId, input: payload });
  } else {
    // Use xterm.js paste() so shell bracketed paste mode (\x1b[200~...\x1b[201~) is respected
    tab.term.paste(command);
  }
  tab.term.focus();
  return true;
}

async function createTerminalTab(cwd: string | null = null): Promise<TerminalTab | null> {
  if (tabs.size >= MAX_TABS) {
    showToast(`Batas maksimal ${MAX_TABS} tab terminal per window tercapai.`, true);
    return null;
  }

  const viewport = document.getElementById("terminal-viewport");
  if (!viewport) return null;

  const container = document.createElement("div");
  container.className = "h-full w-full";
  viewport.appendChild(container);

  const term = new Terminal({
    scrollback: 2000,
    cursorBlink: true,
    fontSize: 12.5,
    lineHeight: 1.44,
    fontFamily:
      'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, "Liberation Mono", monospace',
    theme: getXtermTheme(studioState.studioPetSettings.studioTheme || "cyber-cyan"),
  });
  const fitAddon = new FitAddon();
  term.loadAddon(fitAddon);
  term.open(container);
  try {
    fitAddon.fit();
  } catch {
    // fallback to default cols/rows when drawer is hidden
  }

  let status: TerminalStatus;
  try {
    status = await invoke<TerminalStatus>("terminal_start", {
      cwd,
      cols: term.cols || 80,
      rows: term.rows || 24,
    });
  } catch (err) {
    term.dispose();
    container.remove();
    showToast(String(err), true);
    return null;
  }

  const sessionId = status.sessionId;
  if (!sessionId) {
    term.dispose();
    container.remove();
    return null;
  }

  tabCounter += 1;
  const tab: TerminalTab = {
    sessionId,
    title: `${shellBasename(status.shell)} ${tabCounter}`,
    shell: status.shell,
    cwd: status.cwd,
    running: status.running,
    lastHadError: false,
    term,
    fitAddon,
    container,
    commandStartedAt: null,
    idleTimer: null,
  };

  // Custom key handling: preserve Studio global shortcuts, Copy/Paste, Ctrl+C SIGINT vs Copy, Find & AI Assist
  term.attachCustomKeyEventHandler((event: KeyboardEvent) => {
    if (event.type !== "keydown") return true;
    const key = event.key.toLowerCase();
    const mod = event.metaKey || event.ctrlKey;

    // Pass global Studio shortcuts through to window listener
    if (mod && !event.shiftKey && (key === "j" || key === "b" || key === "s")) {
      return false;
    }
    if (mod && event.shiftKey && (key === "f" || key === "n")) {
      return false;
    }
    if (mod && !event.shiftKey && key === "f") {
      event.preventDefault();
      openTerminalFindBar();
      return false;
    }
    if (mod && !event.shiftKey && key === "k") {
      event.preventDefault();
      toggleAiAssistBar();
      return false;
    }
    // Copy selection on Cmd/Ctrl+C; if Ctrl+C without selection, let xterm send SIGINT (\x03)
    if (key === "c" && mod && !event.shiftKey) {
      if (term.hasSelection()) {
        event.preventDefault();
        void navigator.clipboard.writeText(term.getSelection()).catch(() => {});
        term.clearSelection();
        return false;
      }
      if (event.metaKey && !event.ctrlKey) {
        return false;
      }
      return true;
    }
    // Paste with Dangerous Command Guard
    if (key === "v" && mod && !event.shiftKey) {
      event.preventDefault();
      void navigator.clipboard
        .readText()
        .then((text) => {
          if (text) void confirmAndWriteCommand(tab, text, false);
        })
        .catch(() => {});
      return false;
    }
    return true;
  });

  // Intercept DOM paste (right-click, Edit -> Paste, Shift+Insert) through Dangerous Command Guard
  container.addEventListener(
    "paste",
    (event: ClipboardEvent) => {
      const text = event.clipboardData?.getData("text");
      if (!text) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      void confirmAndWriteCommand(tab, text, false);
    },
    true
  );

  // ponytail: native xterm registerLinkProvider for file:line:col & URLs without @xterm/addon-web-links
  term.registerLinkProvider({
    provideLinks(lineNumber, callback) {
      const lineObj = term.buffer.active.getLine(lineNumber - 1);
      if (!lineObj) {
        callback(undefined);
        return;
      }
      const text = lineObj.translateToString(true);
      const found = extractTerminalLinks(text);
      if (found.length === 0) {
        callback(undefined);
        return;
      }
      callback(
        found.map((link) => ({
          range: {
            start: { x: link.startCol, y: lineNumber },
            end: { x: link.endCol, y: lineNumber },
          },
          text: link.text,
          activate: () => {
            if (link.kind === "url") {
              void invoke("terminal_open_url", { url: link.text }).catch((err) =>
                showToast(String(err), true)
              );
            } else if (link.filePath) {
              const rel = resolveWorkspaceRelativePath(
                link.filePath,
                normalizeWorkspacePath(studioState.activeWorkspaceRoot),
                tab.cwd
              );
              void openFileAtLine(rel, link.line ?? 1);
            }
          },
        }))
      );
    },
  });

  term.onData((data) => {
    if (!tab.running) return;
    if (data.includes("\r") || data.includes("\n")) {
      tab.commandStartedAt = Date.now();
      tab.lastHadError = false;
      updateDiagnoseIndicator();
    }
    void invoke("terminal_write", { sessionId: tab.sessionId, input: data }).catch(() => {});
  });

  term.onSelectionChange(() => {
    updateDiagnoseIndicator();
  });

  tabs.set(sessionId, tab);
  const buffered = pendingOutputBySession.get(sessionId);
  if (buffered) {
    pendingOutputBySession.delete(sessionId);
    for (const chunk of buffered) {
      handleTabOutput(tab, chunk);
    }
  }
  if (exitedBeforeReady.has(sessionId)) {
    const earlyCode = exitedBeforeReady.get(sessionId) ?? null;
    exitedBeforeReady.delete(sessionId);
    applyTabExit(tab, earlyCode);
  }
  selectTerminalTab(sessionId);
  return tab;
}

export async function ensureActiveTerminalTab(): Promise<void> {
  const active = getActiveTab();
  if (!active || !active.running) {
    await createTerminalTab(null);
  }
}

async function closeTerminalTab(sessionId: number): Promise<void> {
  const tab = tabs.get(sessionId);
  if (!tab) return;
  if (tab.idleTimer !== null) window.clearTimeout(tab.idleTimer);
  if (closedSessionIds.size > 64) closedSessionIds.clear();
  closedSessionIds.add(sessionId);
  pendingOutputBySession.delete(sessionId);
  exitedBeforeReady.delete(sessionId);
  tabs.delete(sessionId);
  tab.term.dispose();
  tab.container.remove();
  await invoke("terminal_kill", { sessionId }).catch(() => {});

  if (activeSessionId === sessionId) {
    const remaining = Array.from(tabs.keys());
    const nextId = remaining[remaining.length - 1] ?? null;
    if (nextId !== null) {
      selectTerminalTab(nextId);
    } else {
      activeSessionId = null;
      renderTabStrip();
      syncHeaderFromActiveTab();
    }
  } else {
    renderTabStrip();
  }
}

// ponytail: heuristic long-command completion detection (>= 10s + 1.2s output idle) without shell RC injection
function maybeNotifyLongCommandDone(tab: TerminalTab, failed: boolean): void {
  if (tab.commandStartedAt === null) return;
  const elapsed = Date.now() - tab.commandStartedAt;
  tab.commandStartedAt = null;
  if (elapsed < LONG_COMMAND_MS) return;

  const shouldNotify = isDrawerHidden() || tab.sessionId !== activeSessionId;
  if (!shouldNotify) return;

  const dur = formatDurationSeconds(elapsed);
  pendingLongNotification = true;
  updateToggleDot();
  showToast(
    failed ? `Perintah gagal (${dur}) — ${tab.title}` : `Perintah selesai (${dur}) — ${tab.title}`,
    failed
  );
}

// --- Smart Assist: AI Command Assist ---

function closeAiAssistBar(focusTerm = true): void {
  const bar = document.getElementById("term-ai-bar");
  const btn = document.getElementById("term-ai-btn");
  bar?.classList.add("hidden");
  btn?.setAttribute("aria-expanded", "false");
  if (focusTerm) {
    requestAnimationFrame(() => {
      fitActiveTerminal();
      getActiveTab()?.term.focus();
    });
  }
}

export function toggleAiAssistBar(): void {
  const bar = document.getElementById("term-ai-bar");
  const btn = document.getElementById("term-ai-btn");
  if (!bar) return;
  const isHidden = bar.classList.contains("hidden");
  if (isHidden) {
    if (isDrawerHidden()) toggleTerminalDrawer();
    bar.classList.remove("hidden");
    btn?.setAttribute("aria-expanded", "true");
    requestAnimationFrame(() => {
      fitActiveTerminal();
      const input = document.getElementById("term-ai-input") as HTMLInputElement | null;
      input?.focus();
      input?.select();
    });
  } else {
    closeAiAssistBar(true);
  }
}

async function submitAiAssist(): Promise<void> {
  const input = document.getElementById("term-ai-input") as HTMLInputElement | null;
  const submitBtn = document.getElementById("term-ai-submit") as HTMLButtonElement | null;
  const errBox = document.getElementById("term-ai-error");
  const errText = document.getElementById("term-ai-error-text");
  const preview = document.getElementById("term-ai-preview");
  const cmdEl = document.getElementById("term-ai-cmd");
  const explEl = document.getElementById("term-ai-expl");
  if (!input || !submitBtn) return;

  const instruction = input.value.trim();
  if (!instruction) return;

  input.disabled = true;
  submitBtn.disabled = true;
  submitBtn.textContent = "Generating";
  errBox?.classList.add("hidden");
  errBox?.classList.remove("flex");
  preview?.classList.add("hidden");
  currentAiSuggestion = null;

  const tab = getActiveTab();
  const providerSel = document.getElementById("chat-provider-select") as HTMLSelectElement | null;
  const provider = providerSel?.value || null;

  try {
    const safeInstruction = redactSensitiveOutput(instruction);
    const res = await invoke<TerminalAiAssistResult>("terminal_ai_assist", {
      instruction: safeInstruction,
      cwd: tab?.cwd || studioState.activeWorkspaceRoot || "",
      shell: tab?.shell || "shell",
      provider,
    });
    currentAiSuggestion = res;
    if (cmdEl) cmdEl.textContent = res.command;
    if (explEl) explEl.textContent = res.explanation || "Command ready to review";
    preview?.classList.remove("hidden");
    requestAnimationFrame(() => fitActiveTerminal());
  } catch (err) {
    if (errText) errText.textContent = String(err);
    errBox?.classList.remove("hidden");
    errBox?.classList.add("flex");
  } finally {
    input.disabled = false;
    submitBtn.disabled = false;
    submitBtn.textContent = "Generate";
  }
}

// --- Smart Assist: Quick Project Scripts ---

function closeScriptsPopover(): void {
  const pop = document.getElementById("term-scripts-popover");
  const btn = document.getElementById("term-scripts-btn");
  pop?.classList.add("hidden");
  btn?.setAttribute("aria-expanded", "false");
}

async function renderScriptsPopover(forceReload = false): Promise<void> {
  const pop = document.getElementById("term-scripts-popover");
  if (!pop) return;
  if (!cachedScripts || forceReload) {
    pop.innerHTML = `<div class="px-2 py-2 text-[11px] text-[#85858b]">Loading project scripts</div>`;
    try {
      cachedScripts = await invoke<ProjectScript[]>("terminal_project_scripts");
    } catch {
      pop.innerHTML = `<div class="px-2 py-2 text-[11px] text-[#e5484d]">Failed to read project scripts</div>`;
      return;
    }
  }

  if (cachedScripts.length === 0) {
    pop.innerHTML = `<div class="px-2 py-2 text-[11px] text-[#85858b]">No project scripts detected (package.json, Cargo.toml, Makefile)</div>`;
    return;
  }

  pop.innerHTML = "";
  const grouped = new Map<string, ProjectScript[]>();
  for (const sc of cachedScripts) {
    const list = grouped.get(sc.source) ?? [];
    list.push(sc);
    grouped.set(sc.source, list);
  }

  for (const [source, list] of grouped.entries()) {
    const hdr = document.createElement("div");
    hdr.className = "px-2 py-1 text-[10px] font-medium text-slate-400";
    hdr.textContent = source;
    pop.appendChild(hdr);

    for (const sc of list) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.setAttribute("role", "menuitem");
      btn.className =
        "flex h-7 w-full items-center justify-between gap-2 rounded px-2 text-left text-[11px] hover:bg-white/[0.08]";
      btn.innerHTML = `
        <span class="truncate font-medium text-slate-100">${escapeHtml(sc.name)}</span>
        <span class="max-w-[140px] truncate font-mono text-[10px] text-slate-400">${escapeHtml(sc.command)}</span>
      `;
      btn.addEventListener("click", async () => {
        closeScriptsPopover();
        let tab = getActiveTab();
        if (!tab || !tab.running) {
          tab = await createTerminalTab(null);
        }
        if (tab) {
          await confirmAndWriteCommand(tab, sc.command, true);
        }
      });
      pop.appendChild(btn);
    }
  }
}

// --- Smart Assist: One-Click Error Diagnosis ---

function collectTerminalBufferLines(tab: TerminalTab): string[] {
  const buf = tab.term.buffer.active;
  const lines: string[] = [];
  for (let i = 0; i < buf.length; i++) {
    const line = buf.getLine(i);
    if (line) lines.push(line.translateToString(true));
  }
  return lines;
}

function triggerErrorDiagnosis(): void {
  const tab = getActiveTab();
  if (!tab) {
    showToast("Belum ada output terminal untuk didiagnosa.");
    return;
  }

  const selected = tab.term.getSelection().trim();
  let rawExcerpt = selected;
  if (!rawExcerpt) {
    const lines = collectTerminalBufferLines(tab).filter((l) => l.trim().length > 0);
    rawExcerpt = lines.slice(-80).join("\n");
  }

  const safeExcerpt = redactSensitiveOutput(rawExcerpt).trim();
  if (!safeExcerpt) {
    showToast("Belum ada output terminal untuk didiagnosa.");
    return;
  }

  const prompt =
    `Tolong diagnosa error / output terminal berikut di workspace (${tab.cwd}). ` +
    `Jelaskan akar masalah secara ringkas dan berikan saran perintah atau perbaikan kode yang spesifik:\n\n` +
    `\`\`\`text\n${safeExcerpt}\n\`\`\``;

  triggerChatPromptImmediately(prompt);
  showToast("Log error dikirim ke Darkdev Chat");
}

// --- Local Find Bar (Cmd/Ctrl+F inside terminal) ---

function updateFindUi(): void {
  const countEl = document.getElementById("term-find-count");
  const input = document.getElementById("term-find-input");
  const query = input instanceof HTMLInputElement ? input.value.trim() : "";

  if (!query) {
    if (countEl) {
      countEl.textContent = "";
      countEl.className = "shrink-0 px-1 font-mono text-[10px] text-slate-400";
    }
    input?.classList.remove("border-rose-500/50");
    return;
  }

  if (findMatches.length === 0) {
    if (countEl) {
      countEl.textContent = "0/0";
      countEl.className = "shrink-0 px-1 font-mono text-[10px] text-rose-300";
    }
    input?.classList.add("border-rose-500/50");
    return;
  }

  input?.classList.remove("border-rose-500/50");
  if (countEl) {
    countEl.textContent = `${findIdx + 1}/${findMatches.length}`;
    countEl.className = "shrink-0 px-1 font-mono text-[10px] text-slate-300";
  }

  const tab = getActiveTab();
  const match = findMatches[findIdx];
  if (tab && match) {
    tab.term.scrollToLine(Math.max(0, match.row - 2));
    tab.term.select(match.col, match.row, match.length);
  }
}

function runTerminalFind(query: string): void {
  const tab = getActiveTab();
  if (!tab || !query.trim()) {
    findMatches = [];
    findIdx = -1;
    updateFindUi();
    return;
  }
  const lines = collectTerminalBufferLines(tab);
  findMatches = findMatchesInLines(lines, query);
  findIdx = findMatches.length > 0 ? findMatches.length - 1 : -1;
  updateFindUi();
}

export function openTerminalFindBar(): void {
  if (isDrawerHidden()) toggleTerminalDrawer();
  const bar = document.getElementById("term-find-bar");
  const input = document.getElementById("term-find-input") as HTMLInputElement | null;
  bar?.classList.remove("hidden");
  input?.focus();
  input?.select();
}

function closeTerminalFindBar(): void {
  const bar = document.getElementById("term-find-bar");
  bar?.classList.add("hidden");
  findMatches = [];
  findIdx = -1;
  getActiveTab()?.term.focus();
}

// --- Drawer Toggle & Lifecycle ---

export function toggleTerminalDrawer(): void {
  const drawer = document.getElementById("terminal-drawer");
  const resizer = document.getElementById("terminal-resizer");
  const btn = document.getElementById("toggle-terminal-btn");
  if (!drawer) return;
  const isNowHidden = drawer.classList.toggle("hidden");
  resizer?.classList.toggle("hidden", isNowHidden);
  if (!isNowHidden) {
    pendingLongNotification = false;
    requestAnimationFrame(() => {
      fitActiveTerminal();
      getActiveTab()?.term.focus();
    });
  }
  if (btn) {
    btn.setAttribute("aria-pressed", isNowHidden ? "false" : "true");
    btn.classList.toggle("text-white", !isNowHidden);
    btn.classList.toggle("text-slate-400", isNowHidden);
  }
  updateToggleDot();
}

export async function resetTerminalForWorkspace(cwd: string | null): Promise<void> {
  cachedScripts = null;
  closeScriptsPopover();
  for (const tab of Array.from(tabs.values())) {
    if (closedSessionIds.size > 64) closedSessionIds.clear();
    closedSessionIds.add(tab.sessionId);
    if (tab.idleTimer !== null) window.clearTimeout(tab.idleTimer);
    tab.term.dispose();
    tab.container.remove();
  }
  tabs.clear();
  pendingOutputBySession.clear();
  exitedBeforeReady.clear();
  activeSessionId = null;
  tabCounter = 0;
  await invoke("terminal_kill", { sessionId: null }).catch(() => {});
  await createTerminalTab(cwd);
}

function handleTabOutput(tab: TerminalTab, data: string): void {
  const nextCwd = parseOsc7Cwd(data);
  if (nextCwd && nextCwd !== tab.cwd) {
    tab.cwd = nextCwd;
    if (tab.sessionId === activeSessionId) {
      syncHeaderFromActiveTab();
    }
  }

  if (!tab.lastHadError && hasTerminalErrorIndicator(data)) {
    tab.lastHadError = true;
    renderTabStrip();
    if (tab.sessionId === activeSessionId) updateDiagnoseIndicator();
  }

  tab.term.write(data);

  if (tab.commandStartedAt !== null) {
    if (tab.idleTimer !== null) window.clearTimeout(tab.idleTimer);
    tab.idleTimer = window.setTimeout(() => {
      tab.idleTimer = null;
      maybeNotifyLongCommandDone(tab, tab.lastHadError);
    }, LONG_COMMAND_IDLE_MS);
  }
}

function applyTabExit(tab: TerminalTab, code: number | null): void {
  if (!tab.running) return;
  if (tab.idleTimer !== null) {
    window.clearTimeout(tab.idleTimer);
    tab.idleTimer = null;
  }
  tab.running = false;
  tab.term.write("\r\n\x1b[90m[Sesi terminal berakhir]\x1b[0m\r\n");
  maybeNotifyLongCommandDone(tab, code !== 0 && code !== null);
  renderTabStrip();
  if (tab.sessionId === activeSessionId) {
    syncHeaderFromActiveTab();
  }
}

export async function initTerminal(): Promise<void> {
  if (!listenersBound) {
    listenersBound = true;

    await listen<TerminalOutputPayload>(EVENT_TERMINAL_OUTPUT, (event) => {
      const { sessionId, data } = event.payload;
      if (closedSessionIds.has(sessionId)) return;
      const tab = tabs.get(sessionId);
      if (!tab) {
        const queue = pendingOutputBySession.get(sessionId) ?? [];
        if (queue.length < 64) {
          queue.push(data);
          pendingOutputBySession.set(sessionId, queue);
        }
        return;
      }
      handleTabOutput(tab, data);
    });

    await listen<TerminalExitPayload>(EVENT_TERMINAL_EXIT, (event) => {
      const { sessionId, code } = event.payload;
      if (closedSessionIds.has(sessionId)) {
        closedSessionIds.delete(sessionId);
        pendingOutputBySession.delete(sessionId);
        exitedBeforeReady.delete(sessionId);
        return;
      }
      const tab = tabs.get(sessionId);
      if (!tab) {
        exitedBeforeReady.set(sessionId, code);
        return;
      }
      applyTabExit(tab, code);
    });
  }

  const viewport = document.getElementById("terminal-viewport");
  if (viewport && !resizeObserver) {
    resizeObserver = new ResizeObserver(() => fitActiveTerminal());
    resizeObserver.observe(viewport);
  }

  if (tabs.size === 0) {
    await createTerminalTab(null);
  }
}

export function setupTerminalEvents(): void {
  document.getElementById("toggle-terminal-btn")?.addEventListener("click", () => {
    toggleTerminalDrawer();
  });

  // Draggable up/down resizer between Editor and Terminal drawer
  const resizerEl = document.getElementById("terminal-resizer");
  const drawerEl = document.getElementById("terminal-drawer");
  if (resizerEl && drawerEl) {
    resizerEl.addEventListener("pointerdown", (startEvent) => {
      startEvent.preventDefault();
      resizerEl.classList.add("dragging");
      const startY = startEvent.clientY;
      const startHeight = drawerEl.getBoundingClientRect().height;
      const maxHeight = Math.max(220, window.innerHeight * 0.72);

      const onMove = (moveEvent: PointerEvent) => {
        const delta = startY - moveEvent.clientY;
        const nextHeight = Math.max(120, Math.min(maxHeight, startHeight + delta));
        drawerEl.style.height = `${Math.round(nextHeight)}px`;
        fitActiveTerminal();
      };

      const onUp = () => {
        resizerEl.classList.remove("dragging");
        fitActiveTerminal();
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    });
  }

  document.getElementById("term-new-tab-btn")?.addEventListener("click", () => {
    void createTerminalTab(null);
  });

  document.getElementById("term-empty-start-btn")?.addEventListener("click", () => {
    void createTerminalTab(null);
  });

  document.getElementById("term-start-btn")?.addEventListener("click", async () => {
    const active = getActiveTab();
    if (active) {
      const cwd = active.cwd;
      await closeTerminalTab(active.sessionId);
      await createTerminalTab(cwd);
    } else {
      await createTerminalTab(null);
    }
  });

  document.getElementById("term-stop-btn")?.addEventListener("click", async () => {
    const active = getActiveTab();
    if (!active || !active.running) return;
    await invoke("terminal_kill", { sessionId: active.sessionId }).catch(() => {});
  });

  document.getElementById("term-clear-btn")?.addEventListener("click", () => {
    getActiveTab()?.term.clear();
  });

  // Smart Assist: AI Command Assist
  document.getElementById("term-ai-btn")?.addEventListener("click", () => {
    toggleAiAssistBar();
  });

  document.getElementById("term-ai-close")?.addEventListener("click", () => {
    closeAiAssistBar(true);
  });

  document.getElementById("term-ai-form")?.addEventListener("submit", (e) => {
    e.preventDefault();
    void submitAiAssist();
  });

  document.getElementById("term-ai-retry")?.addEventListener("click", () => {
    void submitAiAssist();
  });

  document.getElementById("term-ai-input")?.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      closeAiAssistBar(true);
    }
  });

  document.getElementById("term-ai-insert")?.addEventListener("click", async () => {
    if (!currentAiSuggestion) return;
    const singleLine = currentAiSuggestion.command.replace(/[\r\n]+/g, " ").trim();
    if (!singleLine) return;
    let tab = getActiveTab();
    if (!tab || !tab.running) tab = await createTerminalTab(null);
    if (!tab) return;
    const pasted = await confirmAndWriteCommand(tab, singleLine, false);
    if (pasted) closeAiAssistBar(true);
  });

  document.getElementById("term-ai-run")?.addEventListener("click", async () => {
    if (!currentAiSuggestion) return;
    let tab = getActiveTab();
    if (!tab || !tab.running) tab = await createTerminalTab(null);
    if (!tab) return;
    const sent = await confirmAndWriteCommand(tab, currentAiSuggestion.command, true);
    if (sent) closeAiAssistBar(true);
  });

  // Smart Assist: Quick Project Scripts popover
  const scriptsBtn = document.getElementById("term-scripts-btn");
  const scriptsPop = document.getElementById("term-scripts-popover");
  scriptsBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    if (!scriptsPop) return;
    const isHidden = scriptsPop.classList.contains("hidden");
    if (isHidden) {
      scriptsPop.classList.remove("hidden");
      scriptsBtn.setAttribute("aria-expanded", "true");
      void renderScriptsPopover(false);
    } else {
      closeScriptsPopover();
    }
  });

  document.addEventListener("click", (e) => {
    if (!scriptsPop || scriptsPop.classList.contains("hidden")) return;
    const target = e.target as Node | null;
    if (target && !scriptsPop.contains(target) && !scriptsBtn?.contains(target)) {
      closeScriptsPopover();
    }
  });

  // Smart Assist: One-Click Error Diagnosis
  document.getElementById("term-diagnose-btn")?.addEventListener("click", () => {
    triggerErrorDiagnosis();
  });

  // Local Find Bar
  document.getElementById("term-find-btn")?.addEventListener("click", () => {
    openTerminalFindBar();
  });

  const findInput = document.getElementById("term-find-input");
  if (findInput instanceof HTMLInputElement) {
    findInput.addEventListener("input", () => runTerminalFind(findInput.value));
    findInput.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        closeTerminalFindBar();
      } else if (e.key === "Enter" && findMatches.length > 0) {
        e.preventDefault();
        findIdx = e.shiftKey
          ? (findIdx - 1 + findMatches.length) % findMatches.length
          : (findIdx + 1) % findMatches.length;
        updateFindUi();
      }
    });
  }

  document.getElementById("term-find-prev")?.addEventListener("click", () => {
    if (findMatches.length === 0) return;
    findIdx = (findIdx - 1 + findMatches.length) % findMatches.length;
    updateFindUi();
  });

  document.getElementById("term-find-next")?.addEventListener("click", () => {
    if (findMatches.length === 0) return;
    findIdx = (findIdx + 1) % findMatches.length;
    updateFindUi();
  });

  document.getElementById("term-find-close")?.addEventListener("click", () => {
    closeTerminalFindBar();
  });
}

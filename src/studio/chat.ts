import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  ActivityChangedPayload,
  AgentLogEntry,
  AgyModelInfo,
  AiConfig,
  ApprovalRequestPayload,
  ChatStreamPayload,
  CopilotAuthStatus,
  EVENT_ACTIVITY_CHANGED,
  EVENT_AGENT_APPROVAL,
  EVENT_AGENT_LOG,
  EVENT_CHAT_STREAM,
  StudioChatMessage,
  WorkspaceEntry,
} from "../types";
import { reloadOpenTabsFromDisk } from "./editor";
import { openApprovalModal, openConfirmModal, openPromptModal } from "./modals";
import { escapeHtml, showToast, studioState } from "./state";
import { applyWorkspaceSwitch, refreshWorkspace } from "./workspace";

interface SlashPromptTemplate {
  command: string;
  label: string;
  template: string;
}

const CUSTOM_PROMPTS_STORAGE_KEY = "darkdev.customSlashPrompts.v1";

const DEFAULT_SLASH_PROMPTS: SlashPromptTemplate[] = [
  {
    command: "/review",
    label: "/review",
    template:
      "Lakukan code review mendalam untuk file aktif/workspace: soroti potensi bug, edge case, performa, dan saran perbaikan konkret.",
  },
  {
    command: "/test",
    label: "/test",
    template:
      "Buatkan unit test yang komprehensif (termasuk happy path dan edge case) untuk kode pada file aktif.",
  },
  {
    command: "/explain",
    label: "/explain",
    template:
      "Jelaskan alur kerja, arsitektur, dan tanggung jawab utama kode pada file aktif secara ringkas dan terstruktur.",
  },
  {
    command: "/security",
    label: "/security",
    template:
      "Audit keamanan kode pada file aktif: periksa validasi input, path traversal, injeksi, dan potensi kebocoran kredensial.",
  },
  {
    command: "/docs",
    label: "/docs",
    template:
      "Buatkan dokumentasi ringkas (docstring/komentar & contoh penggunaan) untuk fungsi-fungsi utama pada file aktif.",
  },
];

function modelPlaceholderForProvider(provider: string): string {
  if (provider === "antigravity") {
    return "Kosongkan = model default Antigravity (agy)";
  }
  if (provider === "copilot") {
    return "Kosongkan = default Copilot (mis. claude-sonnet-4.5 / gpt-5)";
  }
  return "Model (opsional, mis. gpt-4o-mini / llama3.2)";
}

export async function refreshCopilotAuthStatus(showFeedback = false): Promise<void> {
  const badge = document.getElementById("copilot-auth-badge");
  const detail = document.getElementById("copilot-auth-detail");
  if (badge) {
    badge.textContent = "Memeriksa...";
    badge.className =
      "shrink-0 rounded-full border border-slate-600 bg-slate-800 px-2 py-0.5 text-[10px] font-semibold text-slate-300";
  }
  try {
    const status = await invoke<CopilotAuthStatus>("copilot_auth_status");
    if (badge) {
      if (status.installed && status.authenticated) {
        badge.textContent = status.account ? `Login: ${status.account}` : "Terautentikasi";
        badge.className =
          "shrink-0 rounded-full border border-emerald-500/50 bg-emerald-500/20 px-2 py-0.5 text-[10px] font-semibold text-emerald-200";
      } else if (status.installed) {
        badge.textContent = "Belum Login";
        badge.className =
          "shrink-0 rounded-full border border-amber-500/50 bg-amber-500/20 px-2 py-0.5 text-[10px] font-semibold text-amber-200";
      } else {
        badge.textContent = "CLI Belum Terpasang";
        badge.className =
          "shrink-0 rounded-full border border-rose-500/50 bg-rose-500/20 px-2 py-0.5 text-[10px] font-semibold text-rose-200";
      }
    }
    if (detail) {
      const ver = status.version ? ` (${status.version})` : "";
      detail.textContent = `${status.detail}${ver}`;
    }
    if (showFeedback) {
      showToast(status.detail, !status.installed || !status.authenticated);
    }
  } catch (err) {
    if (detail) detail.textContent = String(err);
    if (showFeedback) showToast(String(err), true);
  }
}

let cachedAgyModels: AgyModelInfo[] | null = null;
let loadingAgyModels = false;

function renderAgyModelOptions(models: AgyModelInfo[], selectedId: string): void {
  const select = document.getElementById("agy-model-select") as HTMLSelectElement | null;
  if (!select) return;
  select.innerHTML = "";

  const defaultOpt = document.createElement("option");
  defaultOpt.value = "";
  defaultOpt.textContent = "Default Antigravity (otomatis)";
  select.appendChild(defaultOpt);

  for (const m of models) {
    const opt = document.createElement("option");
    opt.value = m.id;
    opt.textContent = m.label !== m.id ? `${m.label} (${m.id})` : m.id;
    select.appendChild(opt);
  }

  if (selectedId && !models.some((m) => m.id === selectedId)) {
    const customOpt = document.createElement("option");
    customOpt.value = selectedId;
    customOpt.textContent = `${selectedId} (tersimpan)`;
    select.appendChild(customOpt);
  }
  select.value = selectedId;
}

async function loadAgyModels(forceRefresh = false): Promise<void> {
  const select = document.getElementById("agy-model-select") as HTMLSelectElement | null;
  const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
  const selectedId = modelInput?.value.trim() || studioState.aiConfig?.llmModel || "";

  if (!forceRefresh && cachedAgyModels) {
    renderAgyModelOptions(cachedAgyModels, selectedId);
    return;
  }
  if (loadingAgyModels) return;
  loadingAgyModels = true;

  if (select) {
    select.disabled = true;
    select.innerHTML = '<option value="">Memuat daftar model agy...</option>';
  }
  try {
    const models = await invoke<AgyModelInfo[]>("agy_list_models");
    cachedAgyModels = models;
    renderAgyModelOptions(models, selectedId);
    if (forceRefresh) {
      showToast(`Berhasil memuat ${models.length} model Antigravity.`);
    }
  } catch (err) {
    renderAgyModelOptions(cachedAgyModels ?? [], selectedId);
    showToast(`Gagal memuat model Antigravity: ${String(err)}`, true);
  } finally {
    loadingAgyModels = false;
    if (select) select.disabled = false;
  }
}

function syncModelPickerForProvider(provider: string): void {
  const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
  const agyWrap = document.getElementById("agy-model-wrap");
  const isAgy = provider === "antigravity";

  modelInput?.classList.toggle("hidden", isAgy);
  if (agyWrap) {
    agyWrap.classList.toggle("hidden", !isAgy);
    agyWrap.classList.toggle("flex", isAgy);
  }
  if (isAgy) {
    void loadAgyModels(false);
  }
}

function syncCopilotAuthBarVisibility(provider: string): void {
  const bar = document.getElementById("copilot-auth-bar");
  if (!bar) return;
  const show = provider === "copilot";
  bar.classList.toggle("hidden", !show);
  bar.classList.toggle("flex", show);
  if (show) {
    void refreshCopilotAuthStatus(false);
  }
}

export function applyAiConfigToUi(cfg: AiConfig): void {
  studioState.aiConfig = cfg;
  const sel = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
  const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
  const gemKey = document.getElementById("gemini-key-input") as HTMLInputElement | null;
  const antKey = document.getElementById("anthropic-key-input") as HTMLInputElement | null;
  const oaiKey = document.getElementById("openai-key-input") as HTMLInputElement | null;
  const ollamaUrl = document.getElementById("ollama-url-input") as HTMLInputElement | null;
  const wsInput = document.getElementById("studio-workspace-input") as HTMLInputElement | null;

  const provider = cfg.llmProvider || "gemini";
  if (sel) sel.value = provider;
  if (modelInput) {
    modelInput.value = provider === "gemini" ? cfg.geminiModel || "" : cfg.llmModel || "";
    modelInput.placeholder = modelPlaceholderForProvider(provider);
  }
  syncModelPickerForProvider(provider);
  syncCopilotAuthBarVisibility(provider);
  if (gemKey) gemKey.value = cfg.geminiApiKey || "";
  if (antKey) antKey.value = cfg.anthropicApiKey || "";
  if (oaiKey) oaiKey.value = cfg.openaiApiKey || "";
  if (ollamaUrl) ollamaUrl.value = cfg.ollamaBaseUrl || "http://localhost:11434";
  if (wsInput) wsInput.value = cfg.workspaceRoot || "";
}

export async function loadAiProviderConfig(): Promise<void> {
  try {
    const cfg = await invoke<AiConfig>("get_ai_config");
    applyAiConfigToUi(cfg);
  } catch (err) {
    showToast(`Gagal memuat konfigurasi AI: ${String(err)}`, true);
  }
}

export function appendChatMessage(
  role: "user" | "assistant" | "error",
  text: string,
  timestamp?: string
): HTMLDivElement | null {
  const container = document.getElementById("chat-messages");
  if (!container) return null;
  const bubble = document.createElement("div");
  if (role === "user") {
    bubble.className =
      "ml-auto max-w-[85%] whitespace-pre-wrap rounded-lg border border-slate-700 bg-slate-800/90 p-2.5 text-xs text-slate-100";
    // ponytail: inline regex highlight for @file/folder tags on escaped HTML
    bubble.innerHTML = escapeHtml(text).replace(
      /(^|[\s(\["'])(@[^\s@,;)\]}"'`]+)/g,
      '$1<span class="rounded bg-cyan-500/20 px-1 font-mono text-cyan-200">$2</span>'
    );
  } else if (role === "error") {
    bubble.className =
      "max-w-[90%] whitespace-pre-wrap rounded-lg border border-rose-500/40 bg-rose-500/15 p-2.5 text-xs text-rose-200";
    bubble.textContent = text;
  } else {
    bubble.className =
      "group relative max-w-[90%] rounded-lg border border-cyan-500/30 bg-slate-900/90 p-2.5 text-xs leading-relaxed text-cyan-50";
    bubble.dataset.rawMarkdown = text;
    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.dataset.copyMsg = "1";
    copyBtn.title = "Salin jawaban";
    copyBtn.textContent = "Salin";
    copyBtn.className =
      "btn-neutral float-right ml-2 mb-1 rounded px-1.5 py-0.5 text-[10px] opacity-60 transition group-hover:opacity-100";
    const body = document.createElement("div");
    body.className = "chat-md-body";
    body.innerHTML = renderMarkdownToHtml(text);
    bubble.appendChild(copyBtn);
    bubble.appendChild(body);
  }
  if (timestamp) {
    bubble.title = timestamp;
  }
  container.appendChild(bubble);
  container.scrollTop = container.scrollHeight;
  return bubble;
}

function setAssistantBubbleMarkdown(bubble: HTMLDivElement, markdown: string): void {
  bubble.dataset.rawMarkdown = markdown;
  const body = bubble.querySelector(".chat-md-body");
  if (body) {
    body.innerHTML = renderMarkdownToHtml(markdown);
  } else {
    bubble.innerHTML = renderMarkdownToHtml(markdown);
  }
}

function loadSlashPrompts(): SlashPromptTemplate[] {
  try {
    const raw = window.localStorage.getItem(CUSTOM_PROMPTS_STORAGE_KEY);
    const custom: SlashPromptTemplate[] = raw ? JSON.parse(raw) : [];
    return [...DEFAULT_SLASH_PROMPTS, ...custom];
  } catch {
    return [...DEFAULT_SLASH_PROMPTS];
  }
}

function saveCustomSlashPrompt(item: SlashPromptTemplate): void {
  try {
    const raw = window.localStorage.getItem(CUSTOM_PROMPTS_STORAGE_KEY);
    const existing: SlashPromptTemplate[] = raw ? JSON.parse(raw) : [];
    const filtered = existing.filter((p) => p.command !== item.command);
    filtered.push(item);
    window.localStorage.setItem(CUSTOM_PROMPTS_STORAGE_KEY, JSON.stringify(filtered));
  } catch {
    // ignore storage errors
  }
}

function deleteCustomSlashPrompt(command: string): void {
  try {
    const raw = window.localStorage.getItem(CUSTOM_PROMPTS_STORAGE_KEY);
    const existing: SlashPromptTemplate[] = raw ? JSON.parse(raw) : [];
    const filtered = existing.filter((p) => p.command !== command);
    window.localStorage.setItem(CUSTOM_PROMPTS_STORAGE_KEY, JSON.stringify(filtered));
  } catch {
    // ignore storage errors
  }
}

function expandSlashCommand(rawPrompt: string): string {
  const trimmed = rawPrompt.trim();
  if (!trimmed.startsWith("/")) return trimmed;
  const [cmdPart, ...rest] = trimmed.split(/\s+/);
  const cmd = (cmdPart ?? "").toLowerCase();
  const extra = rest.join(" ").trim();
  const match = loadSlashPrompts().find((p) => p.command.toLowerCase() === cmd);
  if (!match) return trimmed;
  const fileNote = studioState.activeFilePath ? ` (file aktif: ${studioState.activeFilePath})` : "";
  return extra
    ? `${match.template}${fileNote}\nTambahan fokus user: ${extra}`
    : `${match.template}${fileNote}`;
}

export function renderSlashPromptBar(): void {
  const bar = document.getElementById("chat-slash-bar");
  const chatInput = document.getElementById("chat-input") as HTMLTextAreaElement | null;
  if (!bar) return;
  bar.innerHTML = "";

  const defaultCmds = new Set(DEFAULT_SLASH_PROMPTS.map((p) => p.command));
  for (const item of loadSlashPrompts()) {
    const isCustom = !defaultCmds.has(item.command);
    const wrap = document.createElement("span");
    wrap.className = "inline-flex items-center";

    const chip = document.createElement("button");
    chip.type = "button";
    chip.title = item.template;
    chip.textContent = item.label;
    chip.className = isCustom
      ? "btn-neutral rounded-l-full px-2.5 py-0.5 font-mono text-[10px]"
      : "btn-neutral rounded-full px-2.5 py-0.5 font-mono text-[10px]";
    chip.addEventListener("click", () => {
      if (!chatInput) return;
      chatInput.value = `${item.command} `;
      chatInput.dispatchEvent(new Event("input"));
      chatInput.focus();
    });
    wrap.appendChild(chip);

    if (isCustom) {
      const del = document.createElement("button");
      del.type = "button";
      del.title = `Hapus prompt kustom ${item.command}`;
      del.textContent = "×";
      del.className =
        "btn-neutral rounded-r-full border-l border-slate-700 px-1.5 py-0.5 font-mono text-[10px] text-slate-400 hover:text-rose-300";
      del.addEventListener("click", () => {
        deleteCustomSlashPrompt(item.command);
        renderSlashPromptBar();
        showToast(`Slash prompt ${item.command} dihapus.`);
      });
      wrap.appendChild(del);
    }

    bar.appendChild(wrap);
  }

  const addBtn = document.createElement("button");
  addBtn.type = "button";
  addBtn.textContent = "+ Prompt";
  addBtn.title = "Simpan slash command prompt kustom";
  addBtn.className = "btn-accent ml-auto rounded-full px-2.5 py-0.5 text-[10px]";
  addBtn.addEventListener("click", async () => {
    const cmdRaw = await openPromptModal(
      "Tambah Slash Prompt",
      "Masukkan nama slash command (contoh: /perf atau /sql):",
      "/custom",
      "Lanjut"
    );
    if (!cmdRaw) return;
    const cmd = cmdRaw.startsWith("/") ? cmdRaw.toLowerCase() : `/${cmdRaw.toLowerCase()}`;
    const tmpl = await openPromptModal(
      `Template untuk ${cmd}`,
      "Masukkan instruksi prompt yang akan digunakan:",
      "Analisa performa dan optimasi kode pada file aktif.",
      "Simpan Prompt"
    );
    if (!tmpl) return;
    saveCustomSlashPrompt({ command: cmd, label: cmd, template: tmpl });
    renderSlashPromptBar();
    showToast(`Slash prompt ${cmd} disimpan.`);
  });
  bar.appendChild(addBtn);
}

export async function loadStudioChatHistory(): Promise<void> {
  const container = document.getElementById("chat-messages");
  if (!container) return;
  try {
    const history = await invoke<StudioChatMessage[]>("studio_chat_history");
    container.innerHTML = "";
    if (history.length === 0) {
      container.innerHTML = `<div class="rounded-lg border border-cyan-500/30 bg-cyan-500/10 p-2.5 text-[11px] text-cyan-100">Halo! Aku siap menganalisis struktur proyek, simbol kode, dan file aktifmu dengan streaming real-time. Aktifkan <b>Agent Mode (Tools)</b> bila ingin aku membaca/mengedit file atau menjalankan perintah langsung.</div>`;
      return;
    }
    for (const msg of history) {
      appendChatMessage(msg.role === "user" ? "user" : "assistant", msg.text, msg.timestamp);
    }
  } catch (err) {
    showToast(`Gagal memuat riwayat chat: ${String(err)}`, true);
  }
}

export function renderAgentLogs(): void {
  const listEl = document.getElementById("agent-log-list");
  const countEl = document.getElementById("agent-log-count");
  if (countEl) countEl.textContent = `${studioState.agentLogs.length} aksi`;
  if (!listEl) return;

  if (studioState.agentLogs.length === 0) {
    listEl.innerHTML = `<div class="text-slate-400">Belum ada aksi tool agent yang tercatat. Aktifkan "Agent Mode (Tools)" di tab AI Workspace Chat atau dari Darkdev Settings.</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const entry of [...studioState.agentLogs].reverse()) {
    const statusCls =
      entry.status === "ok"
        ? "bg-emerald-500/20 text-emerald-300 border-emerald-500/40"
        : entry.status === "running"
          ? "bg-cyan-500/20 text-cyan-300 border-cyan-500/40"
          : entry.status === "denied"
            ? "bg-amber-500/20 text-amber-300 border-amber-500/40"
            : "bg-rose-500/20 text-rose-300 border-rose-500/40";
    const card = document.createElement("div");
    card.className = "rounded-lg border border-slate-800 bg-slate-900/70 p-2.5 space-y-1";
    card.innerHTML = `
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="font-semibold text-cyan-300">${escapeHtml(entry.tool)}</span>
          <span class="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-fuchsia-300">${escapeHtml(entry.provider)}</span>
          <span class="rounded border px-1.5 py-0.5 text-[10px] uppercase ${statusCls}">${escapeHtml(entry.status)}</span>
        </div>
        <span class="text-[10px] text-slate-400">${escapeHtml(entry.timestamp)}</span>
      </div>
      <div class="truncate text-[10px] text-slate-300">Args: ${escapeHtml(entry.argsSummary)}</div>
      <pre class="max-h-24 overflow-auto rounded bg-slate-950 p-1.5 text-[10px] text-slate-300 whitespace-pre-wrap">${escapeHtml(entry.outputPreview)}</pre>
    `;
    listEl.appendChild(card);
  }
}

export async function loadAgentLogs(): Promise<void> {
  try {
    studioState.agentLogs = await invoke<AgentLogEntry[]>("agent_get_logs");
    renderAgentLogs();
  } catch {
    // ignore
  }
}

export async function setupChatEvents(): Promise<void> {
  document.getElementById("toggle-keys-btn")?.addEventListener("click", () => {
    const drawer = document.getElementById("llm-keys-drawer");
    if (!drawer) return;
    drawer.classList.toggle("hidden");
    drawer.classList.toggle("grid");
  });

  // Sync model input & Copilot auth bar when switching provider dropdown
  document.getElementById("llm-provider-select")?.addEventListener("change", () => {
    const sel = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
    if (!sel || !modelInput) return;
    if (studioState.aiConfig) {
      modelInput.value =
        sel.value === "gemini"
          ? studioState.aiConfig.geminiModel || ""
          : studioState.aiConfig.llmModel || "";
    }
    modelInput.placeholder = modelPlaceholderForProvider(sel.value);
    syncModelPickerForProvider(sel.value);
    syncCopilotAuthBarVisibility(sel.value);
  });

  document.getElementById("agy-model-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
    if (modelInput) modelInput.value = target.value;
  });

  document.getElementById("agy-models-refresh-btn")?.addEventListener("click", () => {
    void loadAgyModels(true);
  });

  document.getElementById("copilot-check-auth-btn")?.addEventListener("click", () => {
    void refreshCopilotAuthStatus(true);
  });

  document.getElementById("copilot-login-btn")?.addEventListener("click", async () => {
    try {
      const msg = await invoke<string>("copilot_start_login");
      showToast(msg);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("save-llm-btn")?.addEventListener("click", async () => {
    if (!studioState.aiConfig) await loadAiProviderConfig();
    if (!studioState.aiConfig) return;
    const sel = document.getElementById("llm-provider-select") as HTMLSelectElement;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement;
    const gemKey = document.getElementById("gemini-key-input") as HTMLInputElement;
    const antKey = document.getElementById("anthropic-key-input") as HTMLInputElement;
    const oaiKey = document.getElementById("openai-key-input") as HTMLInputElement;
    const ollamaUrl = document.getElementById("ollama-url-input") as HTMLInputElement;
    const wsInput = document.getElementById("studio-workspace-input") as HTMLInputElement;

    const provider = sel.value;
    const modelVal = modelInput.value.trim();

    try {
      const saved = await invoke<AiConfig>("save_ai_config", {
        config: {
          ...studioState.aiConfig,
          llmProvider: provider,
          geminiModel:
            provider === "gemini" && modelVal ? modelVal : studioState.aiConfig.geminiModel,
          llmModel: provider === "gemini" ? studioState.aiConfig.llmModel ?? "" : modelVal,
          geminiApiKey: gemKey.value.trim(),
          anthropicApiKey: antKey.value.trim(),
          openaiApiKey: oaiKey.value.trim(),
          ollamaBaseUrl: ollamaUrl.value.trim() || "http://localhost:11434",
          workspaceRoot: wsInput.value.trim(),
        },
      });
      await applyWorkspaceSwitch(saved, false);
      showToast(`Konfigurasi AI & Settings disinkronkan (${saved.llmProvider})`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  // Allow approving/denying Native Agent mutating tools directly inside Studio
  // ponytail: serial FIFO promise chain so concurrent approval events never auto-cancel each other
  let approvalQueue: Promise<void> = Promise.resolve();
  await listen<ApprovalRequestPayload>(EVENT_AGENT_APPROVAL, (event) => {
    const req = event.payload;
    if (req.targetWindow && req.targetWindow !== studioState.currentWindowLabel) {
      return;
    }
    approvalQueue = approvalQueue.then(async () => {
      const isDiff = req.tool === "edit_file" || req.tool === "write_file";
      const isHighRisk = req.tool === "run_command" || req.tool === "browser_run_js";
      const { approved, allowAllSession } = await openApprovalModal(
        `Izin Agent (${req.tool})`,
        req.detail,
        { summary: req.summary, isDiff, isHighRisk }
      );
      try {
        await invoke("agent_respond_approval", { id: req.id, approved, allowAllSession });
      } catch {
        // already handled
      }
    });
  });

  // Live agent progress banner & inline tool-steps inside Studio AI Chat
  const liveStatusBox = document.getElementById("chat-live-status");
  const liveStatusText = document.getElementById("chat-live-status-text");
  let isStudioAgentRunning = false;
  let activeAgentStepsDetails: HTMLDetailsElement | null = null;
  let activeAgentStepsList: HTMLDivElement | null = null;
  let activeAgentStepsSummary: HTMLElement | null = null;
  let activeAgentStepCount = 0;
  let activeAgentOkCount = 0;
  let activeAgentIssueCount = 0;

  await listen<ActivityChangedPayload>(EVENT_ACTIVITY_CHANGED, (event) => {
    if (!isStudioAgentRunning || !liveStatusBox || !liveStatusText) return;
    liveStatusText.textContent = event.payload.activity;
    liveStatusBox.classList.remove("hidden");
    liveStatusBox.classList.add("flex");
  });

  const chatForm = document.getElementById("chat-form");
  const chatInput = document.getElementById("chat-input");
  const chatSendBtn = document.getElementById("chat-send-btn") as HTMLButtonElement | null;
  const agentStopBtn = document.getElementById("studio-agent-stop-btn");
  const activeStreams = new Map<string, HTMLDivElement>();

  await listen<ChatStreamPayload>(EVENT_CHAT_STREAM, (event) => {
    const { streamId, chunk, done, error } = event.payload;
    const bubble = activeStreams.get(streamId);
    if (!bubble) return;
    const container = document.getElementById("chat-messages");

    if (error) {
      bubble.className =
        "max-w-[90%] whitespace-pre-wrap rounded-lg border border-rose-500/40 bg-rose-500/15 p-2.5 text-xs text-rose-200";
      bubble.textContent = error;
      activeStreams.delete(streamId);
      return;
    }

    if (chunk) {
      if (bubble.dataset.placeholder === "1") {
        bubble.dataset.rawMarkdown = "";
        bubble.dataset.placeholder = "0";
      }
      const nextRaw = (bubble.dataset.rawMarkdown ?? "") + chunk;
      setAssistantBubbleMarkdown(bubble, nextRaw);
      if (container) container.scrollTop = container.scrollHeight;
    }

    if (done) {
      activeStreams.delete(streamId);
    }
  });

  await listen<AgentLogEntry>(EVENT_AGENT_LOG, (event) => {
    const entry = event.payload;
    if (!studioState.agentLogs.some((item) => item.id === entry.id)) {
      studioState.agentLogs.push(entry);
      if (studioState.agentLogs.length > 100) studioState.agentLogs.shift();
    }
    renderAgentLogs();

    if (isStudioAgentRunning && activeAgentStepsList && activeAgentStepsSummary) {
      activeAgentStepCount += 1;
      if (entry.status === "ok" || entry.status === "running") activeAgentOkCount += 1;
      else activeAgentIssueCount += 1;
      const issueNote = activeAgentIssueCount > 0 ? ` · ${activeAgentIssueCount} gagal/ditolak` : "";
      activeAgentStepsSummary.textContent = `Langkah Agent (${activeAgentStepCount} tool · ${activeAgentOkCount} ok${issueNote})`;
      const badgeCls =
        entry.status === "ok"
          ? "text-emerald-300"
          : entry.status === "running"
            ? "text-cyan-300"
            : entry.status === "denied"
              ? "text-amber-300"
              : "text-rose-300";
      // ponytail: nested native <details> per tool step for zero-JS expandable output preview
      const stepEl = document.createElement("details");
      stepEl.className = "rounded bg-slate-950/50 px-1.5 py-0.5 font-mono text-[10px]";
      stepEl.innerHTML = `<summary class="flex cursor-pointer list-none items-center gap-1.5 truncate"><span class="${badgeCls} uppercase">[${escapeHtml(entry.status)}]</span> <span class="text-cyan-300">${escapeHtml(entry.tool)}</span> <span class="truncate text-slate-400">${escapeHtml(entry.argsSummary)}</span></summary><pre class="mt-1 max-h-28 overflow-auto whitespace-pre-wrap border-t border-slate-800/80 pt-1 text-[10px] text-slate-300">${escapeHtml(entry.outputPreview || "(tanpa output)")}</pre>`;
      activeAgentStepsList.appendChild(stepEl);
      const container = document.getElementById("chat-messages");
      if (container) container.scrollTop = container.scrollHeight;
    }
  });

  agentStopBtn?.addEventListener("click", async () => {
    if (agentStopBtn instanceof HTMLButtonElement) {
      agentStopBtn.disabled = true;
      agentStopBtn.textContent = "Menghentikan...";
    }
    try {
      await invoke("agent_cancel");
      showToast("Permintaan stop dikirim ke Agent.");
    } catch (err) {
      if (agentStopBtn instanceof HTMLButtonElement) {
        agentStopBtn.disabled = false;
        agentStopBtn.textContent = "Stop Agent";
      }
      showToast(String(err), true);
    }
  });

  document.getElementById("clear-chat-btn")?.addEventListener("click", async () => {
    const ok = await openConfirmModal(
      "Hapus Riwayat Chat",
      "Bersihkan seluruh riwayat chat AI untuk workspace ini?",
      "Hapus"
    );
    if (!ok) return;
    try {
      await invoke("studio_chat_clear");
      await loadStudioChatHistory();
      showToast("Riwayat chat workspace dibersihkan.");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("agent-log-refresh-btn")?.addEventListener("click", () => {
    void loadAgentLogs();
  });
  document.getElementById("agent-log-clear-btn")?.addEventListener("click", async () => {
    await invoke("agent_clear_logs");
    studioState.agentLogs = [];
    renderAgentLogs();
    showToast("Agent Log dibersihkan.");
  });

  const executeChatPrompt = async (rawPrompt: string): Promise<void> => {
    const trimmedRaw = rawPrompt.trim();
    if (!trimmedRaw) return;
    const prompt = expandSlashCommand(trimmedRaw);

    const includeWorkspaceContext =
      (document.getElementById("include-ws-ctx") as HTMLInputElement)?.checked ?? true;
    const useAgent =
      (document.getElementById("use-agent-mode") as HTMLInputElement)?.checked ?? false;
    const provider =
      (document.getElementById("llm-provider-select") as HTMLSelectElement)?.value ?? "gemini";

    appendChatMessage("user", prompt);

    const streamId = `s-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    const bubble = appendChatMessage(
      "assistant",
      useAgent ? "Agent sedang menganalisis & menjalankan tools..." : "..."
    );
    if (bubble) {
      bubble.dataset.placeholder = "1";
      activeStreams.set(streamId, bubble);
    }

    if (chatSendBtn) {
      chatSendBtn.disabled = true;
      chatSendBtn.textContent = useAgent ? "Agent..." : "Streaming...";
    }
    if (useAgent) {
      isStudioAgentRunning = true;
      activeAgentStepCount = 0;
      activeAgentOkCount = 0;
      activeAgentIssueCount = 0;
      const chatContainer = document.getElementById("chat-messages");
      if (chatContainer && bubble) {
        // ponytail: native <details> for zero-JS collapsible inline agent tool steps
        const details = document.createElement("details");
        details.open = true;
        details.className =
          "max-w-[90%] rounded-lg border border-fuchsia-500/30 bg-fuchsia-950/20 px-2.5 py-1.5 text-[11px] text-fuchsia-200";
        const summary = document.createElement("summary");
        summary.className = "cursor-pointer select-none font-mono text-[10px] font-semibold text-fuchsia-300";
        summary.textContent = "Langkah Agent (0 tool)";
        const list = document.createElement("div");
        list.className = "mt-1 space-y-1";
        details.appendChild(summary);
        details.appendChild(list);
        chatContainer.insertBefore(details, bubble);
        activeAgentStepsDetails = details;
        activeAgentStepsSummary = summary;
        activeAgentStepsList = list;
      }
      agentStopBtn?.classList.remove("hidden");
      if (liveStatusBox && liveStatusText) {
        liveStatusText.textContent =
          provider === "antigravity"
            ? "Antigravity Agent (agy) memulai sesi..."
            : provider === "copilot"
              ? "GitHub Copilot Agent (copilot) memulai sesi..."
              : "Native Agent sedang menganalisis...";
        liveStatusBox.classList.remove("hidden");
        liveStatusBox.classList.add("flex");
      }
    }

    try {
      const answer = await invoke<string>("studio_ai_chat_stream", {
        streamId,
        prompt,
        includeWorkspaceContext,
        activeFilePath: studioState.activeFilePath,
        provider,
        useAgent,
      });
      if (
        bubble &&
        (bubble.dataset.placeholder === "1" || !(bubble.dataset.rawMarkdown ?? "").trim())
      ) {
        bubble.dataset.placeholder = "0";
        setAssistantBubbleMarkdown(bubble, answer);
      }
      if (useAgent) {
        await refreshWorkspace();
        await reloadOpenTabsFromDisk();
      }
    } catch (err) {
      activeStreams.delete(streamId);
      if (bubble) {
        bubble.className =
          "max-w-[90%] whitespace-pre-wrap rounded-lg border border-rose-500/40 bg-rose-500/15 p-2.5 text-xs text-rose-200";
        bubble.textContent = String(err);
      } else {
        appendChatMessage("error", String(err));
      }
    } finally {
      isStudioAgentRunning = false;
      if (activeAgentStepsDetails && activeAgentStepCount === 0) {
        activeAgentStepsDetails.remove();
      } else if (activeAgentStepsDetails && activeAgentIssueCount === 0) {
        activeAgentStepsDetails.open = false;
      }
      activeAgentStepsDetails = null;
      activeAgentStepsList = null;
      activeAgentStepsSummary = null;
      activeStreams.delete(streamId);
      agentStopBtn?.classList.add("hidden");
      if (agentStopBtn instanceof HTMLButtonElement) {
        agentStopBtn.disabled = false;
        agentStopBtn.textContent = "Stop Agent";
      }
      liveStatusBox?.classList.add("hidden");
      liveStatusBox?.classList.remove("flex");
      if (chatSendBtn) {
        chatSendBtn.disabled = false;
        chatSendBtn.textContent = "Kirim";
      }
    }
  };

  studioState.sendChatPromptFn = executeChatPrompt;

  // Delegated copy handler for assistant chat bubbles
  document.getElementById("chat-messages")?.addEventListener("click", async (event) => {
    const btn = (event.target as HTMLElement | null)?.closest<HTMLButtonElement>("[data-copy-msg]");
    if (!btn) return;
    const bubble = btn.closest<HTMLDivElement>("[data-raw-markdown]");
    const raw = bubble?.dataset.rawMarkdown ?? "";
    if (!raw) return;
    try {
      await navigator.clipboard.writeText(raw);
      btn.textContent = "Tersalin";
      window.setTimeout(() => {
        btn.textContent = "Salin";
      }, 1400);
    } catch {
      showToast("Gagal menyalin ke clipboard.", true);
    }
  });

  const resizeChatInput = () => {
    if (!(chatInput instanceof HTMLTextAreaElement)) return;
    chatInput.style.height = "auto";
    chatInput.style.height = `${Math.min(chatInput.scrollHeight, 128)}px`;
  };

  // @file/folder mention autocomplete for AI Workspace Chat
  const mentionMenu = document.getElementById("chat-mention-menu");
  let mentionItems: WorkspaceEntry[] = [];
  let mentionIndex = 0;
  let mentionRange: { start: number; end: number } | null = null;
  let mentionFetchSeq = 0;

  const closeMentionMenu = () => {
    mentionItems = [];
    mentionIndex = 0;
    mentionRange = null;
    if (mentionMenu) {
      mentionMenu.classList.add("hidden");
      mentionMenu.innerHTML = "";
    }
  };

  const applyMention = (entry: WorkspaceEntry) => {
    if (!(chatInput instanceof HTMLTextAreaElement) || !mentionRange) return;
    const tag = `@${entry.path}${entry.isDir ? "/" : ""} `;
    const before = chatInput.value.slice(0, mentionRange.start);
    const after = chatInput.value.slice(mentionRange.end);
    chatInput.value = `${before}${tag}${after}`;
    const nextPos = before.length + tag.length;
    chatInput.setSelectionRange(nextPos, nextPos);
    resizeChatInput();
    closeMentionMenu();
    chatInput.focus();
  };

  const renderMentionMenu = () => {
    if (!mentionMenu || mentionItems.length === 0) {
      closeMentionMenu();
      return;
    }
    mentionMenu.innerHTML = "";
    mentionItems.forEach((entry, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      const active = idx === mentionIndex;
      btn.className = `flex w-full items-center gap-2 rounded px-2 py-1 text-left transition ${
        active ? "bg-cyan-500/25 text-cyan-100" : "text-slate-300 hover:bg-slate-800/80"
      }`;
      const badge = entry.isDir
        ? `<span class="shrink-0 rounded bg-amber-500/20 px-1 text-[9px] font-semibold text-amber-300">DIR</span>`
        : `<span class="shrink-0 rounded bg-cyan-500/20 px-1 text-[9px] font-semibold text-cyan-300">FILE</span>`;
      const displayPath = entry.isDir ? `${entry.path}/` : entry.path;
      btn.innerHTML = `${badge}<span class="truncate">${escapeHtml(displayPath)}</span>`;
      btn.addEventListener("mousedown", (e) => {
        e.preventDefault();
        applyMention(entry);
      });
      mentionMenu.appendChild(btn);
      if (active) btn.scrollIntoView({ block: "nearest" });
    });
    mentionMenu.classList.remove("hidden");
  };

  const updateMentionMenu = async () => {
    if (!(chatInput instanceof HTMLTextAreaElement) || !mentionMenu) return;
    const cursor = chatInput.selectionStart ?? chatInput.value.length;
    const beforeCursor = chatInput.value.slice(0, cursor);
    const match = beforeCursor.match(/(^|[\s(\["'])@([^\s@]*)$/);
    if (!match) {
      closeMentionMenu();
      return;
    }

    const prefixLen = match[1]?.length ?? 0;
    const query = (match[2] ?? "").toLowerCase();
    const start = (match.index ?? 0) + prefixLen;
    const seq = ++mentionFetchSeq;

    let entries = studioState.workspacePathsCache;
    if (!entries) {
      try {
        entries = await invoke<WorkspaceEntry[]>("workspace_list_all_paths", { maxEntries: 600 });
        studioState.workspacePathsCache = entries;
      } catch {
        closeMentionMenu();
        return;
      }
    }
    if (seq !== mentionFetchSeq) return;

    const matched = entries
      .filter(
        (e) =>
          !query ||
          e.path.toLowerCase().includes(query) ||
          e.name.toLowerCase().includes(query)
      )
      .sort((a, b) => {
        const aName = a.name.toLowerCase();
        const bName = b.name.toLowerCase();
        const aPath = a.path.toLowerCase();
        const bPath = b.path.toLowerCase();
        const score = (name: string, path: string) =>
          !query ? 0 : name.startsWith(query) ? 0 : path.startsWith(query) ? 1 : 2;
        return score(aName, aPath) - score(bName, bPath) || aPath.localeCompare(bPath);
      })
      .slice(0, 12);

    if (matched.length === 0) {
      closeMentionMenu();
      return;
    }
    mentionRange = { start, end: cursor };
    mentionItems = matched;
    mentionIndex = Math.min(mentionIndex, matched.length - 1);
    renderMentionMenu();
  };

  if (chatInput instanceof HTMLTextAreaElement) {
    chatInput.addEventListener("input", () => {
      resizeChatInput();
      void updateMentionMenu();
    });
    chatInput.addEventListener("click", () => {
      void updateMentionMenu();
    });
    chatInput.addEventListener("blur", () => {
      closeMentionMenu();
    });
    chatInput.addEventListener("keydown", (event) => {
      if (mentionItems.length > 0) {
        if (event.key === "ArrowDown") {
          event.preventDefault();
          mentionIndex = (mentionIndex + 1) % mentionItems.length;
          renderMentionMenu();
          return;
        }
        if (event.key === "ArrowUp") {
          event.preventDefault();
          mentionIndex = (mentionIndex - 1 + mentionItems.length) % mentionItems.length;
          renderMentionMenu();
          return;
        }
        if ((event.key === "Enter" || event.key === "Tab") && !event.shiftKey && !event.isComposing) {
          event.preventDefault();
          const chosen = mentionItems[mentionIndex];
          if (chosen) applyMention(chosen);
          return;
        }
        if (event.key === "Escape") {
          event.preventDefault();
          closeMentionMenu();
          return;
        }
      }
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        chatForm?.dispatchEvent(new Event("submit", { cancelable: true }));
      }
    });
  }

  chatForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (chatSendBtn?.disabled) return;
    if (!(chatInput instanceof HTMLTextAreaElement)) return;
    const rawPrompt = chatInput.value.trim();
    if (!rawPrompt) return;
    closeMentionMenu();
    chatInput.value = "";
    resizeChatInput();
    await executeChatPrompt(rawPrompt);
  });
}

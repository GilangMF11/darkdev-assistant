import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  ActivityChangedPayload,
  AgentLogEntry,
  AiConfig,
  ApprovalRequestPayload,
  ChatStreamPayload,
  EVENT_ACTIVITY_CHANGED,
  EVENT_AGENT_APPROVAL,
  EVENT_AGENT_LOG,
  EVENT_CHAT_STREAM,
  StudioChatMessage,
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
    modelInput.placeholder =
      provider === "antigravity"
        ? "Kosongkan = model default Antigravity (agy)"
        : "Model (opsional, mis. gpt-4o-mini / llama3.2)";
  }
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
    bubble.textContent = text;
  } else if (role === "error") {
    bubble.className =
      "max-w-[90%] whitespace-pre-wrap rounded-lg border border-rose-500/40 bg-rose-500/15 p-2.5 text-xs text-rose-200";
    bubble.textContent = text;
  } else {
    bubble.className =
      "max-w-[90%] rounded-lg border border-cyan-500/30 bg-slate-900/90 p-2.5 text-xs leading-relaxed text-cyan-50";
    bubble.dataset.rawMarkdown = text;
    bubble.innerHTML = renderMarkdownToHtml(text);
  }
  if (timestamp) {
    bubble.title = timestamp;
  }
  container.appendChild(bubble);
  container.scrollTop = container.scrollHeight;
  return bubble;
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
  const chatInput = document.getElementById("chat-input") as HTMLInputElement | null;
  if (!bar) return;
  bar.innerHTML = "";

  for (const item of loadSlashPrompts()) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.title = item.template;
    chip.textContent = item.label;
    chip.className = "btn-neutral rounded-full px-2.5 py-0.5 font-mono text-[10px]";
    chip.addEventListener("click", () => {
      if (!chatInput) return;
      chatInput.value = `${item.command} `;
      chatInput.focus();
    });
    bar.appendChild(chip);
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

  // Sync model input when switching provider dropdown
  document.getElementById("llm-provider-select")?.addEventListener("change", () => {
    const sel = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
    if (!sel || !modelInput || !studioState.aiConfig) return;
    modelInput.value =
      sel.value === "gemini"
        ? studioState.aiConfig.geminiModel || ""
        : studioState.aiConfig.llmModel || "";
    modelInput.placeholder =
      sel.value === "antigravity"
        ? "Kosongkan = model default Antigravity (agy)"
        : "Model (opsional, mis. gpt-4o-mini / llama3.2)";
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
  await listen<ApprovalRequestPayload>(EVENT_AGENT_APPROVAL, async (event) => {
    const req = event.payload;
    if (req.targetWindow && req.targetWindow !== "studio") {
      return;
    }
    const { approved, allowAllSession } = await openApprovalModal(
      `Izin Agent (${req.tool})`,
      `${req.summary}\n\n${req.detail}`
    );
    try {
      await invoke("agent_respond_approval", { id: req.id, approved, allowAllSession });
    } catch {
      // already handled
    }
  });

  // Live agent progress banner inside Studio AI Chat
  const liveStatusBox = document.getElementById("chat-live-status");
  const liveStatusText = document.getElementById("chat-live-status-text");
  let isStudioAgentRunning = false;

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
      bubble.dataset.rawMarkdown = nextRaw;
      bubble.innerHTML = renderMarkdownToHtml(nextRaw);
      if (container) container.scrollTop = container.scrollHeight;
    }

    if (done) {
      activeStreams.delete(streamId);
    }
  });

  await listen<AgentLogEntry>(EVENT_AGENT_LOG, (event) => {
    studioState.agentLogs.push(event.payload);
    if (studioState.agentLogs.length > 100) studioState.agentLogs.shift();
    renderAgentLogs();
  });

  agentStopBtn?.addEventListener("click", async () => {
    try {
      await invoke("agent_cancel");
      showToast("Permintaan stop dikirim ke Native Agent.");
    } catch (err) {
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
      agentStopBtn?.classList.remove("hidden");
      if (liveStatusBox && liveStatusText) {
        liveStatusText.textContent =
          provider === "antigravity"
            ? "Antigravity Agent (agy) memulai sesi..."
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
        bubble.dataset.rawMarkdown = answer;
        bubble.innerHTML = renderMarkdownToHtml(answer);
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
      activeStreams.delete(streamId);
      agentStopBtn?.classList.add("hidden");
      liveStatusBox?.classList.add("hidden");
      liveStatusBox?.classList.remove("flex");
      if (chatSendBtn) {
        chatSendBtn.disabled = false;
        chatSendBtn.textContent = "Kirim";
      }
    }
  };

  studioState.sendChatPromptFn = executeChatPrompt;

  chatForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!(chatInput instanceof HTMLInputElement)) return;
    const rawPrompt = chatInput.value.trim();
    if (!rawPrompt) return;
    chatInput.value = "";
    await executeChatPrompt(rawPrompt);
  });
}

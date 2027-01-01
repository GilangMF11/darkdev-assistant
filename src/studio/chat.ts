import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "../markdownPreview";
import {
  ActivityChangedPayload,
  AgentLogEntry,
  AgyModelInfo,
  AiConfig,
  ApprovalRequestPayload,
  ApprovalResolvedPayload,
  ChatStreamPayload,
  CommandCodeAuthStatus,
  CommandCodeModelInfo,
  CopilotAuthStatus,
  GenericCliAuthStatus,
  EVENT_ACTIVITY_CHANGED,
  EVENT_AGENT_APPROVAL,
  EVENT_AGENT_APPROVAL_RESOLVED,
  EVENT_AGENT_LOG,
  EVENT_CHAT_STREAM,
  StudioChatMessage,
  WorkspaceEntry,
} from "../types";
import { reloadOpenTabsFromDisk } from "./editor";
import { dismissActiveModal, openApprovalModal, openConfirmModal, openPromptModal } from "./modals";
import { escapeHtml, showToast, studioState } from "./state";
import { openTerminalAndRunCommand } from "./terminal";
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
    return "Leave blank for Antigravity default (agy)";
  }
  if (provider === "copilot") {
    return "Leave blank for Copilot default (e.g. claude-sonnet-4.5 / gpt-5)";
  }
  if (provider === "commandcode") {
    return "Leave blank for Command Code default (e.g. claude-sonnet-5)";
  }
  return "Model (optional, e.g. gpt-4o-mini / llama3.2)";
}

function isLocalOllamaModelName(model: string): boolean {
  const m = model.trim().toLowerCase();
  if (!m) return false;
  return /^(llama|qwen|mistral|deepseek)/.test(m) || m.includes(":");
}

const COMMANDCODE_CUSTOM_MODEL_VALUE = "__custom__";
let cachedCommandCodeModels: CommandCodeModelInfo[] | null = null;
let loadingCommandCodeModels = false;
let commandCodeManualModelMode = false;

export async function refreshCommandCodeAuthStatus(showFeedback = false): Promise<void> {
  const badge = document.getElementById("commandcode-auth-badge");
  const detail = document.getElementById("commandcode-auth-detail");
  const checkBtn = document.getElementById("commandcode-check-auth-btn") as HTMLButtonElement | null;
  const loginBtn = document.getElementById("commandcode-login-btn") as HTMLButtonElement | null;

  if (badge) {
    badge.textContent = "Checking";
    badge.className =
      "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#a1a1a6]";
  }
  if (detail) {
    detail.textContent = "Checking Command Code CLI";
  }
  if (checkBtn) checkBtn.disabled = true;
  if (loginBtn) loginBtn.disabled = true;

  try {
    const status = await invoke<CommandCodeAuthStatus>("commandcode_auth_status");
    if (badge) {
      if (status.installed && status.authenticated) {
        badge.textContent = "Authenticated";
        badge.className =
          "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#4cc38a]";
      } else if (status.installed) {
        badge.textContent = "Not logged in";
        badge.className =
          "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#e5a93c]";
      } else {
        badge.textContent = "CLI not installed";
        badge.className =
          "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#e5484d]";
      }
    }
    if (detail) {
      detail.textContent = status.detail;
      detail.title = status.detail;
    }
    if (loginBtn) {
      loginBtn.disabled = !status.installed;
      loginBtn.title = status.installed
        ? "Open Terminal for Command Code CLI browser login"
        : "Install Command Code CLI first (npm i -g command-code)";
    }
    if (showFeedback) {
      showToast(status.detail, !status.installed || !status.authenticated);
    }
  } catch (err) {
    if (badge) {
      badge.textContent = "Check failed";
      badge.className =
        "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#e5484d]";
    }
    if (detail) detail.textContent = String(err);
    if (loginBtn) loginBtn.disabled = false;
    if (showFeedback) showToast(String(err), true);
  } finally {
    if (checkBtn) checkBtn.disabled = false;
  }
}

function renderCommandCodeModelOptions(models: CommandCodeModelInfo[], selectedId: string): void {
  const select = document.getElementById("commandcode-model-select") as HTMLSelectElement | null;
  if (!select) return;
  select.innerHTML = "";

  const defaultOpt = document.createElement("option");
  defaultOpt.value = "";
  defaultOpt.textContent = "Command Code default (auto)";
  select.appendChild(defaultOpt);

  for (const m of models) {
    const opt = document.createElement("option");
    opt.value = m.id;
    opt.textContent = m.label !== m.id ? `${m.label} (${m.id})` : m.id;
    select.appendChild(opt);
  }

  const cleanSelected = isLocalOllamaModelName(selectedId) ? "" : selectedId;
  if (cleanSelected && !models.some((m) => m.id === cleanSelected)) {
    const savedOpt = document.createElement("option");
    savedOpt.value = cleanSelected;
    savedOpt.textContent = `${cleanSelected} (saved)`;
    select.appendChild(savedOpt);
  }

  const manualOpt = document.createElement("option");
  manualOpt.value = COMMANDCODE_CUSTOM_MODEL_VALUE;
  manualOpt.textContent = "Custom model...";
  select.appendChild(manualOpt);

  select.value = commandCodeManualModelMode ? COMMANDCODE_CUSTOM_MODEL_VALUE : cleanSelected;
}

async function loadCommandCodeModels(forceRefresh = false): Promise<void> {
  const select = document.getElementById("commandcode-model-select") as HTMLSelectElement | null;
  const refreshBtn = document.getElementById(
    "commandcode-models-refresh-btn"
  ) as HTMLButtonElement | null;
  const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
  const rawSelected = modelInput?.value.trim() || studioState.aiConfig?.llmModel || "";
  const selectedId = isLocalOllamaModelName(rawSelected) ? "" : rawSelected;

  if (!forceRefresh && cachedCommandCodeModels) {
    renderCommandCodeModelOptions(cachedCommandCodeModels, selectedId);
    if (modelInput) {
      modelInput.classList.toggle(
        "hidden",
        !commandCodeManualModelMode && cachedCommandCodeModels.length > 0
      );
    }
    return;
  }
  if (loadingCommandCodeModels) return;
  loadingCommandCodeModels = true;

  if (select) {
    select.disabled = true;
    select.innerHTML = '<option value="">Memuat daftar model...</option>';
  }
  if (refreshBtn) refreshBtn.disabled = true;

  try {
    const models = await invoke<CommandCodeModelInfo[]>("commandcode_list_models");
    cachedCommandCodeModels = models;
    commandCodeManualModelMode = false;
    renderCommandCodeModelOptions(models, selectedId);
    if (modelInput) {
      modelInput.classList.toggle("hidden", models.length > 0);
    }
    if (forceRefresh) {
      showToast(`Berhasil memuat ${models.length} model Command Code.`);
    }
  } catch (err) {
    // Fallback: aktifkan input manual agar pengguna tidak pernah buntu
    commandCodeManualModelMode = true;
    renderCommandCodeModelOptions(cachedCommandCodeModels ?? [], selectedId);
    if (modelInput) {
      modelInput.classList.remove("hidden");
    }
    showToast(`Gagal memuat model Command Code (gunakan input manual): ${String(err)}`, true);
  } finally {
    loadingCommandCodeModels = false;
    if (select) select.disabled = false;
    if (refreshBtn) refreshBtn.disabled = false;
  }
}

export function updateChatContextStrip(): void {
  const strip = document.getElementById("chat-context-strip");
  if (!strip) return;
  const includeCtx =
    (document.getElementById("include-ws-ctx") as HTMLInputElement | null)?.checked ?? true;
  const activeFile = studioState.activeFilePath;

  if (!includeCtx) {
    strip.innerHTML = `<span class="text-[#85858b]">No workspace context</span>`;
    return;
  }
  if (activeFile) {
    strip.innerHTML = `<span class="h-1.5 w-1.5 shrink-0 rounded-full" style="background: var(--studio-primary-border)"></span><span class="shrink-0 text-[#85858b]">Context:</span><span class="truncate font-mono text-[#ededed]" title="${escapeHtml(activeFile)}">${escapeHtml(activeFile)}</span>`;
  } else {
    strip.innerHTML = `<span class="h-1.5 w-1.5 shrink-0 rounded-full" style="background: var(--studio-primary-border)"></span><span class="truncate text-[#85858b]">Context: Workspace structure (no active file)</span>`;
  }
}

function updateAiConfigDirtyState(): void {
  const badge = document.getElementById("llm-unsaved-badge");
  const cfg = studioState.aiConfig;
  if (!badge || !cfg) return;

  const sel = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
  const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
  const gemKey = document.getElementById("gemini-key-input") as HTMLInputElement | null;
  const antKey = document.getElementById("anthropic-key-input") as HTMLInputElement | null;
  const oaiKey = document.getElementById("openai-key-input") as HTMLInputElement | null;
  const oaiUrl = document.getElementById("openai-url-input") as HTMLInputElement | null;
  const ccKey = document.getElementById("commandcode-key-input") as HTMLInputElement | null;
  const ccBin = document.getElementById("commandcode-bin-input") as HTMLInputElement | null;
  const ollamaUrl = document.getElementById("ollama-url-input") as HTMLInputElement | null;
  const wsInput = document.getElementById("studio-workspace-input") as HTMLInputElement | null;

  const currentProvider = sel?.value || "gemini";
  const savedProvider = cfg.llmProvider || "gemini";
  const currentModel = (modelInput?.value ?? "").trim();
  const savedModel =
    currentProvider === "gemini" ? (cfg.geminiModel || "").trim() : (cfg.llmModel || "").trim();

  const isDirty =
    currentProvider !== savedProvider ||
    currentModel !== savedModel ||
    (gemKey?.value.trim() ?? "") !== (cfg.geminiApiKey || "").trim() ||
    (antKey?.value.trim() ?? "") !== (cfg.anthropicApiKey || "").trim() ||
    (oaiKey?.value.trim() ?? "") !== (cfg.openaiApiKey || "").trim() ||
    (oaiUrl?.value.trim() || "https://api.openai.com/v1") !==
      (cfg.openaiBaseUrl || "https://api.openai.com/v1").trim() ||
    (ccKey?.value.trim() ?? "") !== (cfg.commandcodeApiKey || "").trim() ||
    (ccBin?.value.trim() ?? "") !== (cfg.commandcodeBinPath || "").trim() ||
    (ollamaUrl?.value.trim() || "http://localhost:11434") !==
      (cfg.ollamaBaseUrl || "http://localhost:11434").trim() ||
    (wsInput?.value.trim() ?? "") !== (cfg.workspaceRoot || "").trim();

  badge.classList.toggle("hidden", !isDirty);
  badge.classList.toggle("inline-flex", isDirty);
}

export async function refreshCopilotAuthStatus(showFeedback = false): Promise<void> {
  const badge = document.getElementById("copilot-auth-badge");
  const detail = document.getElementById("copilot-auth-detail");
  if (badge) {
    badge.textContent = "Checking";
    badge.className =
      "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#a1a1a6]";
  }
  try {
    const status = await invoke<CopilotAuthStatus>("copilot_auth_status");
    if (badge) {
      if (status.installed && status.authenticated) {
        badge.textContent = status.account ? `Signed in: ${status.account}` : "Authenticated";
        badge.className =
          "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#4cc38a]";
      } else if (status.installed) {
        badge.textContent = "Not logged in";
        badge.className =
          "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#e5a93c]";
      } else {
        badge.textContent = "CLI not installed";
        badge.className =
          "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-2 py-0.5 text-[10px] font-medium text-[#e5484d]";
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
  defaultOpt.textContent = "Antigravity default (auto)";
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
  const ccWrap = document.getElementById("commandcode-model-wrap");
  const isAgy = provider === "antigravity";
  const isCommandCode = provider === "commandcode";

  if (modelInput) {
    const hideInput =
      isAgy ||
      (isCommandCode &&
        !commandCodeManualModelMode &&
        (cachedCommandCodeModels === null || cachedCommandCodeModels.length > 0));
    modelInput.classList.toggle("hidden", hideInput);
  }
  if (agyWrap) {
    agyWrap.classList.toggle("hidden", !isAgy);
    agyWrap.classList.toggle("flex", isAgy);
  }
  if (ccWrap) {
    ccWrap.classList.toggle("hidden", !isCommandCode);
    ccWrap.classList.toggle("flex", isCommandCode);
  }
  if (isAgy) {
    void loadAgyModels(false);
  }
  if (isCommandCode) {
    void loadCommandCodeModels(false);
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

function syncCommandCodeAuthBarVisibility(provider: string): void {
  const bar = document.getElementById("commandcode-auth-bar");
  if (!bar) return;
  const show = provider === "commandcode";
  bar.classList.toggle("hidden", !show);
  bar.classList.toggle("flex", show);
  if (show) {
    void refreshCommandCodeAuthStatus(false);
  }
  syncGenericCliAuthBarVisibility(provider);
}

let activeGenericCliStatus: GenericCliAuthStatus | null = null;

function isGenericDevCli(provider: string): boolean {
  return provider === "claude_code" || provider === "codex" || provider === "gemini_cli";
}

async function refreshGenericCliAuthStatus(provider: string, showResultToast = false): Promise<void> {
  const badge = document.getElementById("generic-cli-auth-badge");
  const detail = document.getElementById("generic-cli-auth-detail");
  const loginBtn = document.getElementById("generic-cli-login-btn") as HTMLButtonElement | null;
  if (!badge || !detail) return;

  badge.textContent = "Checking...";
  badge.className =
    "shrink-0 rounded-md border border-white/[0.08] bg-[#141415] px-1.5 py-0.5 font-mono text-[10px] font-medium text-[#a1a1a6]";
  try {
    const status = await invoke<GenericCliAuthStatus>("cli_auth_status", { provider });
    activeGenericCliStatus = status;
    if (status.installed && status.authenticated) {
      badge.textContent = "Logged in";
      badge.className =
        "shrink-0 rounded-md border border-[#4cc38a]/35 bg-[#4cc38a]/15 px-1.5 py-0.5 font-mono text-[10px] font-medium text-[#7ad9ab]";
    } else if (status.installed) {
      badge.textContent = "Not logged in";
      badge.className =
        "shrink-0 rounded-md border border-[#e5a93c]/35 bg-[#e5a93c]/15 px-1.5 py-0.5 font-mono text-[10px] font-medium text-[#e5a93c]";
    } else {
      badge.textContent = "CLI missing";
      badge.className =
        "shrink-0 rounded-md border border-[#e5484d]/35 bg-[#e5484d]/15 px-1.5 py-0.5 font-mono text-[10px] font-medium text-[#f2a2a5]";
    }
    detail.textContent = status.detail;
    if (loginBtn) {
      loginBtn.disabled = !status.installed;
      loginBtn.title = status.installed
        ? `Run \`${status.loginCommand}\` in Studio Terminal`
        : "Install the CLI binary first";
    }
    if (showResultToast) {
      showToast(status.detail, !status.installed || !status.authenticated);
    }
  } catch (err) {
    activeGenericCliStatus = null;
    badge.textContent = "Error";
    detail.textContent = String(err);
  }
}

function syncGenericCliAuthBarVisibility(provider: string): void {
  const bar = document.getElementById("generic-cli-auth-bar");
  if (!bar) return;
  const show = isGenericDevCli(provider);
  bar.classList.toggle("hidden", !show);
  bar.classList.toggle("flex", show);
  if (show) {
    void refreshGenericCliAuthStatus(provider, false);
  }
}

export function applyAiConfigToUi(cfg: AiConfig): void {
  studioState.aiConfig = cfg;
  const sel = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
  const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
  const gemKey = document.getElementById("gemini-key-input") as HTMLInputElement | null;
  const antKey = document.getElementById("anthropic-key-input") as HTMLInputElement | null;
  const oaiKey = document.getElementById("openai-key-input") as HTMLInputElement | null;
  const oaiUrl = document.getElementById("openai-url-input") as HTMLInputElement | null;
  const ccKey = document.getElementById("commandcode-key-input") as HTMLInputElement | null;
  const ccBin = document.getElementById("commandcode-bin-input") as HTMLInputElement | null;
  const ollamaUrl = document.getElementById("ollama-url-input") as HTMLInputElement | null;
  const wsInput = document.getElementById("studio-workspace-input") as HTMLInputElement | null;

  const provider = cfg.llmProvider || "gemini";
  if (sel) sel.value = provider;
  if (modelInput) {
    const rawModel = provider === "gemini" ? cfg.geminiModel || "" : cfg.llmModel || "";
    modelInput.value =
      provider !== "ollama" && isLocalOllamaModelName(rawModel) ? "" : rawModel;
    modelInput.placeholder = modelPlaceholderForProvider(provider);
  }
  syncModelPickerForProvider(provider);
  syncCopilotAuthBarVisibility(provider);
  syncCommandCodeAuthBarVisibility(provider);
  if (gemKey) gemKey.value = cfg.geminiApiKey || "";
  if (antKey) antKey.value = cfg.anthropicApiKey || "";
  if (oaiKey) oaiKey.value = cfg.openaiApiKey || "";
  if (oaiUrl) oaiUrl.value = cfg.openaiBaseUrl || "https://api.openai.com/v1";
  if (ccKey) ccKey.value = cfg.commandcodeApiKey || "";
  if (ccBin) ccBin.value = cfg.commandcodeBinPath || "";
  if (ollamaUrl) ollamaUrl.value = cfg.ollamaBaseUrl || "http://localhost:11434";
  if (wsInput) wsInput.value = cfg.workspaceRoot || "";
  updateAiConfigDirtyState();
  updateChatContextStrip();
}

export async function loadAiProviderConfig(): Promise<void> {
  try {
    const cfg = await invoke<AiConfig>("get_ai_config");
    applyAiConfigToUi(cfg);
  } catch (err) {
    showToast(`Gagal memuat konfigurasi AI: ${String(err)}`, true);
  }
}

function renderErrorBubble(
  bubble: HTMLDivElement,
  errorText: string,
  retryPrompt?: string
): void {
  bubble.className =
    "max-w-[92%] space-y-2 rounded-lg border border-rose-500/40 bg-rose-500/15 p-3 text-xs leading-5 text-rose-200";
  bubble.setAttribute("role", "alert");
  bubble.innerHTML = "";

  const textEl = document.createElement("div");
  textEl.className = "whitespace-pre-wrap";
  textEl.textContent = errorText;
  bubble.appendChild(textEl);

  const promptToRetry = retryPrompt ?? bubble.dataset.retryPrompt ?? "";
  if (promptToRetry) {
    bubble.dataset.retryPrompt = promptToRetry;
    const actionRow = document.createElement("div");
    actionRow.className = "flex items-center justify-end";
    const retryBtn = document.createElement("button");
    retryBtn.type = "button";
    retryBtn.dataset.retryMsg = "1";
    retryBtn.setAttribute("aria-label", "Coba kirim ulang pesan ini");
    retryBtn.title = "Kirim ulang prompt ini";
    retryBtn.textContent = "Coba Lagi";
    retryBtn.className = "btn-neutral rounded px-2 py-0.5 text-[11px]";
    actionRow.appendChild(retryBtn);
    bubble.appendChild(actionRow);
  }
}

export function appendChatMessage(
  role: "user" | "assistant" | "error",
  text: string,
  timestamp?: string,
  retryPrompt?: string
): HTMLDivElement | null {
  const container = document.getElementById("chat-messages");
  if (!container) return null;
  const bubble = document.createElement("div");
  if (role === "user") {
    bubble.className =
      "ml-auto max-w-[85%] whitespace-pre-wrap rounded-lg border border-slate-700 bg-slate-800/90 p-3 text-xs leading-5 text-slate-100";
    // ponytail: inline regex highlight for @file/folder tags on escaped HTML
    bubble.innerHTML = escapeHtml(text).replace(
      /(^|[\s(\["'])(@[^\s@,;)\]}"'`]+)/g,
      '$1<span class="rounded bg-cyan-500/20 px-1 font-mono text-cyan-200">$2</span>'
    );
  } else if (role === "error") {
    renderErrorBubble(bubble, text, retryPrompt);
  } else {
    bubble.className =
      "group relative max-w-[92%] rounded-lg border border-slate-700/80 bg-slate-900/90 p-3 text-xs leading-5 text-slate-100";
    bubble.dataset.rawMarkdown = text;
    if (retryPrompt) bubble.dataset.retryPrompt = retryPrompt;
    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.dataset.copyMsg = "1";
    copyBtn.title = "Salin jawaban";
    copyBtn.setAttribute("aria-label", "Salin seluruh jawaban");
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
      container.innerHTML = `<div class="rounded-xl border border-white/[0.08] bg-[#19191b] p-4 text-xs leading-relaxed text-[#a1a1a6]">
        <p class="mb-1.5 text-xs font-medium text-[#ededed]">AI Workspace Chat</p>
        <p>Ready to analyze your project, code symbols, and active files. Select a provider (Gemini, Antigravity, GitHub Copilot, Command Code CLI, OpenAI, Anthropic, or Ollama) and enter a prompt, <code class="rounded-md border border-white/[0.08] bg-[#0f0f10] px-1.5 py-0.5 font-mono text-[11px] text-[#ededed]">@file</code>, or <code class="rounded-md border border-white/[0.08] bg-[#0f0f10] px-1.5 py-0.5 font-mono text-[11px] text-[#ededed]">/review</code>.</p>
      </div>`;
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
  if (countEl) {
    const n = studioState.agentLogs.length;
    countEl.textContent = `${n} action${n === 1 ? "" : "s"}`;
  }
  if (!listEl) return;

  if (studioState.agentLogs.length === 0) {
    listEl.innerHTML = `<div class="text-[#85858b]">No agent tool actions recorded yet. Enable "Agent Mode" in AI Workspace Chat or AI Settings.</div>`;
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
  const toggleKeysBtn = document.getElementById("toggle-keys-btn");
  const keysDrawer = document.getElementById("llm-keys-drawer");
  toggleKeysBtn?.addEventListener("click", () => {
    if (!keysDrawer) return;
    const isNowHidden = keysDrawer.classList.toggle("hidden");
    keysDrawer.classList.toggle("grid", !isNowHidden);
    toggleKeysBtn.setAttribute("aria-expanded", String(!isNowHidden));
  });

  keysDrawer?.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      keysDrawer.classList.add("hidden");
      keysDrawer.classList.remove("grid");
      toggleKeysBtn?.setAttribute("aria-expanded", "false");
      toggleKeysBtn?.focus();
    }
  });

  document.getElementById("include-ws-ctx")?.addEventListener("change", () => {
    updateChatContextStrip();
  });

  // Sync model input & provider auth bars when switching provider dropdown
  document.getElementById("llm-provider-select")?.addEventListener("change", () => {
    const sel = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
    if (!sel || !modelInput) return;
    if (studioState.aiConfig) {
      const rawModel =
        sel.value === "gemini"
          ? studioState.aiConfig.geminiModel || ""
          : studioState.aiConfig.llmModel || "";
      modelInput.value =
        sel.value !== "ollama" && isLocalOllamaModelName(rawModel) ? "" : rawModel;
    } else if (sel.value !== "ollama" && isLocalOllamaModelName(modelInput.value)) {
      modelInput.value = "";
    }
    commandCodeManualModelMode = false;
    modelInput.placeholder = modelPlaceholderForProvider(sel.value);
    syncModelPickerForProvider(sel.value);
    syncCopilotAuthBarVisibility(sel.value);
    syncCommandCodeAuthBarVisibility(sel.value);
    updateAiConfigDirtyState();
  });

  document.getElementById("agy-model-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
    if (modelInput) modelInput.value = target.value;
    updateAiConfigDirtyState();
  });

  document.getElementById("agy-models-refresh-btn")?.addEventListener("click", () => {
    void loadAgyModels(true);
  });

  document.getElementById("commandcode-model-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement | null;
    if (target.value === COMMANDCODE_CUSTOM_MODEL_VALUE) {
      commandCodeManualModelMode = true;
      if (modelInput) {
        modelInput.classList.remove("hidden");
        modelInput.focus();
      }
    } else {
      commandCodeManualModelMode = false;
      if (modelInput) {
        modelInput.value = target.value;
        modelInput.classList.add("hidden");
      }
    }
    updateAiConfigDirtyState();
  });

  document.getElementById("commandcode-models-refresh-btn")?.addEventListener("click", () => {
    void loadCommandCodeModels(true);
  });

  document.getElementById("commandcode-check-auth-btn")?.addEventListener("click", () => {
    void refreshCommandCodeAuthStatus(true);
  });

  document.getElementById("commandcode-login-btn")?.addEventListener("click", async () => {
    try {
      const msg = await invoke<string>("commandcode_start_login");
      showToast(msg);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  const saveInlineCommandCodeToken = async () => {
    const inlineInput = document.getElementById(
      "commandcode-inline-token-input"
    ) as HTMLInputElement | null;
    const inlineSaveBtn = document.getElementById(
      "commandcode-inline-token-save"
    ) as HTMLButtonElement | null;
    const token = inlineInput?.value.trim() ?? "";
    if (!token) {
      showToast("Paste your web token or API key first", true);
      inlineInput?.focus();
      return;
    }
    if (!studioState.aiConfig) await loadAiProviderConfig();
    if (!studioState.aiConfig) return;

    if (inlineSaveBtn) inlineSaveBtn.disabled = true;
    try {
      const nextCfg: AiConfig = {
        ...studioState.aiConfig,
        llmProvider: "commandcode",
        commandcodeApiKey: token,
      };
      const saved = await invoke<AiConfig>("save_ai_config", { config: nextCfg });
      applyAiConfigToUi(saved);
      if (inlineInput) inlineInput.value = "";
      showToast("Command Code token saved");
      await refreshCommandCodeAuthStatus(false);
      await loadCommandCodeModels(true);
    } catch (err) {
      showToast(`Failed to save token: ${String(err)}`, true);
    } finally {
      if (inlineSaveBtn) inlineSaveBtn.disabled = false;
    }
  };

  document.getElementById("commandcode-inline-token-save")?.addEventListener("click", () => {
    void saveInlineCommandCodeToken();
  });

  document.getElementById("commandcode-inline-token-input")?.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void saveInlineCommandCodeToken();
    }
  });

  document.getElementById("generic-cli-check-btn")?.addEventListener("click", () => {
    const provider = (document.getElementById("llm-provider-select") as HTMLSelectElement | null)?.value || "";
    if (isGenericDevCli(provider)) {
      void refreshGenericCliAuthStatus(provider, true);
    }
  });

  document.getElementById("generic-cli-login-btn")?.addEventListener("click", () => {
    const provider = (document.getElementById("llm-provider-select") as HTMLSelectElement | null)?.value || "";
    if (!isGenericDevCli(provider)) return;
    const cmd =
      activeGenericCliStatus?.loginCommand ||
      (provider === "claude_code"
        ? "claude auth login"
        : provider === "codex"
          ? "codex login"
          : "gemini");
    void openTerminalAndRunCommand(cmd);
    showToast(`Opened \`${cmd}\` in Studio Terminal. Click Check Auth once login finishes.`);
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

  for (const id of [
    "llm-model-input",
    "gemini-key-input",
    "openai-key-input",
    "openai-url-input",
    "anthropic-key-input",
    "commandcode-key-input",
    "commandcode-bin-input",
    "ollama-url-input",
    "studio-workspace-input",
  ]) {
    document.getElementById(id)?.addEventListener("input", () => {
      updateAiConfigDirtyState();
    });
  }

  document.getElementById("save-llm-btn")?.addEventListener("click", async () => {
    const saveBtn = document.getElementById("save-llm-btn") as HTMLButtonElement | null;
    if (!studioState.aiConfig) await loadAiProviderConfig();
    if (!studioState.aiConfig) return;
    const sel = document.getElementById("llm-provider-select") as HTMLSelectElement;
    const modelInput = document.getElementById("llm-model-input") as HTMLInputElement;
    const gemKey = document.getElementById("gemini-key-input") as HTMLInputElement;
    const antKey = document.getElementById("anthropic-key-input") as HTMLInputElement;
    const oaiKey = document.getElementById("openai-key-input") as HTMLInputElement;
    const oaiUrl = document.getElementById("openai-url-input") as HTMLInputElement | null;
    const ccKey = document.getElementById("commandcode-key-input") as HTMLInputElement | null;
    const ccBin = document.getElementById("commandcode-bin-input") as HTMLInputElement | null;
    const ollamaUrl = document.getElementById("ollama-url-input") as HTMLInputElement;
    const wsInput = document.getElementById("studio-workspace-input") as HTMLInputElement;

    const provider = sel.value;
    const modelVal = modelInput.value.trim();

    if (saveBtn) {
      saveBtn.disabled = true;
      saveBtn.textContent = "Menyimpan...";
    }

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
          openaiBaseUrl: oaiUrl?.value.trim() || "https://api.openai.com/v1",
          commandcodeApiKey: ccKey?.value.trim() ?? "",
          commandcodeBinPath: ccBin?.value.trim() ?? "",
          ollamaBaseUrl: ollamaUrl.value.trim() || "http://localhost:11434",
          workspaceRoot: wsInput.value.trim(),
        },
      });
      await applyWorkspaceSwitch(saved, false);
      applyAiConfigToUi(saved);
      showToast(`Konfigurasi AI & Settings disinkronkan (${saved.llmProvider})`);
    } catch (err) {
      showToast(String(err), true);
    } finally {
      if (saveBtn) {
        saveBtn.disabled = false;
        saveBtn.textContent = "Simpan";
      }
    }
  });

  // Allow approving/denying Native Agent mutating tools directly inside Studio
  // ponytail: serial FIFO promise chain so concurrent approval events never auto-cancel each other
  let approvalQueue: Promise<void> = Promise.resolve();
  let activeApprovalId: string | null = null;
  let dismissedRemotelyId: string | null = null;
  const resolvedApprovalIds = new Set<string>();

  await listen<ApprovalResolvedPayload>(EVENT_AGENT_APPROVAL_RESOLVED, (event) => {
    const resolvedId = event.payload.id;
    if (resolvedId === "*") {
      if (activeApprovalId) {
        dismissedRemotelyId = activeApprovalId;
        dismissActiveModal();
      }
      return;
    }
    resolvedApprovalIds.add(resolvedId);
    if (activeApprovalId === resolvedId) {
      dismissedRemotelyId = resolvedId;
      dismissActiveModal();
    }
  });

  await listen<ApprovalRequestPayload>(EVENT_AGENT_APPROVAL, (event) => {
    const req = event.payload;
    if (req.targetWindow && req.targetWindow !== studioState.currentWindowLabel) {
      return;
    }
    approvalQueue = approvalQueue.then(async () => {
      if (resolvedApprovalIds.delete(req.id)) {
        return;
      }
      activeApprovalId = req.id;
      const isDiff = req.tool === "edit_file" || req.tool === "write_file";
      const isHighRisk = req.tool === "run_command" || req.tool === "browser_run_js";
      const titlePrefix = req.contextLabel ? `${req.contextLabel} · ` : "";
      const { approved, allowAllSession } = await openApprovalModal(
        `${titlePrefix}Izin Agent (${req.tool})`,
        req.detail,
        { summary: req.summary, isDiff, isHighRisk }
      );
      const wasRemote = dismissedRemotelyId === req.id;
      if (activeApprovalId === req.id) activeApprovalId = null;
      if (wasRemote) {
        dismissedRemotelyId = null;
        return;
      }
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
  const chatStopBtn = document.getElementById("chat-stop-btn") as HTMLButtonElement | null;
  const agentStopBtn = document.getElementById("studio-agent-stop-btn");
  const activeStreams = new Map<string, HTMLDivElement>();
  let activeNonAgentStreamId: string | null = null;
  let lastStreamWasCancelled = false;

  await listen<ChatStreamPayload>(EVENT_CHAT_STREAM, (event) => {
    const { streamId, chunk, done, cancelled, error } = event.payload;
    const bubble = activeStreams.get(streamId);
    if (!bubble) return;
    const container = document.getElementById("chat-messages");

    if (error) {
      renderErrorBubble(bubble, error, bubble.dataset.retryPrompt);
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

    if (cancelled) {
      lastStreamWasCancelled = true;
      if (bubble.dataset.placeholder === "1") {
        bubble.dataset.placeholder = "0";
        setAssistantBubbleMarkdown(bubble, "");
      }
      if (!bubble.querySelector("[data-stopped-note]")) {
        const note = document.createElement("div");
        note.dataset.stoppedNote = "1";
        note.className = "mt-2 border-t border-slate-800 pt-1.5 text-[11px] text-slate-400";
        note.textContent = "Respon dihentikan oleh pengguna.";
        bubble.appendChild(note);
      }
      activeStreams.delete(streamId);
      return;
    }

    if (done) {
      activeStreams.delete(streamId);
    }
  });

  chatStopBtn?.addEventListener("click", async () => {
    if (!activeNonAgentStreamId) return;
    chatStopBtn.disabled = true;
    chatStopBtn.textContent = "Menghentikan...";
    try {
      await invoke<boolean>("studio_ai_chat_cancel", { streamId: activeNonAgentStreamId });
    } catch (err) {
      showToast(String(err), true);
      chatStopBtn.disabled = false;
      chatStopBtn.textContent = "Stop";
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
      useAgent ? "Agent sedang menganalisis & menjalankan tools..." : "Menunggu respon...",
      undefined,
      trimmedRaw
    );
    if (bubble) {
      bubble.dataset.placeholder = "1";
      activeStreams.set(streamId, bubble);
    }

    lastStreamWasCancelled = false;
    if (chatSendBtn) {
      chatSendBtn.disabled = true;
      chatSendBtn.textContent = useAgent ? "Agent..." : "Streaming...";
    }
    if (!useAgent) {
      activeNonAgentStreamId = streamId;
      chatSendBtn?.classList.add("hidden");
      if (chatStopBtn) {
        chatStopBtn.disabled = false;
        chatStopBtn.textContent = "Stop";
        chatStopBtn.classList.remove("hidden");
      }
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
              : provider === "commandcode"
                ? "Command Code Agent memulai sesi..."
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
        !lastStreamWasCancelled &&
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
        renderErrorBubble(bubble, String(err), trimmedRaw);
      } else {
        appendChatMessage("error", String(err), undefined, trimmedRaw);
      }
    } finally {
      isStudioAgentRunning = false;
      activeNonAgentStreamId = null;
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
      if (chatStopBtn) {
        chatStopBtn.classList.add("hidden");
        chatStopBtn.disabled = false;
        chatStopBtn.textContent = "Stop";
      }
      if (chatSendBtn) {
        chatSendBtn.classList.remove("hidden");
        chatSendBtn.disabled = false;
        chatSendBtn.textContent = "Kirim";
      }
      if (lastStreamWasCancelled && chatInput instanceof HTMLTextAreaElement) {
        chatInput.focus();
      }
    }
  };

  studioState.sendChatPromptFn = executeChatPrompt;

  // Delegated click handler for assistant message copy, per-code-block copy, and error retry
  document.getElementById("chat-messages")?.addEventListener("click", async (event) => {
    const target = event.target as HTMLElement | null;
    if (!target) return;

    const retryBtn = target.closest<HTMLButtonElement>("[data-retry-msg]");
    if (retryBtn) {
      if (chatSendBtn?.disabled || activeNonAgentStreamId) return;
      const bubble = retryBtn.closest<HTMLDivElement>("[data-retry-prompt]");
      const retryPrompt = bubble?.dataset.retryPrompt?.trim();
      if (retryPrompt) {
        await executeChatPrompt(retryPrompt);
      }
      return;
    }

    const copyCodeBtn = target.closest<HTMLButtonElement>("[data-copy-code]");
    if (copyCodeBtn) {
      const codeEl = copyCodeBtn.closest(".chat-code-block")?.querySelector("code");
      const codeText = codeEl?.textContent ?? "";
      if (!codeText) return;
      try {
        await navigator.clipboard.writeText(codeText);
        copyCodeBtn.textContent = "Tersalin";
        copyCodeBtn.setAttribute("aria-label", "Kode tersalin");
        copyCodeBtn.classList.add("text-emerald-300", "border-emerald-500/40");
        window.setTimeout(() => {
          copyCodeBtn.textContent = "Salin Kode";
          copyCodeBtn.setAttribute("aria-label", "Salin potongan kode");
          copyCodeBtn.classList.remove("text-emerald-300", "border-emerald-500/40");
        }, 1500);
      } catch {
        showToast("Gagal menyalin potongan kode ke clipboard.", true);
      }
      return;
    }

    const btn = target.closest<HTMLButtonElement>("[data-copy-msg]");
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
  const mentionCtrl =
    chatInput instanceof HTMLTextAreaElement
      ? attachFileMentionAutocomplete(
          chatInput,
          document.getElementById("chat-mention-menu"),
          resizeChatInput
        )
      : null;

  if (chatInput instanceof HTMLTextAreaElement) {
    chatInput.addEventListener("input", resizeChatInput);
    chatInput.addEventListener("keydown", (event) => {
      if (event.defaultPrevented) return;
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
    mentionCtrl?.close();
    chatInput.value = "";
    resizeChatInput();
    await executeChatPrompt(rawPrompt);
  });
}

/** Attaches `@file/folder` workspace mention autocomplete to any `<input>` or `<textarea>`. */
export function attachFileMentionAutocomplete(
  input: HTMLInputElement | HTMLTextAreaElement,
  menu: HTMLElement | null,
  onApplied?: () => void
): { close: () => void } {
  let items: WorkspaceEntry[] = [];
  let activeIdx = 0;
  let range: { start: number; end: number } | null = null;
  let fetchSeq = 0;

  const close = () => {
    items = [];
    activeIdx = 0;
    range = null;
    if (menu) {
      menu.classList.add("hidden");
      menu.innerHTML = "";
    }
  };

  const apply = (entry: WorkspaceEntry) => {
    if (!range) return;
    const tag = `@${entry.path}${entry.isDir ? "/" : ""} `;
    const before = input.value.slice(0, range.start);
    const after = input.value.slice(range.end);
    input.value = `${before}${tag}${after}`;
    const nextPos = before.length + tag.length;
    input.setSelectionRange(nextPos, nextPos);
    onApplied?.();
    close();
    input.focus();
  };

  const render = () => {
    if (!menu || items.length === 0) {
      close();
      return;
    }
    menu.innerHTML = "";
    items.forEach((entry, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      const active = idx === activeIdx;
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
        apply(entry);
      });
      menu.appendChild(btn);
      if (active) btn.scrollIntoView({ block: "nearest" });
    });
    menu.classList.remove("hidden");
  };

  const update = async () => {
    if (!menu) return;
    const cursor = input.selectionStart ?? input.value.length;
    const beforeCursor = input.value.slice(0, cursor);
    const match = beforeCursor.match(/(^|[\s(\["'])@([^\s@]*)$/);
    if (!match) {
      close();
      return;
    }

    const prefixLen = match[1]?.length ?? 0;
    const query = (match[2] ?? "").toLowerCase();
    const start = (match.index ?? 0) + prefixLen;
    const seq = ++fetchSeq;

    let entries = studioState.workspacePathsCache;
    if (!entries) {
      try {
        entries = await invoke<WorkspaceEntry[]>("workspace_list_all_paths", { maxEntries: 600 });
        studioState.workspacePathsCache = entries;
      } catch {
        close();
        return;
      }
    }
    if (seq !== fetchSeq) return;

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
      close();
      return;
    }
    range = { start, end: cursor };
    items = matched;
    activeIdx = Math.min(activeIdx, matched.length - 1);
    render();
  };

  input.addEventListener("input", () => {
    void update();
  });
  input.addEventListener("click", () => {
    void update();
  });
  input.addEventListener("blur", () => {
    close();
  });
  input.addEventListener("keydown", (rawEvent) => {
    const event = rawEvent as KeyboardEvent;
    if (items.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      activeIdx = (activeIdx + 1) % items.length;
      render();
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      activeIdx = (activeIdx - 1 + items.length) % items.length;
      render();
      return;
    }
    if ((event.key === "Enter" || event.key === "Tab") && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      const chosen = items[activeIdx];
      if (chosen) apply(chosen);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      close();
    }
  });

  return { close };
}

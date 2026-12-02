import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { renderMarkdownToHtml } from "./markdownPreview";
import { detectLanguage, highlightCode } from "./syntaxHighlight";
import {
  ActivityChangedPayload,
  AgentLogEntry,
  AiConfig,
  ApprovalRequestPayload,
  ChatStreamPayload,
  ClipboardEntry,
  CustomMacro,
  EVENT_ACTIVITY_CHANGED,
  EVENT_AGENT_APPROVAL,
  EVENT_AGENT_LOG,
  EVENT_AI_CONFIG_CHANGED,
  EVENT_CHAT_STREAM,
  EVENT_CLIPBOARD_CHANGED,
  EVENT_SETTINGS_CHANGED,
  EVENT_TERMINAL_EXIT,
  EVENT_TERMINAL_OUTPUT,
  GitBranchesInfo,
  GitFileStatus,
  MacroRunResult,
  PetSettings,
  SearchMatch,
  StudioChatMessage,
  TerminalOutputPayload,
  TerminalStatus,
  WorkspaceEntry,
  WorkspaceInfo,
} from "./types";

interface OpenTab {
  path: string;
  content: string;
  savedContent: string;
}

const openTabs = new Map<string, OpenTab>();
let activeFilePath: string | null = null;
let expandedDirs = new Set<string>();
let gitStatusMap = new Map<string, string>();
let macrosList: CustomMacro[] = [];
let aiConfig: AiConfig | null = null;
let activeWorkspaceRoot = "";
let renderTreeSeq = 0;
let workspaceSwitchInFlight = "";
let termHistory: string[] = [];
let termHistoryIdx = -1;
let wordWrapEnabled = false;
let explorerFilterQuery = "";
let sidePaneMode: "none" | "markdown" | "split" = "none";
let splitPinnedPath: string | null = null;
let splitPinnedContent = "";

// Find & Replace state
let findMatches: number[] = [];
let findCurrentIdx = -1;

const toastEl = document.getElementById("studio-toast");
let toastTimer: number | null = null;

function showToast(msg: string, isError = false): void {
  if (!toastEl) return;
  toastEl.textContent = msg;
  toastEl.className = `truncate text-[11px] ${isError ? "text-rose-300" : "text-cyan-300"}`;
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    if (toastEl) toastEl.textContent = "";
  }, 4500);
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function stripAnsi(text: string): string {
  return text.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "");
}

// ============================================================================
// Custom In-Page Modal (macOS WKWebView-safe replacement for prompt/confirm)
// ============================================================================

let activeModalCancel: (() => void) | null = null;

function restoreStudioViewportAfterModal(): void {
  window.scrollTo(0, 0);
  document.documentElement.scrollTop = 0;
  document.body.scrollTop = 0;
  if (activeFilePath) {
    const textarea = document.getElementById("editor-textarea");
    if (textarea instanceof HTMLTextAreaElement && !textarea.disabled) {
      textarea.focus({ preventScroll: true });
    }
    syncEditorVisuals();
  }
}

function openPromptModal(
  title: string,
  desc: string,
  defaultValue = "",
  okLabel = "Simpan"
): Promise<string | null> {
  if (activeModalCancel) {
    activeModalCancel();
  }

  return new Promise((resolve) => {
    const modal = document.getElementById("studio-modal");
    const form = document.getElementById("studio-modal-form");
    const titleEl = document.getElementById("studio-modal-title");
    const descEl = document.getElementById("studio-modal-desc");
    const inputEl = document.getElementById("studio-modal-input") as HTMLInputElement | null;
    const cancelBtn = document.getElementById("studio-modal-cancel");
    const okBtn = document.getElementById("studio-modal-ok");

    if (!modal || !form || !titleEl || !descEl || !inputEl || !cancelBtn || !okBtn) {
      resolve(null);
      return;
    }

    titleEl.textContent = title;
    descEl.textContent = desc;
    inputEl.classList.remove("hidden");
    inputEl.value = defaultValue;
    okBtn.textContent = okLabel;
    modal.style.display = "flex";

    let closed = false;
    const cleanup = (val: string | null) => {
      if (closed) return;
      closed = true;
      activeModalCancel = null;
      modal.style.display = "none";
      inputEl.blur();
      form.removeEventListener("submit", onSubmit);
      cancelBtn.removeEventListener("click", onCancel);
      modal.removeEventListener("click", onBackdropClick);
      window.removeEventListener("keydown", onKey, true);
      restoreStudioViewportAfterModal();
      resolve(val);
    };

    const onSubmit = (e: Event) => {
      e.preventDefault();
      cleanup(inputEl.value.trim() || null);
    };
    const onCancel = (e?: Event) => {
      e?.preventDefault();
      cleanup(null);
    };
    const onBackdropClick = (e: MouseEvent) => {
      if (e.target === modal) {
        cleanup(null);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        cleanup(null);
      }
    };

    activeModalCancel = () => cleanup(null);
    form.addEventListener("submit", onSubmit);
    cancelBtn.addEventListener("click", onCancel);
    modal.addEventListener("click", onBackdropClick);
    window.addEventListener("keydown", onKey, true);

    window.setTimeout(() => {
      if (closed) return;
      inputEl.focus({ preventScroll: true });
      inputEl.select();
    }, 10);
  });
}

function openApprovalModal(
  title: string,
  desc: string
): Promise<{ approved: boolean; allowAllSession: boolean }> {
  if (activeModalCancel) {
    activeModalCancel();
  }

  return new Promise((resolve) => {
    const modal = document.getElementById("studio-modal");
    const form = document.getElementById("studio-modal-form");
    const titleEl = document.getElementById("studio-modal-title");
    const descEl = document.getElementById("studio-modal-desc");
    const inputEl = document.getElementById("studio-modal-input");
    const cancelBtn = document.getElementById("studio-modal-cancel");
    const allowAllBtn = document.getElementById("studio-modal-allow-all");
    const okBtn = document.getElementById("studio-modal-ok");

    if (!modal || !form || !titleEl || !descEl || !inputEl || !cancelBtn || !okBtn) {
      resolve({ approved: false, allowAllSession: false });
      return;
    }

    titleEl.textContent = title;
    descEl.textContent = desc;
    inputEl.classList.add("hidden");
    okBtn.textContent = "Izinkan";
    allowAllBtn?.classList.remove("hidden");
    modal.style.display = "flex";

    let closed = false;
    const cleanup = (result: { approved: boolean; allowAllSession: boolean }) => {
      if (closed) return;
      closed = true;
      activeModalCancel = null;
      modal.style.display = "none";
      allowAllBtn?.classList.add("hidden");
      form.removeEventListener("submit", onSubmit);
      cancelBtn.removeEventListener("click", onCancel);
      allowAllBtn?.removeEventListener("click", onAllowAll);
      modal.removeEventListener("click", onBackdropClick);
      window.removeEventListener("keydown", onKey, true);
      restoreStudioViewportAfterModal();
      resolve(result);
    };

    const onSubmit = (e: Event) => {
      e.preventDefault();
      cleanup({ approved: true, allowAllSession: false });
    };
    const onAllowAll = (e: Event) => {
      e.preventDefault();
      cleanup({ approved: true, allowAllSession: true });
    };
    const onCancel = (e?: Event) => {
      e?.preventDefault();
      cleanup({ approved: false, allowAllSession: false });
    };
    const onBackdropClick = (e: MouseEvent) => {
      if (e.target === modal) cleanup({ approved: false, allowAllSession: false });
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        cleanup({ approved: false, allowAllSession: false });
      }
    };

    activeModalCancel = () => cleanup({ approved: false, allowAllSession: false });
    form.addEventListener("submit", onSubmit);
    cancelBtn.addEventListener("click", onCancel);
    allowAllBtn?.addEventListener("click", onAllowAll);
    modal.addEventListener("click", onBackdropClick);
    window.addEventListener("keydown", onKey, true);
    okBtn.focus({ preventScroll: true });
  });
}

function openConfirmModal(
  title: string,
  desc: string,
  okLabel = "Lanjutkan"
): Promise<boolean> {
  if (activeModalCancel) {
    activeModalCancel();
  }

  return new Promise((resolve) => {
    const modal = document.getElementById("studio-modal");
    const form = document.getElementById("studio-modal-form");
    const titleEl = document.getElementById("studio-modal-title");
    const descEl = document.getElementById("studio-modal-desc");
    const inputEl = document.getElementById("studio-modal-input");
    const cancelBtn = document.getElementById("studio-modal-cancel");
    const okBtn = document.getElementById("studio-modal-ok");

    if (!modal || !form || !titleEl || !descEl || !inputEl || !cancelBtn || !okBtn) {
      resolve(false);
      return;
    }

    titleEl.textContent = title;
    descEl.textContent = desc;
    inputEl.classList.add("hidden");
    okBtn.textContent = okLabel;
    modal.style.display = "flex";

    let closed = false;
    const cleanup = (val: boolean) => {
      if (closed) return;
      closed = true;
      activeModalCancel = null;
      modal.style.display = "none";
      form.removeEventListener("submit", onSubmit);
      cancelBtn.removeEventListener("click", onCancel);
      modal.removeEventListener("click", onBackdropClick);
      window.removeEventListener("keydown", onKey, true);
      restoreStudioViewportAfterModal();
      resolve(val);
    };

    const onSubmit = (e: Event) => {
      e.preventDefault();
      cleanup(true);
    };
    const onCancel = (e?: Event) => {
      e?.preventDefault();
      cleanup(false);
    };
    const onBackdropClick = (e: MouseEvent) => {
      if (e.target === modal) {
        cleanup(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        cleanup(false);
      }
    };

    activeModalCancel = () => cleanup(false);
    form.addEventListener("submit", onSubmit);
    cancelBtn.addEventListener("click", onCancel);
    modal.addEventListener("click", onBackdropClick);
    window.addEventListener("keydown", onKey, true);
    okBtn.focus({ preventScroll: true });
  });
}

function switchTab(tabName: string): void {
  document.querySelectorAll<HTMLButtonElement>(".studio-tab").forEach((btn) => {
    const active = btn.dataset.tab === tabName;
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("btn-neutral", !active);
  });

  document.querySelectorAll<HTMLElement>(".studio-panel").forEach((panel) => {
    const match = panel.id === `panel-${tabName}`;
    panel.classList.toggle("hidden", !match);
    if (panel.id !== "panel-macros" && panel.id !== "panel-appearance") {
      panel.classList.toggle("flex", match);
    }
  });
}

// ============================================================================
// 1. Workspace File Explorer, Multi-Tab Editor, Syntax Highlighting & Git Diff
// ============================================================================

function normalizeWorkspacePath(raw: string): string {
  const trimmed = (raw ?? "").trim();
  if (trimmed === "/" || trimmed === "\\") return trimmed;
  return trimmed.replace(/[\\/]+$/, "");
}

async function applyWorkspaceSwitch(nextCfg: AiConfig, notify = true): Promise<void> {
  applyAiConfigToUi(nextCfg);

  const normalizedNext = normalizeWorkspacePath(nextCfg.workspaceRoot ?? "");
  // Deduplicate if both direct invoke() and EVENT_AI_CONFIG_CHANGED fire for the same target
  if (normalizedNext === activeWorkspaceRoot || normalizedNext === workspaceSwitchInFlight) {
    return;
  }

  workspaceSwitchInFlight = normalizedNext;
  try {
    activeWorkspaceRoot = normalizedNext;
    openTabs.clear();
    expandedDirs.clear();
    explorerFilterQuery = "";

    const filterInput = document.getElementById("explorer-filter") as HTMLInputElement | null;
    if (filterInput) filterInput.value = "";

    // Reset side pane (Split View / Markdown Preview) and Find bar from previous workspace
    sidePaneMode = "none";
    splitPinnedPath = null;
    splitPinnedContent = "";
    renderEditorSidePane();
    closeFindBar();

    // Clear stale Search & Diff panels from previous workspace
    const searchResultsEl = document.getElementById("global-search-results");
    if (searchResultsEl) {
      searchResultsEl.innerHTML = `<div class="p-3 text-slate-500">Masukkan kata kunci untuk mencari di seluruh workspace.</div>`;
    }
    const diffViewerEl = document.getElementById("diff-viewer");
    if (diffViewerEl) diffViewerEl.innerHTML = "";
    const diffTitleEl = document.getElementById("diff-title");
    if (diffTitleEl) diffTitleEl.textContent = "Git Diff (Seluruh Workspace)";
    const gitReviewBox = document.getElementById("git-review-box");
    if (gitReviewBox) gitReviewBox.classList.add("hidden");

    // Clear active editor without firing an unawaited concurrent renderFileTree()
    activateEditorTab(null, true);

    await refreshWorkspace();
    await loadStudioChatHistory();

    try {
      const st = await invoke<TerminalStatus>("terminal_start", {
        cwd: nextCfg.workspaceRoot || null,
      });
      updateTerminalBadge(st);
    } catch {
      // ignore if workspace path is invalid
    }

    restoreStudioViewportAfterModal();
    if (notify) {
      showToast(`Workspace diperbarui: ${activeWorkspaceRoot || "(Default)"}`);
    }
  } finally {
    if (workspaceSwitchInFlight === normalizedNext) {
      workspaceSwitchInFlight = "";
    }
  }
}

async function refreshWorkspace(): Promise<void> {
  try {
    const info = await invoke<WorkspaceInfo>("workspace_get_info");
    activeWorkspaceRoot = normalizeWorkspacePath(info.root);
    const rootEl = document.getElementById("ws-root-label");
    const branchEl = document.getElementById("ws-branch-badge");
    if (rootEl) rootEl.textContent = info.root || "(Workspace belum diatur)";
    if (branchEl) {
      if (info.gitBranch) {
        branchEl.textContent = `git:${info.gitBranch}`;
        branchEl.classList.remove("hidden");
      } else {
        branchEl.classList.add("hidden");
      }
    }
  } catch (err) {
    showToast(`Gagal memuat info workspace: ${String(err)}`, true);
  }

  await refreshGitStatus();
  await renderFileTree();
  await loadRecentWorkspaces();
}

async function loadRecentWorkspaces(): Promise<void> {
  const select = document.getElementById("recent-ws-select") as HTMLSelectElement | null;
  if (!select) return;
  try {
    const items = await invoke<string[]>("workspace_get_recent");
    const current = aiConfig?.workspaceRoot ?? "";
    select.innerHTML = `<option value="">Recent (${items.length})...</option>`;
    for (const dir of items) {
      const opt = document.createElement("option");
      opt.value = dir;
      const folderName = dir.split("/").filter(Boolean).pop() ?? dir;
      opt.textContent = dir === current ? `● ${folderName}` : folderName;
      opt.title = dir;
      select.appendChild(opt);
    }
  } catch {
    // ignore
  }
}

async function openFileAtLine(relPath: string, lineNumber: number): Promise<void> {
  await openFileInEditor(relPath);
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const scrollContainer = document.getElementById("editor-scroll");
  if (!textarea) return;

  const lines = textarea.value.split("\n");
  const targetIdx = Math.max(0, Math.min(lines.length - 1, lineNumber - 1));
  let offset = 0;
  for (let i = 0; i < targetIdx; i++) {
    offset += (lines[i]?.length ?? 0) + 1;
  }
  const endOffset = offset + (lines[targetIdx]?.length ?? 0);

  textarea.focus({ preventScroll: true });
  textarea.setSelectionRange(offset, endOffset);
  if (scrollContainer) {
    scrollContainer.scrollTop = Math.max(0, targetIdx * 20 - scrollContainer.clientHeight / 3);
  }
  syncEditorVisuals();
}

async function runGlobalSearch(query: string): Promise<void> {
  const resultsEl = document.getElementById("global-search-results");
  const countEl = document.getElementById("global-search-count");
  if (!resultsEl) return;

  const trimmed = query.trim();
  if (!trimmed) {
    if (countEl) countEl.textContent = "";
    resultsEl.innerHTML = `<div class="text-slate-400">Masukkan kata kunci pencarian.</div>`;
    return;
  }

  resultsEl.innerHTML = `<div class="text-cyan-300">Mencari '${escapeHtml(trimmed)}'...</div>`;
  try {
    const matches = await invoke<SearchMatch[]>("workspace_search", {
      query: trimmed,
      maxResults: 200,
    });
    if (countEl) countEl.textContent = `${matches.length} hasil`;
    if (matches.length === 0) {
      resultsEl.innerHTML = `<div class="text-slate-400">Tidak ditemukan kecocokan untuk '${escapeHtml(trimmed)}'.</div>`;
      return;
    }

    resultsEl.innerHTML = "";
    for (const m of matches) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className =
        "flex w-full flex-col rounded border border-slate-800/80 bg-slate-900/60 px-2.5 py-1.5 text-left transition hover:border-cyan-500/50 hover:bg-slate-800/80";
      btn.innerHTML = `
        <div class="flex items-center justify-between gap-2">
          <span class="font-semibold text-cyan-300">${escapeHtml(m.path)}</span>
          <span class="rounded bg-slate-800 px-1.5 py-0.5 text-[10px] text-amber-300">Ln ${m.line}</span>
        </div>
        <div class="mt-0.5 truncate text-slate-300">${escapeHtml(m.preview)}</div>
      `;
      btn.addEventListener("click", () => {
        void openFileAtLine(m.path, m.line);
      });
      resultsEl.appendChild(btn);
    }
  } catch (err) {
    resultsEl.innerHTML = `<div class="text-rose-300">${escapeHtml(String(err))}</div>`;
  }
}

async function refreshGitStatus(): Promise<void> {
  const listEl = document.getElementById("git-status-list");
  const panelFilesEl = document.getElementById("git-panel-files");
  const branchSelect = document.getElementById("git-branch-select") as HTMLSelectElement | null;
  gitStatusMap.clear();
  try {
    const [items, branchInfo] = await Promise.all([
      invoke<GitFileStatus[]>("workspace_git_status"),
      invoke<GitBranchesInfo>("workspace_git_branches").catch(() => null),
    ]);
    items.forEach((item) => gitStatusMap.set(item.path, item.status));

    if (branchSelect && branchInfo) {
      branchSelect.innerHTML = "";
      for (const b of branchInfo.branches) {
        const opt = document.createElement("option");
        opt.value = b;
        opt.textContent = b === branchInfo.current ? `⎇ ${b}` : b;
        opt.selected = b === branchInfo.current;
        branchSelect.appendChild(opt);
      }
    }

    if (listEl) {
      if (items.length === 0) {
        listEl.innerHTML = `<div class="px-2 py-1 text-[10px] text-slate-500">Working tree bersih</div>`;
      } else {
        listEl.innerHTML = "";
        for (const item of items) {
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className =
            "flex w-full items-center justify-between rounded px-1.5 py-0.5 text-left hover:bg-slate-800";
          const badgeColor = item.staged
            ? "text-emerald-400"
            : item.status.includes("D")
              ? "text-rose-400"
              : "text-amber-300";
          btn.innerHTML = `<span class="truncate text-slate-200">${escapeHtml(item.path)}</span><span class="ml-1.5 shrink-0 font-bold ${badgeColor}">${escapeHtml(item.status)}</span>`;
          btn.addEventListener("click", () => {
            void loadGitDiff(item.path);
          });
          listEl.appendChild(btn);
        }
      }
    }

    if (panelFilesEl) {
      if (items.length === 0) {
        panelFilesEl.innerHTML = `<div class="px-1.5 py-1 text-[10px] text-slate-500">Working tree bersih — tidak ada file yang berubah.</div>`;
      } else {
        panelFilesEl.innerHTML = "";
        for (const item of items) {
          const row = document.createElement("div");
          row.className =
            "flex items-center justify-between gap-2 rounded bg-slate-900/80 px-2 py-1 hover:bg-slate-800/80";

          const infoBtn = document.createElement("button");
          infoBtn.type = "button";
          infoBtn.className = "flex min-w-0 flex-1 items-center gap-2 text-left";
          const tagCls = item.staged ? "text-emerald-300" : "text-amber-300";
          infoBtn.innerHTML = `<span class="w-6 shrink-0 font-bold ${tagCls}">${escapeHtml(item.status)}</span><span class="truncate text-slate-200">${escapeHtml(item.path)}</span>${item.staged ? `<span class="rounded bg-emerald-500/20 px-1 text-[9px] text-emerald-300">staged</span>` : ""}`;
          infoBtn.addEventListener("click", () => void loadGitDiff(item.path));
          row.appendChild(infoBtn);

          const actions = document.createElement("div");
          actions.className = "flex shrink-0 items-center gap-1";

          if (item.unstaged) {
            const stageBtn = document.createElement("button");
            stageBtn.type = "button";
            stageBtn.textContent = "Stage";
            stageBtn.className = "btn-success rounded px-1.5 py-0.5 text-[10px]";
            stageBtn.addEventListener("click", async () => {
              try {
                await invoke("workspace_git_stage", { relPath: item.path });
                await refreshGitStatus();
                showToast(`Staged: ${item.path}`);
              } catch (err) {
                showToast(String(err), true);
              }
            });
            actions.appendChild(stageBtn);
          }

          if (item.staged) {
            const unstageBtn = document.createElement("button");
            unstageBtn.type = "button";
            unstageBtn.textContent = "Unstage";
            unstageBtn.className = "btn-neutral rounded px-1.5 py-0.5 text-[10px]";
            unstageBtn.addEventListener("click", async () => {
              try {
                await invoke("workspace_git_unstage", { relPath: item.path });
                await refreshGitStatus();
                showToast(`Unstaged: ${item.path}`);
              } catch (err) {
                showToast(String(err), true);
              }
            });
            actions.appendChild(unstageBtn);
          }

          if (item.unstaged && !item.status.includes("?")) {
            const discardBtn = document.createElement("button");
            discardBtn.type = "button";
            discardBtn.textContent = "Discard";
            discardBtn.className = "btn-danger rounded px-1.5 py-0.5 text-[10px]";
            discardBtn.addEventListener("click", async () => {
              const ok = await openConfirmModal(
                "Batalkan Perubahan",
                `Kembalikan '${item.path}' ke kondisi commit terakhir? Perubahan lokal akan hilang.`,
                "Discard"
              );
              if (!ok) return;
              try {
                await invoke("workspace_git_discard", { relPath: item.path });
                await refreshGitStatus();
                if (activeFilePath === item.path) {
                  await openFileInEditor(item.path, true);
                }
                await loadGitDiff();
                showToast(`Perubahan dibatalkan: ${item.path}`);
              } catch (err) {
                showToast(String(err), true);
              }
            });
            actions.appendChild(discardBtn);
          }

          row.appendChild(actions);
          panelFilesEl.appendChild(row);
        }
      }
    }
  } catch {
    if (branchSelect) {
      branchSelect.innerHTML = `<option value="">(Bukan Git)</option>`;
    }
    if (listEl) {
      listEl.innerHTML = `<div class="px-2 py-1 text-[10px] text-slate-500">Bukan repo Git</div>`;
    }
    if (panelFilesEl) {
      panelFilesEl.innerHTML = `<div class="px-1.5 py-1 text-[10px] text-slate-500">Workspace bukan repositori Git.</div>`;
    }
  }
}

async function renderFileTree(): Promise<void> {
  const treeEl = document.getElementById("file-tree");
  if (!treeEl) return;
  const seq = ++renderTreeSeq;
  const fragment = document.createDocumentFragment();
  await appendDirEntries(fragment, ".", 0, seq);
  if (seq !== renderTreeSeq) return;
  treeEl.innerHTML = "";
  treeEl.appendChild(fragment);
}

async function appendDirEntries(
  container: HTMLElement | DocumentFragment,
  relPath: string,
  depth: number,
  seq: number
): Promise<void> {
  let entries: WorkspaceEntry[] = [];
  try {
    entries = await invoke<WorkspaceEntry[]>("workspace_list_tree", { relPath });
  } catch (err) {
    if (seq !== renderTreeSeq) return;
    const errDiv = document.createElement("div");
    errDiv.className = "px-2 py-1 text-rose-400";
    errDiv.textContent = String(err);
    container.appendChild(errDiv);
    return;
  }

  if (seq !== renderTreeSeq) return;

  const filterLc = explorerFilterQuery.trim().toLowerCase();

  for (const entry of entries) {
    if (
      filterLc &&
      !entry.isDir &&
      !entry.name.toLowerCase().includes(filterLc) &&
      !entry.path.toLowerCase().includes(filterLc)
    ) {
      continue;
    }

    const row = document.createElement("button");
    row.type = "button";
    const isSelected = activeFilePath === entry.path;
    row.className = `flex w-full items-center gap-1.5 rounded px-1.5 py-0.5 text-left transition ${
      isSelected
        ? "bg-cyan-500/25 text-cyan-200"
        : "text-slate-300 hover:bg-slate-800/80"
    }`;
    row.style.paddingLeft = `${depth * 12 + 6}px`;

    const isExpanded = expandedDirs.has(entry.path);
    const icon = entry.isDir ? (isExpanded ? "▾" : "▸") : "·";
    const gitMark = gitStatusMap.get(entry.path);
    const gitBadge = gitMark
      ? `<span class="ml-auto text-[10px] font-bold text-amber-300">${escapeHtml(gitMark)}</span>`
      : "";

    row.innerHTML = `<span class="w-3 shrink-0 text-slate-500">${icon}</span><span class="truncate ${entry.isDir ? "font-medium text-cyan-100" : ""}">${escapeHtml(entry.name)}</span>${gitBadge}`;

    row.addEventListener("click", () => {
      if (entry.isDir) {
        if (expandedDirs.has(entry.path)) {
          expandedDirs.delete(entry.path);
        } else {
          expandedDirs.add(entry.path);
        }
        void renderFileTree();
      } else {
        void openFileInEditor(entry.path);
      }
    });

    container.appendChild(row);

    if (entry.isDir && isExpanded) {
      await appendDirEntries(container, entry.path, depth + 1, seq);
    }
  }
}

function setEditorToolbarEnabled(_enabled: boolean): void {
  // Keep toolbar buttons interactive so clicking them before opening a file
  // shows a clear guidance toast or performs a workspace-level action.
}

function renderEditorTabs(): void {
  const tabsEl = document.getElementById("editor-tabs");
  if (!tabsEl) return;

  if (openTabs.size === 0) {
    tabsEl.innerHTML = `<span class="text-[10px] text-slate-500">Belum ada file terbuka</span>`;
    return;
  }

  tabsEl.innerHTML = "";
  for (const [path, tab] of openTabs.entries()) {
    const isActive = path === activeFilePath;
    const isDirty = tab.content !== tab.savedContent;
    const baseName = path.split("/").pop() ?? path;

    const pill = document.createElement("div");
    pill.title = path;
    pill.className = `flex shrink-0 cursor-pointer items-center gap-1.5 rounded-md border px-2 py-0.5 font-mono text-[11px] transition ${
      isActive
        ? "border-cyan-500/50 bg-cyan-500/20 text-cyan-100"
        : "border-slate-800 bg-slate-900/70 text-slate-400 hover:border-slate-700 hover:text-slate-200"
    }`;

    const label = document.createElement("span");
    label.textContent = baseName;
    pill.appendChild(label);

    if (isDirty) {
      const dot = document.createElement("span");
      dot.className = "h-1.5 w-1.5 rounded-full bg-amber-400";
      pill.appendChild(dot);
    }

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.textContent = "×";
    closeBtn.className = "ml-0.5 rounded px-0.5 text-slate-400 hover:bg-slate-700 hover:text-slate-100";
    closeBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      void closeEditorTab(path);
    });
    pill.appendChild(closeBtn);

    pill.addEventListener("click", () => {
      activateEditorTab(path);
    });

    tabsEl.appendChild(pill);
  }
}

function syncEditorVisuals(): void {
  const textarea = document.getElementById("editor-textarea");
  const gutter = document.getElementById("editor-gutter");
  const highlight = document.getElementById("editor-highlight");
  const dot = document.getElementById("editor-dirty-dot");
  const linesEl = document.getElementById("status-lines");
  const langEl = document.getElementById("status-lang");

  if (!(textarea instanceof HTMLTextAreaElement)) return;

  const value = textarea.value;
  if (activeFilePath) {
    const tab = openTabs.get(activeFilePath);
    if (tab) tab.content = value;
  }

  const lineCount = value ? value.split("\n").length : 1;
  if (gutter) {
    const nums: string[] = [];
    for (let i = 1; i <= lineCount; i++) nums.push(String(i));
    gutter.textContent = nums.join("\n");
  }

  if (highlight) {
    highlight.innerHTML = activeFilePath ? highlightCode(value, activeFilePath) : "";
  }

  if (dot) {
    const tab = activeFilePath ? openTabs.get(activeFilePath) : null;
    const dirty = Boolean(tab && tab.content !== tab.savedContent);
    dot.classList.toggle("hidden", !dirty);
  }

  if (linesEl) {
    linesEl.textContent = `${lineCount} baris · ${value.length} karakter`;
  }
  if (langEl) {
    langEl.textContent = detectLanguage(activeFilePath);
  }

  updateCursorStatus();
  renderEditorTabs();
  if (sidePaneMode === "markdown") {
    renderEditorSidePane();
  }
}

function renderEditorSidePane(): void {
  const pane = document.getElementById("editor-side-pane");
  const titleEl = document.getElementById("editor-side-title");
  const bodyEl = document.getElementById("editor-side-body");
  const previewBtn = document.getElementById("editor-preview-btn");
  const splitBtn = document.getElementById("editor-split-btn");
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;

  if (!pane || !titleEl || !bodyEl) return;

  previewBtn?.classList.toggle("btn-primary", sidePaneMode === "markdown");
  previewBtn?.classList.toggle("btn-neutral", sidePaneMode !== "markdown");
  splitBtn?.classList.toggle("btn-primary", sidePaneMode === "split");
  splitBtn?.classList.toggle("btn-neutral", sidePaneMode !== "split");

  if (sidePaneMode === "none") {
    pane.classList.add("hidden");
    pane.classList.remove("flex");
    return;
  }

  pane.classList.remove("hidden");
  pane.classList.add("flex");

  if (sidePaneMode === "markdown") {
    titleEl.textContent = `Markdown Preview — ${activeFilePath ?? "Untitled"}`;
    bodyEl.innerHTML = renderMarkdownToHtml(textarea?.value ?? "");
  } else if (sidePaneMode === "split") {
    titleEl.textContent = `Split Reference — ${splitPinnedPath ?? ""}`;
    const highlighted = highlightCode(splitPinnedContent, splitPinnedPath);
    bodyEl.innerHTML = `<pre class="font-mono text-[12px] leading-5 whitespace-pre overflow-x-auto text-slate-100">${highlighted}</pre>`;
  }
}

function updateCursorStatus(): void {
  const textarea = document.getElementById("editor-textarea");
  const cursorEl = document.getElementById("status-cursor");
  if (!(textarea instanceof HTMLTextAreaElement) || !cursorEl) return;

  const pos = textarea.selectionStart ?? 0;
  const before = textarea.value.slice(0, pos);
  const lines = before.split("\n");
  const ln = lines.length;
  const col = (lines[lines.length - 1]?.length ?? 0) + 1;
  cursorEl.textContent = `Ln ${ln}, Col ${col}`;
}

function activateEditorTab(relPath: string | null, skipTreeRender = false): void {
  const textarea = document.getElementById("editor-textarea");
  const pathLabel = document.getElementById("editor-file-path");

  activeFilePath = relPath;

  if (!relPath || !openTabs.has(relPath)) {
    if (textarea instanceof HTMLTextAreaElement) {
      textarea.value = "";
      textarea.disabled = true;
    }
    if (pathLabel) pathLabel.textContent = "Pilih file dari sidebar untuk mulai mengedit";
    setEditorToolbarEnabled(false);
    syncEditorVisuals();
    if (!skipTreeRender) {
      void renderFileTree();
    }
    return;
  }

  const tab = openTabs.get(relPath)!;
  if (textarea instanceof HTMLTextAreaElement) {
    textarea.disabled = false;
    textarea.value = tab.content;
  }
  if (pathLabel) pathLabel.textContent = relPath;
  setEditorToolbarEnabled(true);
  syncEditorVisuals();
  switchTab("editor");
  if (!skipTreeRender) {
    void renderFileTree();
  }
}

async function openFileInEditor(relPath: string, forceReload = false): Promise<void> {
  if (!forceReload && openTabs.has(relPath)) {
    activateEditorTab(relPath);
    return;
  }

  try {
    const content = await invoke<string>("workspace_read_file", { relPath });
    openTabs.set(relPath, {
      path: relPath,
      content,
      savedContent: content,
    });
    activateEditorTab(relPath);
  } catch (err) {
    showToast(String(err), true);
  }
}

async function closeEditorTab(relPath: string): Promise<void> {
  const tab = openTabs.get(relPath);
  if (!tab) return;

  if (tab.content !== tab.savedContent) {
    const ok = await openConfirmModal(
      "Tutup tanpa menyimpan?",
      `File '${relPath}' memiliki perubahan yang belum disimpan. Tetap tutup?`,
      "Tutup Tab"
    );
    if (!ok) return;
  }

  openTabs.delete(relPath);
  if (activeFilePath === relPath) {
    const nextPath = Array.from(openTabs.keys()).pop() ?? null;
    activateEditorTab(nextPath);
  } else {
    renderEditorTabs();
  }
}

async function saveActiveFile(): Promise<void> {
  const textarea = document.getElementById("editor-textarea");
  if (!activeFilePath || !(textarea instanceof HTMLTextAreaElement)) {
    showToast("Pilih file terlebih dahulu di Workspace Explorer.", true);
    return;
  }
  try {
    const bytes = await invoke<number>("workspace_write_file", {
      relPath: activeFilePath,
      content: textarea.value,
    });
    const tab = openTabs.get(activeFilePath);
    if (tab) {
      tab.content = textarea.value;
      tab.savedContent = textarea.value;
    }
    syncEditorVisuals();
    showToast(`Disimpan: ${activeFilePath} (${bytes} byte)`);
    await refreshGitStatus();
  } catch (err) {
    showToast(String(err), true);
  }
}

function toggleWordWrap(): void {
  wordWrapEnabled = !wordWrapEnabled;
  const textarea = document.getElementById("editor-textarea");
  const highlight = document.getElementById("editor-highlight");
  const codeWrap = document.getElementById("editor-code-wrap");
  const btn = document.getElementById("editor-wrap-btn");

  if (codeWrap) {
    codeWrap.classList.toggle("min-w-0", wordWrapEnabled);
    codeWrap.classList.toggle("w-0", wordWrapEnabled);
  }
  if (textarea) {
    textarea.classList.toggle("whitespace-pre-wrap", wordWrapEnabled);
    textarea.classList.toggle("whitespace-pre", !wordWrapEnabled);
    textarea.classList.toggle("break-words", wordWrapEnabled);
  }
  if (highlight) {
    highlight.classList.toggle("whitespace-pre-wrap", wordWrapEnabled);
    highlight.classList.toggle("whitespace-pre", !wordWrapEnabled);
    highlight.classList.toggle("break-words", wordWrapEnabled);
  }
  if (btn) {
    btn.textContent = `Wrap: ${wordWrapEnabled ? "ON" : "OFF"}`;
    btn.classList.toggle("btn-primary", wordWrapEnabled);
    btn.classList.toggle("btn-neutral", !wordWrapEnabled);
  }
}

// ============================================================================
// Find & Replace
// ============================================================================

function openFindBar(): void {
  if (!activeFilePath) {
    showToast("Pilih file terlebih dahulu untuk mencari teks.", true);
    return;
  }
  const bar = document.getElementById("editor-find-bar");
  const input = document.getElementById("find-input") as HTMLInputElement | null;
  if (!bar || !input) return;
  bar.classList.remove("hidden");
  bar.classList.add("flex");
  input.focus();
  input.select();
  recomputeFindMatches(false);
}

function closeFindBar(): void {
  const bar = document.getElementById("editor-find-bar");
  if (!bar) return;
  bar.classList.add("hidden");
  bar.classList.remove("flex");
  findMatches = [];
  findCurrentIdx = -1;
}

function recomputeFindMatches(jumpToFirst = true): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const countEl = document.getElementById("find-count");
  if (!textarea || !findInput || !countEl) return;

  const query = findInput.value;
  findMatches = [];
  findCurrentIdx = -1;

  if (!query) {
    countEl.textContent = "0/0";
    return;
  }

  const hay = textarea.value.toLowerCase();
  const needle = query.toLowerCase();
  let start = 0;
  while (start <= hay.length) {
    const idx = hay.indexOf(needle, start);
    if (idx === -1) break;
    findMatches.push(idx);
    start = idx + Math.max(1, needle.length);
  }

  if (findMatches.length === 0) {
    countEl.textContent = "0/0";
    return;
  }

  if (jumpToFirst) {
    selectFindMatch(0, false);
  } else {
    countEl.textContent = `0/${findMatches.length}`;
  }
}

function selectFindMatch(index: number, focusTextarea = true): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const countEl = document.getElementById("find-count");
  if (!textarea || !findInput || !countEl || findMatches.length === 0) return;

  const normalized = ((index % findMatches.length) + findMatches.length) % findMatches.length;
  findCurrentIdx = normalized;
  const start = findMatches[normalized];
  if (start === undefined) return;
  const end = start + findInput.value.length;

  if (focusTextarea) {
    textarea.focus();
  }
  textarea.setSelectionRange(start, end);
  // Scroll the unified editor container to the matched line
  const scrollContainer = document.getElementById("editor-scroll");
  if (scrollContainer) {
    const lineIdx = textarea.value.slice(0, start).split("\n").length - 1;
    scrollContainer.scrollTop = Math.max(0, lineIdx * 20 - scrollContainer.clientHeight / 3);
  }
  syncEditorVisuals();
  countEl.textContent = `${normalized + 1}/${findMatches.length}`;
}

function replaceCurrentMatch(): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const replaceInput = document.getElementById("replace-input") as HTMLInputElement | null;
  if (!textarea || !findInput || !replaceInput || !findInput.value) return;

  if (findCurrentIdx === -1) {
    recomputeFindMatches(true);
    return;
  }

  const start = findMatches[findCurrentIdx];
  if (start === undefined) return;
  const end = start + findInput.value.length;
  textarea.value =
    textarea.value.slice(0, start) + replaceInput.value + textarea.value.slice(end);
  syncEditorVisuals();
  recomputeFindMatches(true);
}

function replaceAllMatches(): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const replaceInput = document.getElementById("replace-input") as HTMLInputElement | null;
  if (!textarea || !findInput || !replaceInput || !findInput.value) return;

  const escaped = findInput.value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const re = new RegExp(escaped, "gi");
  const count = (textarea.value.match(re) ?? []).length;
  if (count === 0) {
    showToast("Tidak ada kecocokan untuk diganti.");
    return;
  }
  textarea.value = textarea.value.replace(re, replaceInput.value);
  syncEditorVisuals();
  recomputeFindMatches(false);
  showToast(`${count} kecocokan berhasil diganti.`);
}

async function loadGitDiff(relPath?: string): Promise<void> {
  const titleEl = document.getElementById("diff-title");
  const viewerEl = document.getElementById("diff-viewer");
  switchTab("diff");
  if (titleEl) {
    titleEl.textContent = relPath ? `Git Diff — ${relPath}` : "Git Diff (Seluruh Workspace)";
  }
  if (!viewerEl) return;

  try {
    const raw = await invoke<string>("workspace_git_diff", {
      relPath: relPath ?? null,
    });
    const html = raw
      .split("\n")
      .map((line) => {
        const escaped = escapeHtml(line);
        if (line.startsWith("+") && !line.startsWith("+++")) {
          return `<div class="bg-emerald-500/15 px-1.5 text-emerald-300">${escaped}</div>`;
        }
        if (line.startsWith("-") && !line.startsWith("---")) {
          return `<div class="bg-rose-500/15 px-1.5 text-rose-300">${escaped}</div>`;
        }
        if (line.startsWith("@@")) {
          return `<div class="mt-1 bg-cyan-500/15 px-1.5 font-semibold text-cyan-300">${escaped}</div>`;
        }
        if (line.startsWith("diff --git")) {
          return `<div class="mt-2 border-t border-slate-800 pt-1 font-bold text-amber-300">${escaped}</div>`;
        }
        return `<div class="px-1.5 text-slate-300">${escaped || "&nbsp;"}</div>`;
      })
      .join("");
    viewerEl.innerHTML = html;
  } catch (err) {
    viewerEl.innerHTML = `<div class="text-rose-300">${escapeHtml(String(err))}</div>`;
  }
}

// ============================================================================
// 2. Interactive Terminal
// ============================================================================

function appendTerminalLine(data: string, stream: TerminalOutputPayload["stream"]): void {
  const outEl = document.getElementById("terminal-output");
  if (!outEl) return;
  const span = document.createElement("span");
  if (stream === "stderr") {
    span.className = "text-rose-300";
  } else if (stream === "input") {
    span.className = "font-semibold text-cyan-300";
  } else if (stream === "system") {
    span.className = "text-emerald-300";
  } else {
    span.className = "text-slate-200";
  }
  span.textContent = stripAnsi(data);
  outEl.appendChild(span);
  outEl.scrollTop = outEl.scrollHeight;
}

function updateTerminalBadge(status: TerminalStatus): void {
  const badge = document.getElementById("terminal-status-badge");
  if (!badge) return;
  if (status.running) {
    badge.textContent = `Running (${status.shell.split("/").pop() ?? "shell"})`;
    badge.className =
      "rounded bg-emerald-500/20 px-1.5 py-0.5 font-mono text-[10px] text-emerald-300";
  } else {
    badge.textContent = "Stopped";
    badge.className =
      "rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[10px] text-slate-400";
  }
}

async function initTerminal(): Promise<void> {
  await listen<TerminalOutputPayload>(EVENT_TERMINAL_OUTPUT, (event) => {
    appendTerminalLine(event.payload.data, event.payload.stream);
  });

  await listen(EVENT_TERMINAL_EXIT, () => {
    appendTerminalLine("\n[Sesi terminal berakhir]\n", "system");
    void invoke<TerminalStatus>("terminal_status").then(updateTerminalBadge);
  });

  try {
    const status = await invoke<TerminalStatus>("terminal_start", { cwd: null });
    updateTerminalBadge(status);
  } catch (err) {
    appendTerminalLine(`Gagal memulai terminal: ${String(err)}\n`, "stderr");
  }
}

// ============================================================================
// 3. Multi-Provider AI Workspace Chat
// ============================================================================

function applyAiConfigToUi(cfg: AiConfig): void {
  aiConfig = cfg;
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

async function loadAiProviderConfig(): Promise<void> {
  try {
    const cfg = await invoke<AiConfig>("get_ai_config");
    applyAiConfigToUi(cfg);
  } catch (err) {
    showToast(`Gagal memuat konfigurasi AI: ${String(err)}`, true);
  }
}

function appendChatMessage(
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
  const fileNote = activeFilePath ? ` (file aktif: ${activeFilePath})` : "";
  return extra
    ? `${match.template}${fileNote}\nTambahan fokus user: ${extra}`
    : `${match.template}${fileNote}`;
}

function renderSlashPromptBar(): void {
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

async function loadStudioChatHistory(): Promise<void> {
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

let agentLogs: AgentLogEntry[] = [];

function renderAgentLogs(): void {
  const listEl = document.getElementById("agent-log-list");
  const countEl = document.getElementById("agent-log-count");
  if (countEl) countEl.textContent = `${agentLogs.length} aksi`;
  if (!listEl) return;

  if (agentLogs.length === 0) {
    listEl.innerHTML = `<div class="text-slate-400">Belum ada aksi tool agent yang tercatat. Aktifkan "Agent Mode (Tools)" di tab AI Workspace Chat atau dari Darkdev Settings.</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const entry of [...agentLogs].reverse()) {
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

let studioPetSettings: PetSettings = {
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
};

function applyAppearanceToUi(settings: PetSettings): void {
  studioPetSettings = settings;
  const theme = settings.studioTheme || "cyber-cyan";
  document.documentElement.setAttribute("data-theme", theme);

  document.querySelectorAll<HTMLButtonElement>(".theme-choice-btn").forEach((btn) => {
    const active = btn.dataset.themeChoice === theme;
    btn.classList.toggle("btn-primary", active);
    btn.classList.toggle("btn-neutral", !active);
  });

  const skinSel = document.getElementById("pet-skin-select") as HTMLSelectElement | null;
  const accSel = document.getElementById("pet-accessory-select") as HTMLSelectElement | null;
  const proToggle = document.getElementById("proactive-reactions-toggle") as HTMLInputElement | null;

  if (skinSel) skinSel.value = settings.petSkin || "classic";
  if (accSel) accSel.value = settings.petAccessory || "none";
  if (proToggle) proToggle.checked = settings.proactiveReactions !== false;
}

async function saveAppearanceSettings(patch: Partial<PetSettings>): Promise<void> {
  const next = { ...studioPetSettings, ...patch };
  try {
    const saved = await invoke<PetSettings>("set_appearance_and_proactive", {
      studioTheme: next.studioTheme,
      petSkin: next.petSkin,
      petAccessory: next.petAccessory,
      proactiveReactions: next.proactiveReactions,
    });
    applyAppearanceToUi(saved);
    showToast(`Tema & Skin diperbarui (${saved.studioTheme} · ${saved.petSkin})`);
  } catch (err) {
    showToast(String(err), true);
  }
}

async function loadAppearanceSettings(): Promise<void> {
  try {
    const settings = await invoke<PetSettings>("get_settings");
    applyAppearanceToUi(settings);
  } catch {
    // ignore
  }
}

let clipboardEntries: ClipboardEntry[] = [];
let sendChatPromptFn: ((rawPrompt: string) => Promise<void>) | null = null;

function triggerChatPromptImmediately(promptText: string): void {
  switchTab("chat");
  if (sendChatPromptFn) {
    void sendChatPromptFn(promptText);
    return;
  }
  const chatInput = document.getElementById("chat-input") as HTMLInputElement | null;
  const chatForm = document.getElementById("chat-form") as HTMLFormElement | null;
  if (!chatInput || !chatForm) return;
  chatInput.value = promptText;
  chatForm.requestSubmit();
}

async function reloadOpenTabsFromDisk(): Promise<void> {
  for (const [path, tab] of openTabs.entries()) {
    // Only reload tabs without unsaved manual edits so we never clobber user work
    if (tab.content !== tab.savedContent) continue;
    try {
      const fresh = await invoke<string>("workspace_read_file", { relPath: path });
      tab.content = fresh;
      tab.savedContent = fresh;
      if (path === activeFilePath) {
        const textarea = document.getElementById("editor-textarea");
        if (textarea instanceof HTMLTextAreaElement) {
          textarea.value = fresh;
        }
      }
    } catch {
      // File may have been deleted or moved by the agent
    }
  }
  syncEditorVisuals();
}

function renderClipboardEntries(): void {
  const listEl = document.getElementById("clipboard-list");
  const countEl = document.getElementById("clipboard-count");
  if (countEl) countEl.textContent = `${clipboardEntries.length} item`;
  if (!listEl) return;

  if (clipboardEntries.length === 0) {
    listEl.innerHTML = `<div class="text-slate-400">Belum ada riwayat clipboard. Salin teks, kode, atau pesan error — item akan tampil di sini (password/OTP/API key otomatis disaring).</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const item of clipboardEntries) {
    const badgeCls =
      item.kind === "error"
        ? "border-rose-500/50 bg-rose-500/20 text-rose-300"
        : item.kind === "code"
          ? "border-cyan-500/50 bg-cyan-500/20 text-cyan-200"
          : "border-slate-600 bg-slate-800 text-slate-300";

    const card = document.createElement("div");
    card.className = "space-y-1.5 rounded-lg border border-slate-800 bg-slate-900/70 p-2.5";

    const header = document.createElement("div");
    header.className = "flex flex-wrap items-center justify-between gap-2";
    header.innerHTML = `
      <div class="flex items-center gap-2">
        <span class="rounded border px-1.5 py-0.5 text-[10px] font-semibold uppercase ${badgeCls}">${escapeHtml(item.kind)}</span>
        <span class="text-[10px] text-slate-400">${escapeHtml(item.timestamp)}</span>
      </div>
    `;

    const actions = document.createElement("div");
    actions.className = "flex flex-wrap items-center gap-1";

    const explainBtn = document.createElement("button");
    explainBtn.type = "button";
    explainBtn.textContent = "Jelaskan Error";
    explainBtn.className = "btn-accent rounded px-2 py-0.5 text-[10px]";
    explainBtn.addEventListener("click", () => {
      triggerChatPromptImmediately(
        `Tolong jelaskan penyebab utama dari pesan error / teks berikut secara jelas dan ringkas:\n\n\`\`\`\n${item.text}\n\`\`\``
      );
    });

    const fixBtn = document.createElement("button");
    fixBtn.type = "button";
    fixBtn.textContent = "Perbaiki";
    fixBtn.className = "btn-primary rounded px-2 py-0.5 text-[10px]";
    fixBtn.addEventListener("click", () => {
      triggerChatPromptImmediately(
        `Tolong berikan solusi konkret dan langkah perbaikan untuk error / potongan kode berikut:\n\n\`\`\`\n${item.text}\n\`\`\``
      );
    });

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.textContent = "Salin";
    copyBtn.className = "btn-neutral rounded px-2 py-0.5 text-[10px]";
    copyBtn.addEventListener("click", async () => {
      try {
        await invoke("clipboard_copy", { text: item.text });
        showToast("Disalin kembali ke clipboard.");
      } catch (err) {
        showToast(String(err), true);
      }
    });

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.textContent = "Hapus";
    delBtn.className = "btn-danger rounded px-2 py-0.5 text-[10px]";
    delBtn.addEventListener("click", async () => {
      clipboardEntries = await invoke<ClipboardEntry[]>("clipboard_delete", { id: item.id });
      renderClipboardEntries();
    });

    actions.append(explainBtn, fixBtn, copyBtn, delBtn);
    header.appendChild(actions);
    card.appendChild(header);

    const pre = document.createElement("pre");
    pre.className =
      "max-h-28 overflow-auto whitespace-pre-wrap rounded bg-slate-950 p-2 text-[11px] text-slate-200";
    pre.textContent = item.text;
    card.appendChild(pre);

    listEl.appendChild(card);
  }
}

async function loadClipboardHistory(): Promise<void> {
  try {
    clipboardEntries = await invoke<ClipboardEntry[]>("clipboard_list");
    renderClipboardEntries();
  } catch {
    // ignore
  }
}

async function loadAgentLogs(): Promise<void> {
  try {
    agentLogs = await invoke<AgentLogEntry[]>("agent_get_logs");
    renderAgentLogs();
  } catch {
    // ignore
  }
}

// ============================================================================
// 4. Custom Macros & Shortcuts
// ============================================================================

async function loadMacros(): Promise<void> {
  try {
    macrosList = await invoke<CustomMacro[]>("macros_list");
    renderMacros();
  } catch (err) {
    showToast(`Gagal memuat macros: ${String(err)}`, true);
  }
}

function renderMacros(): void {
  const listEl = document.getElementById("macros-list");
  const quickBar = document.getElementById("quick-macros-bar");

  if (quickBar) {
    quickBar.innerHTML = "";
    macrosList.slice(0, 4).forEach((m) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.title = `${m.command}${m.shortcut ? ` (${m.shortcut})` : ""}`;
      btn.className = "btn-neutral rounded px-2 py-0.5 text-[10px]";
      btn.textContent = m.name;
      btn.addEventListener("click", () => void runMacroById(m.id));
      quickBar.appendChild(btn);
    });
  }

  if (!listEl) return;
  listEl.innerHTML = "";
  for (const m of macrosList) {
    const card = document.createElement("div");
    card.className =
      "rounded-lg border border-slate-800 bg-slate-900/70 p-2.5 transition hover:border-cyan-500/40";
    card.innerHTML = `
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="font-semibold text-cyan-200">${escapeHtml(m.name)}</span>
          ${m.shortcut ? `<span class="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[10px] text-amber-300">${escapeHtml(m.shortcut)}</span>` : ""}
        </div>
        <div class="flex items-center gap-1">
          <button type="button" data-run="${escapeHtml(m.id)}" class="btn-success rounded px-2 py-0.5 text-[10px]">Run</button>
          <button type="button" data-edit="${escapeHtml(m.id)}" class="btn-neutral rounded px-2 py-0.5 text-[10px]">Edit</button>
          <button type="button" data-del="${escapeHtml(m.id)}" class="btn-danger rounded px-2 py-0.5 text-[10px]">Hapus</button>
        </div>
      </div>
      <div class="mt-1 font-mono text-[11px] text-slate-300">${escapeHtml(m.command)}</div>
      ${m.description ? `<div class="mt-0.5 text-[10px] text-slate-400">${escapeHtml(m.description)}</div>` : ""}
    `;

    card.querySelector(`[data-run="${m.id}"]`)?.addEventListener("click", () => {
      void runMacroById(m.id);
    });
    card.querySelector(`[data-edit="${m.id}"]`)?.addEventListener("click", () => {
      fillMacroForm(m);
    });
    card.querySelector(`[data-del="${m.id}"]`)?.addEventListener("click", async () => {
      macrosList = await invoke<CustomMacro[]>("macros_delete", { id: m.id });
      renderMacros();
      showToast(`Macro '${m.name}' dihapus.`);
    });

    listEl.appendChild(card);
  }
}

function fillMacroForm(m: CustomMacro): void {
  (document.getElementById("macro-id") as HTMLInputElement).value = m.id;
  (document.getElementById("macro-name") as HTMLInputElement).value = m.name;
  (document.getElementById("macro-command") as HTMLInputElement).value = m.command;
  (document.getElementById("macro-shortcut") as HTMLInputElement).value = m.shortcut;
  (document.getElementById("macro-description") as HTMLInputElement).value = m.description;
  (document.getElementById("macro-in-terminal") as HTMLInputElement).checked = m.runInTerminal;
}

function resetMacroForm(): void {
  (document.getElementById("macro-id") as HTMLInputElement).value = "";
  (document.getElementById("macro-name") as HTMLInputElement).value = "";
  (document.getElementById("macro-command") as HTMLInputElement).value = "";
  (document.getElementById("macro-shortcut") as HTMLInputElement).value = "";
  (document.getElementById("macro-description") as HTMLInputElement).value = "";
  (document.getElementById("macro-in-terminal") as HTMLInputElement).checked = true;
}

async function runMacroById(id: string): Promise<void> {
  const drawer = document.getElementById("terminal-drawer");
  try {
    const res = await invoke<MacroRunResult>("macros_run", { id });
    if (res.sentToTerminal) {
      drawer?.classList.remove("hidden");
      showToast(`Macro '${res.name}' dijalankan di Terminal`);
    } else {
      appendTerminalLine(`\n[Macro: ${res.name} | exit ${res.exitCode}]\n${res.output}\n`, "system");
      drawer?.classList.remove("hidden");
      showToast(`Macro '${res.name}' selesai (exit ${res.exitCode})`);
    }
  } catch (err) {
    showToast(String(err), true);
  }
}

function matchesShortcut(event: KeyboardEvent, shortcut: string): boolean {
  const parts = shortcut
    .toLowerCase()
    .split("+")
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return false;
  const keyPart = parts[parts.length - 1];
  const needsMeta = parts.includes("cmd") || parts.includes("meta") || parts.includes("ctrl");
  const needsShift = parts.includes("shift");
  const needsAlt = parts.includes("alt") || parts.includes("opt");

  const hasMeta = event.metaKey || event.ctrlKey;
  return (
    hasMeta === needsMeta &&
    event.shiftKey === needsShift &&
    event.altKey === needsAlt &&
    event.key.toLowerCase() === keyPart
  );
}

// ============================================================================
// Bootstrap & Event Listeners
// ============================================================================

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

  // Recent workspaces switcher
  const recentSelect = document.getElementById("recent-ws-select") as HTMLSelectElement | null;
  recentSelect?.addEventListener("change", async () => {
    const targetDir = recentSelect.value;
    if (!targetDir) return;
    try {
      const saved = await invoke<AiConfig>("workspace_switch_to", { path: targetDir });
      recentSelect.value = "";
      await applyWorkspaceSwitch(saved);
    } catch (err) {
      showToast(String(err), true);
      recentSelect.value = "";
    }
  });

  // Global Search form
  document.getElementById("global-search-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    const input = document.getElementById("global-search-input") as HTMLInputElement | null;
    if (input) void runGlobalSearch(input.value);
  });

  // Git Workflow controls (Branch switch, Stage All, Unstage All, AI Commit Msg, Commit)
  const gitBranchSel = document.getElementById("git-branch-select") as HTMLSelectElement | null;
  gitBranchSel?.addEventListener("change", async () => {
    const nextBranch = gitBranchSel.value;
    if (!nextBranch) return;
    try {
      const msg = await invoke<string>("workspace_git_checkout", { branch: nextBranch });
      await refreshWorkspace();
      await loadGitDiff();
      showToast(msg);
    } catch (err) {
      showToast(String(err), true);
      await refreshGitStatus();
    }
  });

  document.getElementById("git-stage-all-btn")?.addEventListener("click", async () => {
    try {
      await invoke("workspace_git_stage", { relPath: null });
      await refreshGitStatus();
      showToast("Semua perubahan telah di-stage.");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("git-unstage-all-btn")?.addEventListener("click", async () => {
    try {
      await invoke("workspace_git_unstage", { relPath: null });
      await refreshGitStatus();
      showToast("Semua perubahan telah di-unstage.");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  const gitAiReviewBtn = document.getElementById("git-ai-review-btn") as HTMLButtonElement | null;
  const gitReviewFixBtn = document.getElementById("git-review-fix-agent-btn") as HTMLButtonElement | null;
  const gitReviewBox = document.getElementById("git-review-box");
  const gitReviewContent = document.getElementById("git-review-content");
  let latestGitReviewText = "";

  document.getElementById("git-review-close-btn")?.addEventListener("click", () => {
    gitReviewBox?.classList.add("hidden");
  });
  gitReviewFixBtn?.addEventListener("click", () => {
    if (!latestGitReviewText.trim()) {
      showToast("Jalankan AI Review Diff terlebih dahulu.", true);
      return;
    }
    const agentToggle = document.getElementById("use-agent-mode") as HTMLInputElement | null;
    if (agentToggle) agentToggle.checked = true;
    triggerChatPromptImmediately(
      `Berdasarkan hasil AI Pre-Push Code Review berikut, tolong perbaiki temuan bug, edge case, atau masalah keamanan secara langsung pada file terkait di workspace (baca file terkait terlebih dahulu sebelum mengedit):\n\n${latestGitReviewText}`
    );
    showToast("Mengirim temuan review ke Native AI Agent...");
  });
  gitAiReviewBtn?.addEventListener("click", async () => {
    const provider =
      (document.getElementById("llm-provider-select") as HTMLSelectElement)?.value ?? "gemini";
    if (!gitReviewBox || !gitReviewContent) return;
    gitAiReviewBtn.disabled = true;
    gitAiReviewBtn.textContent = "Mereview...";
    if (gitReviewFixBtn) gitReviewFixBtn.disabled = true;
    latestGitReviewText = "";
    gitReviewBox.classList.remove("hidden");
    gitReviewContent.textContent = "AI sedang melakukan Pre-Push Code Review terhadap git diff...";
    try {
      const review = await invoke<string>("workspace_git_review_diff", { provider });
      latestGitReviewText = review;
      gitReviewContent.innerHTML = renderMarkdownToHtml(review);
      if (gitReviewFixBtn) gitReviewFixBtn.disabled = false;
      showToast("AI Pre-Push Code Review selesai.");
    } catch (err) {
      gitReviewContent.textContent = `Error: ${String(err)}`;
    } finally {
      gitAiReviewBtn.disabled = false;
      gitAiReviewBtn.textContent = "AI Review Diff";
    }
  });

  const gitAiMsgBtn = document.getElementById("git-ai-msg-btn") as HTMLButtonElement | null;
  gitAiMsgBtn?.addEventListener("click", async () => {
    const commitInput = document.getElementById("git-commit-input") as HTMLInputElement | null;
    const provider =
      (document.getElementById("llm-provider-select") as HTMLSelectElement)?.value ?? "gemini";
    if (!commitInput) return;
    gitAiMsgBtn.disabled = true;
    gitAiMsgBtn.textContent = "Membuat...";
    try {
      const msg = await invoke<string>("workspace_git_generate_commit_message", { provider });
      commitInput.value = msg;
      commitInput.focus();
      showToast("Pesan commit dibuat oleh AI.");
    } catch (err) {
      showToast(String(err), true);
    } finally {
      gitAiMsgBtn.disabled = false;
      gitAiMsgBtn.textContent = "AI Commit Msg";
    }
  });

  document.getElementById("git-commit-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const commitInput = document.getElementById("git-commit-input") as HTMLInputElement | null;
    if (!commitInput) return;
    const message = commitInput.value.trim();
    if (!message) {
      showToast("Isi pesan commit terlebih dahulu.", true);
      return;
    }
    try {
      const res = await invoke<string>("workspace_git_commit", { message });
      commitInput.value = "";
      await refreshWorkspace();
      await loadGitDiff();
      showToast(res.split("\n")[0] || "Commit berhasil!");
    } catch (err) {
      showToast(String(err), true);
    }
  });

  // AI Inline Refactor & Apply Modal
  let refactorSelectionStart = 0;
  let refactorSelectionEnd = 0;
  let refactorGeneratedCode = "";

  const closeRefactorModal = () => {
    const modal = document.getElementById("refactor-modal");
    if (modal) modal.style.display = "none";
    restoreStudioViewportAfterModal();
  };

  document.getElementById("editor-refactor-btn")?.addEventListener("click", () => {
    const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
    const modal = document.getElementById("refactor-modal");
    const scopeLabel = document.getElementById("refactor-scope-label");
    const origEl = document.getElementById("refactor-original");
    const resEl = document.getElementById("refactor-result");
    const applyBtn = document.getElementById("refactor-apply-btn") as HTMLButtonElement | null;
    const instInput = document.getElementById("refactor-instruction") as HTMLInputElement | null;

    if (!activeFilePath || !textarea || !modal || !origEl || !resEl) {
      showToast("Pilih file terlebih dahulu untuk AI Refactor.", true);
      return;
    }

    const hasSelection = textarea.selectionEnd > textarea.selectionStart;
    refactorSelectionStart = hasSelection ? textarea.selectionStart : 0;
    refactorSelectionEnd = hasSelection ? textarea.selectionEnd : textarea.value.length;
    const sourceCode = textarea.value.slice(refactorSelectionStart, refactorSelectionEnd);

    if (!sourceCode.trim()) {
      showToast("File atau seleksi kode masih kosong.", true);
      return;
    }

    refactorGeneratedCode = "";
    if (scopeLabel) {
      scopeLabel.textContent = hasSelection
        ? `${activeFilePath} (teks terseleksi: ${sourceCode.length} karakter)`
        : `${activeFilePath} (seluruh file)`;
    }
    origEl.textContent = sourceCode;
    resEl.textContent = "Masukkan instruksi lalu klik Generate...";
    if (applyBtn) applyBtn.disabled = true;
    modal.style.display = "flex";
    window.setTimeout(() => instInput?.focus({ preventScroll: true }), 10);
  });

  document.getElementById("refactor-close-btn")?.addEventListener("click", closeRefactorModal);
  document.getElementById("refactor-cancel-btn")?.addEventListener("click", closeRefactorModal);

  document.getElementById("refactor-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const instInput = document.getElementById("refactor-instruction") as HTMLInputElement | null;
    const origEl = document.getElementById("refactor-original");
    const resEl = document.getElementById("refactor-result");
    const genBtn = document.getElementById("refactor-generate-btn") as HTMLButtonElement | null;
    const applyBtn = document.getElementById("refactor-apply-btn") as HTMLButtonElement | null;
    const provider =
      (document.getElementById("llm-provider-select") as HTMLSelectElement)?.value ?? "gemini";

    if (!activeFilePath || !instInput || !origEl || !resEl) return;
    const instruction = instInput.value.trim();
    if (!instruction) {
      showToast("Masukkan instruksi refactor.", true);
      return;
    }

    if (genBtn) {
      genBtn.disabled = true;
      genBtn.textContent = "Memproses...";
    }
    resEl.textContent = "AI sedang merefactor kode...";
    try {
      const result = await invoke<string>("studio_ai_refactor", {
        filePath: activeFilePath,
        code: origEl.textContent ?? "",
        instruction,
        provider,
      });
      refactorGeneratedCode = result;
      resEl.textContent = result;
      if (applyBtn) applyBtn.disabled = false;
    } catch (err) {
      resEl.textContent = `Error: ${String(err)}`;
      if (applyBtn) applyBtn.disabled = true;
    } finally {
      if (genBtn) {
        genBtn.disabled = false;
        genBtn.textContent = "Generate";
      }
    }
  });

  document.getElementById("refactor-apply-btn")?.addEventListener("click", () => {
    const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
    if (!textarea || !refactorGeneratedCode) return;
    textarea.value =
      textarea.value.slice(0, refactorSelectionStart) +
      refactorGeneratedCode +
      textarea.value.slice(refactorSelectionEnd);
    syncEditorVisuals();
    closeRefactorModal();
    showToast("Hasil AI Refactor diterapkan ke Editor (tekan Cmd/Ctrl+S untuk menyimpan).");
  });

  document.getElementById("change-ws-btn")?.addEventListener("click", async () => {
    try {
      const saved = await invoke<AiConfig | null>("workspace_pick_folder");
      if (!saved) return;
      await applyWorkspaceSwitch(saved);
    } catch {
      // Fallback to in-page path modal on non-macOS or if native dialog unavailable
      const currentRoot = aiConfig?.workspaceRoot ?? "";
      const nextRoot = await openPromptModal(
        "Ganti Folder Workspace",
        "Masukkan path lengkap folder proyek:",
        currentRoot,
        "Buka Workspace"
      );
      if (!nextRoot || nextRoot === currentRoot) return;
      if (!aiConfig) await loadAiProviderConfig();
      if (!aiConfig) return;
      try {
        const saved = await invoke<AiConfig>("save_ai_config", {
          config: { ...aiConfig, workspaceRoot: nextRoot },
        });
        await applyWorkspaceSwitch(saved);
      } catch (err) {
        showToast(String(err), true);
      }
    }
  });

  document.getElementById("refresh-ws-btn")?.addEventListener("click", () => {
    void refreshWorkspace();
    showToast("Workspace diperbarui.");
  });

  document.getElementById("toggle-terminal-btn")?.addEventListener("click", () => {
    const drawer = document.getElementById("terminal-drawer");
    const resizer = document.getElementById("terminal-resizer");
    const btn = document.getElementById("toggle-terminal-btn");
    if (!drawer) return;
    const isNowHidden = drawer.classList.toggle("hidden");
    resizer?.classList.toggle("hidden", isNowHidden);
    if (btn) {
      btn.textContent = isNowHidden ? "Terminal: OFF" : "Terminal: ON";
      btn.classList.toggle("btn-primary", !isNowHidden);
      btn.classList.toggle("btn-neutral", isNowHidden);
    }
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
        const nextHeight = Math.max(110, Math.min(maxHeight, startHeight + delta));
        drawerEl.style.height = `${Math.round(nextHeight)}px`;
      };

      const onUp = () => {
        resizerEl.classList.remove("dragging");
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    });
  }

  document.getElementById("view-all-diff-btn")?.addEventListener("click", () => {
    void loadGitDiff();
  });
  document.getElementById("diff-refresh-btn")?.addEventListener("click", () => {
    void loadGitDiff();
  });

  // Explorer filter
  const filterInput = document.getElementById("explorer-filter");
  if (filterInput instanceof HTMLInputElement) {
    filterInput.addEventListener("input", () => {
      explorerFilterQuery = filterInput.value;
      void renderFileTree();
    });
  }

  // New file / folder using WKWebView-safe modal
  document.getElementById("new-file-btn")?.addEventListener("click", async () => {
    const relPath = await openPromptModal(
      "Buat File Baru",
      "Masukkan path file relatif terhadap workspace:",
      "notes.md",
      "Buat File"
    );
    if (!relPath) return;
    try {
      await invoke("workspace_create_entry", { relPath, isDir: false });
      await refreshWorkspace();
      await openFileInEditor(relPath, true);
      showToast(`File dibuat: ${relPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("new-folder-btn")?.addEventListener("click", async () => {
    const relPath = await openPromptModal(
      "Buat Folder Baru",
      "Masukkan path folder relatif terhadap workspace:",
      "src/new-module",
      "Buat Folder"
    );
    if (!relPath) return;
    try {
      await invoke("workspace_create_entry", { relPath, isDir: true });
      await refreshWorkspace();
      showToast(`Folder dibuat: ${relPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  // Editor events (syntax highlight sync, auto-indent, Tab/Shift+Tab, Cmd+/)
  const textarea = document.getElementById("editor-textarea");
  if (textarea instanceof HTMLTextAreaElement) {
    textarea.addEventListener("input", () => {
      syncEditorVisuals();
      if (!document.getElementById("editor-find-bar")?.classList.contains("hidden")) {
        recomputeFindMatches(false);
      }
    });
    textarea.addEventListener("click", updateCursorStatus);
    textarea.addEventListener("keyup", updateCursorStatus);

    textarea.addEventListener("keydown", (event) => {
      // Tab / Shift+Tab indentation
      if (event.key === "Tab") {
        event.preventDefault();
        const start = textarea.selectionStart;
        const end = textarea.selectionEnd;
        if (event.shiftKey) {
          const lineStart = textarea.value.lastIndexOf("\n", start - 1) + 1;
          if (textarea.value.slice(lineStart, lineStart + 2) === "  ") {
            textarea.value =
              textarea.value.slice(0, lineStart) + textarea.value.slice(lineStart + 2);
            textarea.selectionStart = Math.max(lineStart, start - 2);
            textarea.selectionEnd = Math.max(lineStart, end - 2);
          }
        } else {
          textarea.value = `${textarea.value.slice(0, start)}  ${textarea.value.slice(end)}`;
          textarea.selectionStart = textarea.selectionEnd = start + 2;
        }
        syncEditorVisuals();
        return;
      }

      // Auto-indent on Enter
      if (event.key === "Enter") {
        const start = textarea.selectionStart;
        const end = textarea.selectionEnd;
        const lineStart = textarea.value.lastIndexOf("\n", start - 1) + 1;
        const currentLine = textarea.value.slice(lineStart, start);
        const indentMatch = currentLine.match(/^(\s*)/);
        const baseIndent = indentMatch ? indentMatch[1] : "";
        const extraIndent = /[{([]\s*$/.test(currentLine) ? "  " : "";
        if (baseIndent || extraIndent) {
          event.preventDefault();
          const insert = `\n${baseIndent}${extraIndent}`;
          textarea.value = textarea.value.slice(0, start) + insert + textarea.value.slice(end);
          textarea.selectionStart = textarea.selectionEnd = start + insert.length;
          syncEditorVisuals();
        }
        return;
      }

      // Cmd/Ctrl + / toggle comment
      if ((event.metaKey || event.ctrlKey) && event.key === "/") {
        event.preventDefault();
        const lang = detectLanguage(activeFilePath);
        const prefix =
          lang === "Python" || lang === "Shell" || lang === "TOML" || lang === "YAML"
            ? "# "
            : "// ";
        const start = textarea.selectionStart;
        const lineStart = textarea.value.lastIndexOf("\n", start - 1) + 1;
        const lineEndRaw = textarea.value.indexOf("\n", start);
        const lineEnd = lineEndRaw === -1 ? textarea.value.length : lineEndRaw;
        const line = textarea.value.slice(lineStart, lineEnd);
        const trimmedLead = line.match(/^(\s*)/)?.[1] ?? "";
        const rest = line.slice(trimmedLead.length);

        const newLine = rest.startsWith(prefix)
          ? trimmedLead + rest.slice(prefix.length)
          : trimmedLead + prefix + rest;

        textarea.value = textarea.value.slice(0, lineStart) + newLine + textarea.value.slice(lineEnd);
        textarea.selectionStart = textarea.selectionEnd = lineStart + newLine.length;
        syncEditorVisuals();
      }
    });
  }

  // Editor toolbar buttons
  document.getElementById("editor-find-btn")?.addEventListener("click", openFindBar);
  document.getElementById("editor-wrap-btn")?.addEventListener("click", toggleWordWrap);
  document.getElementById("editor-preview-btn")?.addEventListener("click", () => {
    if (!activeFilePath) {
      showToast("Pilih file Markdown (.md) terlebih dahulu untuk Preview.", true);
      return;
    }
    sidePaneMode = sidePaneMode === "markdown" ? "none" : "markdown";
    renderEditorSidePane();
  });
  document.getElementById("editor-split-btn")?.addEventListener("click", () => {
    const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
    if (!activeFilePath || !textarea) {
      showToast("Pilih file terlebih dahulu untuk dibuka di Split View.", true);
      return;
    }
    if (sidePaneMode === "split" && splitPinnedPath === activeFilePath) {
      sidePaneMode = "none";
      splitPinnedPath = null;
    } else {
      sidePaneMode = "split";
      splitPinnedPath = activeFilePath;
      splitPinnedContent = textarea.value;
      showToast(`Split View dipin: ${activeFilePath} (buka file lain di sidebar untuk membandingkan)`);
    }
    renderEditorSidePane();
  });
  document.getElementById("editor-side-close-btn")?.addEventListener("click", () => {
    sidePaneMode = "none";
    renderEditorSidePane();
  });
  document.getElementById("editor-save-btn")?.addEventListener("click", () => {
    void saveActiveFile();
  });
  document.getElementById("editor-diff-btn")?.addEventListener("click", () => {
    void loadGitDiff(activeFilePath ?? undefined);
  });
  document.getElementById("editor-reload-btn")?.addEventListener("click", async () => {
    if (!activeFilePath) {
      showToast("Pilih file terlebih dahulu di Workspace Explorer.", true);
      return;
    }
    await openFileInEditor(activeFilePath, true);
    showToast(`File dimuat ulang: ${activeFilePath}`);
  });
  document.getElementById("editor-rename-btn")?.addEventListener("click", async () => {
    if (!activeFilePath) {
      showToast("Pilih file terlebih dahulu untuk di-rename.", true);
      return;
    }
    const oldPath = activeFilePath;
    const newPath = await openPromptModal(
      "Rename / Pindah File",
      `Masukkan path baru untuk '${oldPath}':`,
      oldPath,
      "Rename"
    );
    if (!newPath || newPath === oldPath) return;
    try {
      await invoke("workspace_rename_entry", { oldRelPath: oldPath, newRelPath: newPath });
      const oldTab = openTabs.get(oldPath);
      openTabs.delete(oldPath);
      if (oldTab) {
        openTabs.set(newPath, { ...oldTab, path: newPath });
      }
      activateEditorTab(newPath);
      await refreshWorkspace();
      showToast(`Berhasil diubah ke: ${newPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });
  document.getElementById("editor-ask-ai-btn")?.addEventListener("click", () => {
    switchTab("chat");
    const chatInput = document.getElementById("chat-input") as HTMLInputElement | null;
    if (chatInput) {
      if (activeFilePath) {
        chatInput.value = `Tolong jelaskan dan review file ${activeFilePath} (cari potensi bug atau peningkatan).`;
      }
      chatInput.focus();
    }
  });
  document.getElementById("editor-delete-btn")?.addEventListener("click", async () => {
    if (!activeFilePath) {
      showToast("Pilih file terlebih dahulu untuk dihapus.", true);
      return;
    }
    const target = activeFilePath;
    const ok = await openConfirmModal(
      "Hapus File",
      `Hapus file '${target}' secara permanen dari workspace?`,
      "Hapus Permanen"
    );
    if (!ok) return;
    try {
      await invoke("workspace_delete_entry", { relPath: target });
      openTabs.delete(target);
      const nextPath = Array.from(openTabs.keys()).pop() ?? null;
      activateEditorTab(nextPath);
      await refreshWorkspace();
      showToast(`File dihapus: ${target}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  // Find & Replace listeners
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  findInput?.addEventListener("input", () => recomputeFindMatches(true));
  findInput?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      selectFindMatch(e.shiftKey ? findCurrentIdx - 1 : findCurrentIdx + 1);
    } else if (e.key === "Escape") {
      closeFindBar();
    }
  });
  document.getElementById("find-prev-btn")?.addEventListener("click", () => {
    selectFindMatch(findCurrentIdx - 1);
  });
  document.getElementById("find-next-btn")?.addEventListener("click", () => {
    selectFindMatch(findCurrentIdx + 1);
  });
  document.getElementById("replace-one-btn")?.addEventListener("click", replaceCurrentMatch);
  document.getElementById("replace-all-btn")?.addEventListener("click", replaceAllMatches);
  document.getElementById("find-close-btn")?.addEventListener("click", closeFindBar);

  // Terminal events
  document.getElementById("term-start-btn")?.addEventListener("click", async () => {
    try {
      const st = await invoke<TerminalStatus>("terminal_start", { cwd: null });
      updateTerminalBadge(st);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("term-stop-btn")?.addEventListener("click", async () => {
    await invoke("terminal_kill");
    const st = await invoke<TerminalStatus>("terminal_status");
    updateTerminalBadge(st);
    appendTerminalLine("\n[Terminal dihentikan]\n", "system");
  });

  document.getElementById("term-clear-btn")?.addEventListener("click", () => {
    const outEl = document.getElementById("terminal-output");
    if (outEl) outEl.innerHTML = "";
  });

  const termForm = document.getElementById("terminal-form");
  const termInput = document.getElementById("terminal-input");
  termForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!(termInput instanceof HTMLInputElement)) return;
    const cmd = termInput.value.trim();
    if (!cmd) return;
    termHistory.push(cmd);
    termHistoryIdx = termHistory.length;
    termInput.value = "";
    try {
      const st = await invoke<TerminalStatus>("terminal_run_command", { command: cmd });
      updateTerminalBadge(st);
    } catch (err) {
      appendTerminalLine(`Error: ${String(err)}\n`, "stderr");
    }
  });

  if (termInput instanceof HTMLInputElement) {
    termInput.addEventListener("keydown", (event) => {
      if (event.key === "ArrowUp" && termHistory.length > 0) {
        event.preventDefault();
        termHistoryIdx = Math.max(0, termHistoryIdx - 1);
        termInput.value = termHistory[termHistoryIdx] ?? "";
      } else if (event.key === "ArrowDown" && termHistory.length > 0) {
        event.preventDefault();
        termHistoryIdx = Math.min(termHistory.length, termHistoryIdx + 1);
        termInput.value = termHistory[termHistoryIdx] ?? "";
      }
    });
  }

  // AI Workspace Chat events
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
    if (!sel || !modelInput || !aiConfig) return;
    modelInput.value =
      sel.value === "gemini" ? aiConfig.geminiModel || "" : aiConfig.llmModel || "";
    modelInput.placeholder =
      sel.value === "antigravity"
        ? "Kosongkan = model default Antigravity (agy)"
        : "Model (opsional, mis. gpt-4o-mini / llama3.2)";
  });

  document.getElementById("save-llm-btn")?.addEventListener("click", async () => {
    if (!aiConfig) await loadAiProviderConfig();
    if (!aiConfig) return;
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
          ...aiConfig,
          llmProvider: provider,
          geminiModel: provider === "gemini" && modelVal ? modelVal : aiConfig.geminiModel,
          llmModel: provider === "gemini" ? aiConfig.llmModel ?? "" : modelVal,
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

  // Live sync when Settings are saved from the main Pet Settings modal or Studio
  await listen<AiConfig>(EVENT_AI_CONFIG_CHANGED, async (event) => {
    await applyWorkspaceSwitch(event.payload);
  });

  // Allow approving/denying Native Agent mutating tools directly inside Studio
  // (with "Izinkan Semua Sesi Ini" option for multi-file refactors)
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
    agentLogs.push(event.payload);
    if (agentLogs.length > 100) agentLogs.shift();
    renderAgentLogs();
  });

  await listen<ClipboardEntry>(EVENT_CLIPBOARD_CHANGED, (event) => {
    const entry = event.payload;
    clipboardEntries = [entry, ...clipboardEntries.filter((e) => e.id !== entry.id && e.text !== entry.text)].slice(0, 30);
    renderClipboardEntries();
  });

  document.getElementById("clipboard-refresh-btn")?.addEventListener("click", () => {
    void loadClipboardHistory();
  });
  document.getElementById("clipboard-clear-btn")?.addEventListener("click", async () => {
    await invoke("clipboard_clear");
    clipboardEntries = [];
    renderClipboardEntries();
    showToast("Riwayat clipboard dibersihkan.");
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
    agentLogs = [];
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
        activeFilePath,
        provider,
        useAgent,
      });
      if (bubble && (bubble.dataset.placeholder === "1" || !(bubble.dataset.rawMarkdown ?? "").trim())) {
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

  sendChatPromptFn = executeChatPrompt;

  chatForm?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!(chatInput instanceof HTMLInputElement)) return;
    const rawPrompt = chatInput.value.trim();
    if (!rawPrompt) return;
    chatInput.value = "";
    await executeChatPrompt(rawPrompt);
  });

  // Macros form events
  document.getElementById("macro-reset-btn")?.addEventListener("click", resetMacroForm);
  document.getElementById("macro-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const item: CustomMacro = {
      id: (document.getElementById("macro-id") as HTMLInputElement).value.trim(),
      name: (document.getElementById("macro-name") as HTMLInputElement).value.trim(),
      command: (document.getElementById("macro-command") as HTMLInputElement).value.trim(),
      shortcut: (document.getElementById("macro-shortcut") as HTMLInputElement).value.trim(),
      description: (document.getElementById("macro-description") as HTMLInputElement).value.trim(),
      runInTerminal: (document.getElementById("macro-in-terminal") as HTMLInputElement).checked,
    };
    try {
      macrosList = await invoke<CustomMacro[]>("macros_save", { item });
      renderMacros();
      resetMacroForm();
      showToast(`Macro '${item.name}' disimpan.`);
    } catch (err) {
      showToast(String(err), true);
    }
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
    if ((event.metaKey || event.ctrlKey) && key === "w" && activeFilePath) {
      event.preventDefault();
      void closeEditorTab(activeFilePath);
      return;
    }
    for (const m of macrosList) {
      if (m.shortcut && matchesShortcut(event, m.shortcut)) {
        event.preventDefault();
        void runMacroById(m.id);
        return;
      }
    }
  });

  // Appearance (Theme, Pet Skin, Accessory, Proactive Reactions) listeners
  document.querySelectorAll<HTMLButtonElement>(".theme-choice-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const theme = btn.dataset.themeChoice;
      if (theme) void saveAppearanceSettings({ studioTheme: theme });
    });
  });

  document.getElementById("pet-skin-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    void saveAppearanceSettings({ petSkin: target.value });
  });

  document.getElementById("pet-accessory-select")?.addEventListener("change", (event) => {
    const target = event.target as HTMLSelectElement;
    void saveAppearanceSettings({ petAccessory: target.value });
  });

  document.getElementById("proactive-reactions-toggle")?.addEventListener("change", (event) => {
    const target = event.target as HTMLInputElement;
    void saveAppearanceSettings({ proactiveReactions: target.checked });
  });

  await listen<PetSettings>(EVENT_SETTINGS_CHANGED, (event) => {
    applyAppearanceToUi(event.payload);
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
  ]);
}

void bootstrap();

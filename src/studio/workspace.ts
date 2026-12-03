import { invoke } from "@tauri-apps/api/core";
import {
  AiConfig,
  SearchMatch,
  TerminalStatus,
  WorkspaceEntry,
  WorkspaceInfo,
} from "../types";
import { applyAiConfigToUi, loadAiProviderConfig, loadStudioChatHistory } from "./chat";
import {
  activateEditorTab,
  closeFindBar,
  openFileAtLine,
  openFileInEditor,
  renderEditorSidePane,
} from "./editor";
import { refreshGitStatus } from "./git";
import { openPromptModal, restoreStudioViewportAfterModal } from "./modals";
import { escapeHtml, normalizeWorkspacePath, showToast, studioState } from "./state";
import { updateTerminalBadge } from "./terminal";

export async function applyWorkspaceSwitch(nextCfg: AiConfig, notify = true): Promise<void> {
  applyAiConfigToUi(nextCfg);

  const normalizedNext = normalizeWorkspacePath(nextCfg.workspaceRoot ?? "");
  // Deduplicate if both direct invoke() and EVENT_AI_CONFIG_CHANGED fire for the same target
  if (
    normalizedNext === studioState.activeWorkspaceRoot ||
    normalizedNext === studioState.workspaceSwitchInFlight
  ) {
    return;
  }

  studioState.workspaceSwitchInFlight = normalizedNext;
  try {
    studioState.activeWorkspaceRoot = normalizedNext;
    studioState.openTabs.clear();
    studioState.expandedDirs.clear();
    studioState.explorerFilterQuery = "";

    const filterInput = document.getElementById("explorer-filter") as HTMLInputElement | null;
    if (filterInput) filterInput.value = "";

    // Reset side pane (Split View / Markdown Preview) and Find bar from previous workspace
    studioState.sidePaneMode = "none";
    studioState.splitPinnedPath = null;
    studioState.splitPinnedContent = "";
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
      showToast(`Workspace diperbarui: ${studioState.activeWorkspaceRoot || "(Default)"}`);
    }
  } finally {
    if (studioState.workspaceSwitchInFlight === normalizedNext) {
      studioState.workspaceSwitchInFlight = "";
    }
  }
}

export async function refreshWorkspace(): Promise<void> {
  studioState.workspacePathsCache = null;
  try {
    const info = await invoke<WorkspaceInfo>("workspace_get_info");
    studioState.activeWorkspaceRoot = normalizeWorkspacePath(info.root);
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

export async function loadRecentWorkspaces(): Promise<void> {
  const select = document.getElementById("recent-ws-select") as HTMLSelectElement | null;
  if (!select) return;
  try {
    const items = await invoke<string[]>("workspace_get_recent");
    const current = studioState.aiConfig?.workspaceRoot ?? "";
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

export async function runGlobalSearch(query: string): Promise<void> {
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

export async function renderFileTree(): Promise<void> {
  const treeEl = document.getElementById("file-tree");
  if (!treeEl) return;
  const seq = ++studioState.renderTreeSeq;
  const fragment = document.createDocumentFragment();
  await appendDirEntries(fragment, ".", 0, seq);
  if (seq !== studioState.renderTreeSeq) return;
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
    if (seq !== studioState.renderTreeSeq) return;
    const errDiv = document.createElement("div");
    errDiv.className = "px-2 py-1 text-rose-400";
    errDiv.textContent = String(err);
    container.appendChild(errDiv);
    return;
  }

  if (seq !== studioState.renderTreeSeq) return;

  const filterLc = studioState.explorerFilterQuery.trim().toLowerCase();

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
    const isSelected = studioState.activeFilePath === entry.path;
    row.className = `flex w-full items-center gap-1.5 rounded px-1.5 py-0.5 text-left transition ${
      isSelected
        ? "bg-cyan-500/25 text-cyan-200"
        : "text-slate-300 hover:bg-slate-800/80"
    }`;
    row.style.paddingLeft = `${depth * 12 + 6}px`;

    const isExpanded = studioState.expandedDirs.has(entry.path);
    const icon = entry.isDir ? (isExpanded ? "▾" : "▸") : "·";
    const gitMark = studioState.gitStatusMap.get(entry.path);
    const gitBadge = gitMark
      ? `<span class="ml-auto text-[10px] font-bold text-amber-300">${escapeHtml(gitMark)}</span>`
      : "";

    row.innerHTML = `<span class="w-3 shrink-0 text-slate-500">${icon}</span><span class="truncate ${entry.isDir ? "font-medium text-cyan-100" : ""}">${escapeHtml(entry.name)}</span>${gitBadge}`;

    row.addEventListener("click", () => {
      if (entry.isDir) {
        if (studioState.expandedDirs.has(entry.path)) {
          studioState.expandedDirs.delete(entry.path);
        } else {
          studioState.expandedDirs.add(entry.path);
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

export function setupWorkspaceEvents(): void {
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

  document.getElementById("change-ws-btn")?.addEventListener("click", async () => {
    try {
      const saved = await invoke<AiConfig | null>("workspace_pick_folder");
      if (!saved) return;
      await applyWorkspaceSwitch(saved);
    } catch {
      // Fallback to in-page path modal on non-macOS or if native dialog unavailable
      const currentRoot = studioState.aiConfig?.workspaceRoot ?? "";
      const nextRoot = await openPromptModal(
        "Ganti Folder Workspace",
        "Masukkan path lengkap folder proyek:",
        currentRoot,
        "Buka Workspace"
      );
      if (!nextRoot || nextRoot === currentRoot) return;
      if (!studioState.aiConfig) await loadAiProviderConfig();
      if (!studioState.aiConfig) return;
      try {
        const saved = await invoke<AiConfig>("save_ai_config", {
          config: { ...studioState.aiConfig, workspaceRoot: nextRoot },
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

  // Explorer filter
  const filterInput = document.getElementById("explorer-filter");
  if (filterInput instanceof HTMLInputElement) {
    filterInput.addEventListener("input", () => {
      studioState.explorerFilterQuery = filterInput.value;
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
}

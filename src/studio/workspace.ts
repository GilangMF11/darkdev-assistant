import { invoke } from "@tauri-apps/api/core";
import {
  AiConfig,
  AndroidEmulatorInfo,
  ProjectSwitcherData,
  SearchMatch,
  StudioWindowInfo,
  WorkspaceEntry,
  WorkspaceInfo,
} from "../types";
import { applyAiConfigToUi, loadAiProviderConfig, loadStudioChatHistory } from "./chat";
import {
  activateEditorTab,
  closeFindBar,
  openFileAtLine,
  openFileInEditor,
  reloadOpenTabsFromDisk,
  renderEditorSidePane,
  resetEditorRealtimeState,
} from "./editor";
import { refreshGitStatus } from "./git";
import { STUDIO_ICONS } from "./icons";
import { openConfirmModal, openPromptModal, restoreStudioViewportAfterModal } from "./modals";
import { loadStandaloneCanvasFiles } from "./canvas";
import { loadDatabaseConnections } from "./database";
import { loadDockerStatus } from "./docker";
import { loadKanbanBoard } from "./kanban";
import { loadOrchestratorData } from "./orchestrator";
import { loadSshProfiles } from "./ssh";
import { loadWikiPages } from "./wiki";
import { loadSquadData, stopFigcraftWatch } from "./squad";
import { loadPostmanData, stopPostmanWatch } from "./postman";
import {
  escapeHtml,
  normalizeWorkspacePath,
  showToast,
  studioState,
  switchTab,
  WORKSPACE_DRAG_MIME,
} from "./state";
import { resetTerminalForWorkspace } from "./terminal";

function projectNameFromPath(root: string): string {
  const clean = normalizeWorkspacePath(root);
  if (!clean) return "DarkDev Studio";
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? clean;
}

function updateProjectTitleUi(root: string): void {
  const clean = normalizeWorkspacePath(root);
  const name = clean ? projectNameFromPath(clean) : "(No workspace)";
  const labelEl = document.getElementById("project-switcher-label");
  if (labelEl) {
    labelEl.textContent = name;
    labelEl.title = clean || name;
  }
  const btnEl = document.getElementById("project-switcher-btn");
  if (btnEl && clean) {
    btnEl.title = `${clean} — Click to switch project`;
  }
  document.title = "DarkDev Studio";
}

async function confirmDirtyTabsBeforeSwitch(): Promise<boolean> {
  const dirtyCount = Array.from(studioState.openTabs.values()).filter(
    (tab) => tab.content !== tab.savedContent
  ).length;
  if (dirtyCount === 0) return true;
  return openConfirmModal(
    "Switch Project?",
    `You have unsaved changes in ${dirtyCount} file${dirtyCount === 1 ? "" : "s"}. Switching projects now will discard those changes.`,
    "Switch Anyway"
  );
}

interface EditorSessionTab {
  path: string;
  content: string;
  savedContent: string;
  readOnly?: boolean;
}

interface WorkspaceEditorSession {
  tabs: EditorSessionTab[];
  activePath: string | null;
}

const workspaceEditorSessions = new Map<string, WorkspaceEditorSession>();

async function restoreEditorSessionForWorkspace(
  workspaceRoot: string,
  previousRoot: string
): Promise<string | null> {
  studioState.openTabs.clear();
  const saved = workspaceEditorSessions.get(workspaceRoot);
  if (saved) {
    for (const tab of saved.tabs) {
      studioState.openTabs.set(tab.path, { ...tab });
    }
    if (saved.activePath && studioState.openTabs.has(saved.activePath)) {
      return saved.activePath;
    }
    return Array.from(studioState.openTabs.keys()).pop() ?? null;
  }

  const previous = previousRoot ? workspaceEditorSessions.get(previousRoot) : undefined;
  if (!previous) return null;
  let carriedActive: string | null = null;
  for (const tab of previous.tabs) {
    if (tab.readOnly) continue;
    try {
      const content = await invoke<string>("workspace_read_file", { relPath: tab.path });
      studioState.openTabs.set(tab.path, {
        path: tab.path,
        content,
        savedContent: content,
      });
      if (tab.path === previous.activePath) carriedActive = tab.path;
    } catch {
      // File is not present in the newly opened workspace; skip it.
    }
  }
  return carriedActive ?? (Array.from(studioState.openTabs.keys()).pop() ?? null);
}

export async function applyWorkspaceSwitch(nextCfg: AiConfig, notify = true): Promise<void> {
  applyAiConfigToUi(nextCfg);

  const normalizedNext = normalizeWorkspacePath(nextCfg.workspaceRoot ?? "");
  if (
    normalizedNext === studioState.activeWorkspaceRoot ||
    normalizedNext === studioState.workspaceSwitchInFlight
  ) {
    return;
  }

  studioState.workspaceSwitchInFlight = normalizedNext;
  try {
    const previousRoot = studioState.activeWorkspaceRoot;
    const previousTab = document.querySelector<HTMLButtonElement>(".studio-tab.studio-tab-active")?.dataset.tab;
    if (previousRoot && previousRoot !== normalizedNext) {
      workspaceEditorSessions.set(previousRoot, {
        tabs: Array.from(studioState.openTabs.values()).map((tab) => ({
          path: tab.path,
          content: tab.readOnly ? tab.content : tab.savedContent,
          savedContent: tab.savedContent,
          readOnly: tab.readOnly,
        })),
        activePath: studioState.activeFilePath,
      });
    }

    studioState.activeWorkspaceRoot = normalizedNext;
    studioState.openTabs.clear();
    resetEditorRealtimeState();
    studioState.expandedDirs.clear();
    studioState.explorerFilterQuery = "";
    updateProjectTitleUi(normalizedNext);

    const filterInput = document.getElementById("explorer-filter") as HTMLInputElement | null;
    if (filterInput) filterInput.value = "";

    // Reset side pane (Split View / Markdown Preview) and Find bar from previous workspace
    studioState.sidePaneMode = "none";
    studioState.splitPinnedPath = null;
    studioState.splitPinnedContent = "";
    renderEditorSidePane();
    closeFindBar();

    // Clear stale Search, Diff, and Terminal output from previous workspace
    const searchResultsEl = document.getElementById("global-search-results");
    if (searchResultsEl) {
      searchResultsEl.innerHTML = `<div class="p-3 text-slate-500">Enter a keyword to search the entire workspace.</div>`;
    }
    const searchCountEl = document.getElementById("global-search-count");
    if (searchCountEl) searchCountEl.textContent = "";
    const diffViewerEl = document.getElementById("diff-viewer");
    if (diffViewerEl) diffViewerEl.innerHTML = "";
    const diffTitleEl = document.getElementById("diff-title");
    if (diffTitleEl) diffTitleEl.textContent = "Git Diff (Entire Workspace)";
    const gitReviewBox = document.getElementById("git-review-box");
    if (gitReviewBox) gitReviewBox.classList.add("hidden");

    // Restore the editor session for this workspace (or carry over tabs whose files exist there)
    const restoredActivePath = await restoreEditorSessionForWorkspace(
      normalizedNext,
      previousRoot
    );
    activateEditorTab(restoredActivePath, true);
    if (restoredActivePath) {
      void reloadOpenTabsFromDisk();
    }
    if (previousTab && previousTab !== "editor" && restoredActivePath) {
      switchTab(previousTab);
    }

    // Stop workspace-bound watchers before loading the new workspace
    await Promise.all([stopPostmanWatch(), stopFigcraftWatch()]);

    await Promise.all([
      refreshWorkspace(),
      loadStudioChatHistory(),
      loadSquadData(),
      loadKanbanBoard(),
      loadWikiPages(),
      loadSshProfiles(),
      loadDockerStatus(),
      loadStandaloneCanvasFiles(),
      loadOrchestratorData(),
      loadDatabaseConnections(),
      loadPostmanData(),
    ]);

    try {
      await resetTerminalForWorkspace(nextCfg.workspaceRoot || null);
    } catch {
      // ignore if workspace path is invalid
    }

    restoreStudioViewportAfterModal();
    if (notify) {
      showToast(`Active project: ${projectNameFromPath(studioState.activeWorkspaceRoot)}`);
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
    updateProjectTitleUi(info.root);

    const branchEl = document.getElementById("ws-branch-badge");
    const footerBranchBtn = document.getElementById("footer-branch-btn");
    const footerBranchLabel = document.getElementById("footer-branch-label");
    if (branchEl) {
      if (info.gitBranch) {
        branchEl.textContent = info.gitBranch;
        branchEl.title = `Active Git branch: ${info.gitBranch}`;
        branchEl.classList.remove("hidden");
        branchEl.classList.add("inline-flex");
      } else {
        branchEl.classList.add("hidden");
        branchEl.classList.remove("inline-flex");
      }
    }
    if (footerBranchBtn && footerBranchLabel) {
      if (info.gitBranch) {
        footerBranchLabel.textContent = info.gitBranch;
        footerBranchBtn.classList.remove("hidden");
        footerBranchBtn.classList.add("inline-flex");
      } else {
        footerBranchBtn.classList.add("hidden");
        footerBranchBtn.classList.remove("inline-flex");
      }
    }
  } catch (err) {
    showToast(`Failed to load workspace info: ${String(err)}`, true);
  }

  await refreshGitStatus();
  await renderFileTree();
  void refreshAndroidEmulatorFooter();
}

let androidEmulatorInfo: AndroidEmulatorInfo | null = null;
let selectedAndroidAvd: string | null = null;
let androidPopoverOpen = false;

function closeAndroidPopover(): void {
  androidPopoverOpen = false;
  document.getElementById("footer-android-popover")?.classList.add("hidden");
  document.getElementById("footer-android-btn")?.setAttribute("aria-expanded", "false");
}

function renderAndroidEmulatorPopover(): void {
  const pop = document.getElementById("footer-android-popover");
  if (!pop) return;
  const info = androidEmulatorInfo;
  pop.innerHTML = "";

  const header = document.createElement("div");
  header.className = "mb-1 flex items-center justify-between px-2 py-1";
  header.innerHTML = `<span class="text-[11px] font-medium text-[#ededed]">Android Emulators</span>`;
  const rescanBtn = document.createElement("button");
  rescanBtn.type = "button";
  rescanBtn.textContent = "Rescan";
  rescanBtn.className =
    "rounded px-1.5 py-0.5 text-[10px] font-medium text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
  rescanBtn.addEventListener("click", (e) => {
    e.stopPropagation();
    void refreshAndroidEmulatorFooter();
  });
  header.appendChild(rescanBtn);
  pop.appendChild(header);

  if (!info || (!info.sdkAvailable && info.avds.length === 0 && info.runningDevices.length === 0)) {
    const empty = document.createElement("div");
    empty.className = "rounded-lg bg-[#19191b] px-2.5 py-2 text-[11px] leading-relaxed text-[#85858b]";
    empty.textContent =
      "Android SDK Emulator not found. Set ANDROID_HOME or install Android SDK Emulator.";
    pop.appendChild(empty);
    return;
  }

  if (info.runningDevices.length > 0) {
    const runHdr = document.createElement("div");
    runHdr.className = "px-2 py-1 text-[10px] font-medium text-[#85858b]";
    runHdr.textContent = "Running devices";
    pop.appendChild(runHdr);
    for (const dev of info.runningDevices) {
      const row = document.createElement("div");
      row.className =
        "flex items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-xs text-[#ededed]";
      row.innerHTML = `
        <span class="flex min-w-0 items-center gap-2">
          <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-[#4cc38a]"></span>
          <span class="truncate font-mono text-[11px]">${escapeHtml(dev)}</span>
        </span>
        <span class="shrink-0 font-mono text-[10px] text-[#4cc38a]">Running</span>
      `;
      pop.appendChild(row);
    }
  }

  if (info.avds.length === 0) {
    const noAvd = document.createElement("div");
    noAvd.className = "mt-1 rounded-lg bg-[#19191b] px-2.5 py-2 text-[11px] text-[#85858b]";
    noAvd.textContent = "No Android Virtual Devices (AVDs) configured yet.";
    pop.appendChild(noAvd);
    return;
  }

  const avdHdr = document.createElement("div");
  avdHdr.className = "mt-1 px-2 py-1 text-[10px] font-medium text-[#85858b]";
  avdHdr.textContent = "Available AVDs (click to launch)";
  pop.appendChild(avdHdr);

  for (const avd of info.avds) {
    const isSelected = selectedAndroidAvd === avd;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.setAttribute("role", "menuitem");
    btn.className = `flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors duration-150 ${
      isSelected
        ? "bg-[#232325] text-[#ededed]"
        : "text-[#a1a1a6] hover:bg-[#232325] hover:text-[#ededed]"
    }`;
    btn.innerHTML = `
      <span class="truncate font-mono text-[11px]">${escapeHtml(avd)}</span>
      <span class="shrink-0 text-[10px] text-[#85858b]">Launch</span>
    `;
    btn.addEventListener("click", async () => {
      selectedAndroidAvd = avd;
      closeAndroidPopover();
      renderAndroidFooterTrigger();
      try {
        const msg = await invoke<string>("workspace_launch_android_emulator", { avdName: avd });
        showToast(msg);
        window.setTimeout(() => void refreshAndroidEmulatorFooter(), 3000);
      } catch (err) {
        showToast(String(err), true);
      }
    });
    pop.appendChild(btn);
  }
}

function renderAndroidFooterTrigger(): void {
  const wrap = document.getElementById("footer-android-wrap");
  const dot = document.getElementById("footer-android-dot");
  const label = document.getElementById("footer-android-label");
  if (!wrap || !label) return;

  const info = androidEmulatorInfo;
  if (!info || !info.isAndroidProject) {
    wrap.classList.add("hidden");
    wrap.classList.remove("inline-flex");
    closeAndroidPopover();
    return;
  }

  wrap.classList.remove("hidden");
  wrap.classList.add("inline-flex");

  const hasRunning = info.runningDevices.length > 0;
  if (dot) {
    dot.classList.toggle("bg-[#4cc38a]", hasRunning);
    dot.classList.toggle("bg-[#85858b]", !hasRunning);
  }

  if (selectedAndroidAvd) {
    label.textContent = selectedAndroidAvd;
  } else if (hasRunning) {
    label.textContent = info.runningDevices[0]!;
  } else if (info.avds.length > 0) {
    label.textContent = `Android (${info.avds.length} AVD${info.avds.length === 1 ? "" : "s"})`;
  } else {
    label.textContent = "Android Emulator";
  }

  if (androidPopoverOpen) {
    renderAndroidEmulatorPopover();
  }
}

export async function refreshAndroidEmulatorFooter(): Promise<void> {
  try {
    androidEmulatorInfo = await invoke<AndroidEmulatorInfo>("workspace_android_emulators");
    renderAndroidFooterTrigger();
  } catch {
    androidEmulatorInfo = null;
    renderAndroidFooterTrigger();
  }
}

export async function runGlobalSearch(query: string): Promise<void> {
  const resultsEl = document.getElementById("global-search-results");
  const countEl = document.getElementById("global-search-count");
  if (!resultsEl) return;

  const trimmed = query.trim();
  if (!trimmed) {
    if (countEl) countEl.textContent = "";
    resultsEl.innerHTML = `<div class="text-slate-400">Enter a search keyword.</div>`;
    return;
  }

  resultsEl.innerHTML = `<div class="text-slate-300">Searching for '${escapeHtml(trimmed)}'...</div>`;
  try {
    const matches = await invoke<SearchMatch[]>("workspace_search", {
      query: trimmed,
      maxResults: 200,
    });
    if (countEl) countEl.textContent = `${matches.length} results`;
    if (matches.length === 0) {
      resultsEl.innerHTML = `<div class="text-[#85858b]">No matches found for '${escapeHtml(trimmed)}'.</div>`;
      return;
    }

    resultsEl.innerHTML = "";
    for (const m of matches) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className =
        "flex w-full flex-col rounded border border-slate-800/80 bg-slate-900/60 px-2.5 py-1.5 text-left transition hover:border-slate-600 hover:bg-slate-800/80";
      btn.innerHTML = `
        <div class="flex items-center justify-between gap-2">
          <span class="font-semibold text-slate-100">${escapeHtml(m.path)}</span>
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
  const hadError = await appendDirEntries(fragment, ".", 0, seq);
  if (seq !== studioState.renderTreeSeq) return;
  treeEl.innerHTML = "";
  if (!hadError && fragment.childNodes.length === 0) {
    const empty = document.createElement("div");
    empty.className = "px-2 py-3 text-center text-[11px] text-slate-500";
    empty.textContent = studioState.explorerFilterQuery.trim()
      ? "No matching files"
      : "This folder is empty";
    treeEl.appendChild(empty);
    return;
  }
  treeEl.appendChild(fragment);
}

async function appendDirEntries(
  container: HTMLElement | DocumentFragment,
  relPath: string,
  depth: number,
  seq: number
): Promise<boolean> {
  let entries: WorkspaceEntry[] = [];
  try {
    entries = await invoke<WorkspaceEntry[]>("workspace_list_tree", { relPath });
  } catch (err) {
    if (seq !== studioState.renderTreeSeq) return true;
    const errDiv = document.createElement("div");
    errDiv.className = "px-2 py-1.5 text-[11px] text-rose-400";
    errDiv.textContent = `Failed to read folder: ${String(err)}`;
    container.appendChild(errDiv);
    return true;
  }

  if (seq !== studioState.renderTreeSeq) return false;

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
    row.className = `flex min-h-[28px] w-full items-center gap-1.5 rounded px-1.5 py-1 text-left transition ${
      isSelected
        ? "bg-white/10 text-white font-medium"
        : "text-slate-300 hover:bg-white/[0.06] hover:text-slate-100"
    }`;
    row.style.paddingLeft = `${depth * 12 + 6}px`;

    const isExpanded = studioState.expandedDirs.has(entry.path);
    const chevronHtml = entry.isDir
      ? `<span class="flex h-3.5 w-3.5 shrink-0 items-center justify-center text-slate-500">${
          isExpanded ? STUDIO_ICONS.chevronDown : STUDIO_ICONS.chevronRight
        }</span>`
      : `<span class="w-3.5 shrink-0"></span>`;
    const typeIconHtml = entry.isDir
      ? `<span class="flex h-3.5 w-3.5 shrink-0 items-center justify-center text-slate-400">${
          isExpanded ? STUDIO_ICONS.folderOpen : STUDIO_ICONS.folder
        }</span>`
      : `<span class="flex h-3.5 w-3.5 shrink-0 items-center justify-center text-slate-500">${STUDIO_ICONS.file}</span>`;
    const gitMark = studioState.gitStatusMap.get(entry.path);
    const gitBadge = gitMark
      ? `<span class="ml-auto shrink-0 text-[10px] font-bold text-amber-300">${escapeHtml(gitMark)}</span>`
      : "";

    row.innerHTML = `${chevronHtml}${typeIconHtml}<span class="truncate ${
      entry.isDir ? "font-medium text-slate-100" : ""
    }">${escapeHtml(entry.name)}</span>${gitBadge}`;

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

    if (!entry.isDir) {
      row.draggable = true;
      row.classList.add("file-tree-draggable");
      row.addEventListener("dragstart", (event) => {
        if (!event.dataTransfer) return;
        event.dataTransfer.effectAllowed = "copy";
        event.dataTransfer.setData(WORKSPACE_DRAG_MIME, entry.path);
        event.dataTransfer.setData("text/plain", entry.path);
        studioState.draggedWorkspacePath = entry.path;
        row.classList.add("dragging");
        document.body.classList.add("dragging-workspace-file");
      });
      row.addEventListener("dragend", () => {
        studioState.draggedWorkspacePath = null;
        row.classList.remove("dragging");
        document.body.classList.remove("dragging-workspace-file");
      });
    }

    container.appendChild(row);

    if (entry.isDir && isExpanded) {
      await appendDirEntries(container, entry.path, depth + 1, seq);
    }
  }
  return false;
}

// --- Project Switcher Popover & Multi-Window Actions ---

function closeProjectSwitcher(restoreFocus = false): void {
  const popover = document.getElementById("project-switcher-popover");
  const btn = document.getElementById("project-switcher-btn");
  if (!popover || popover.classList.contains("hidden")) return;
  popover.classList.add("hidden");
  btn?.setAttribute("aria-expanded", "false");
  if (restoreFocus) btn?.focus();
}

async function switchProjectInCurrentWindow(targetPath: string): Promise<void> {
  closeProjectSwitcher();
  if (normalizeWorkspacePath(targetPath) === studioState.activeWorkspaceRoot) return;
  if (!(await confirmDirtyTabsBeforeSwitch())) return;
  try {
    const saved = await invoke<AiConfig>("workspace_switch_to", { path: targetPath });
    await applyWorkspaceSwitch(saved);
  } catch (err) {
    showToast(String(err), true);
  }
}

async function openProjectInNewWindow(targetPath: string): Promise<void> {
  closeProjectSwitcher();
  try {
    const info = await invoke<StudioWindowInfo>("open_studio_window", {
      workspacePath: targetPath,
      forceNew: false,
    });
    if (info.focusedExisting) {
      showToast(`Memfokuskan window ${info.projectName}`);
    } else {
      showToast(`Opened ${info.projectName} in a new window`);
    }
  } catch (err) {
    showToast(String(err), true);
  }
}

async function pickFolderForCurrentWindow(): Promise<void> {
  closeProjectSwitcher();
  if (!(await confirmDirtyTabsBeforeSwitch())) return;
  try {
    const saved = await invoke<AiConfig | null>("workspace_pick_folder");
    if (!saved) return;
    await applyWorkspaceSwitch(saved);
  } catch {
    // Fallback to in-page path modal when native folder picker is unavailable
    const currentRoot = studioState.activeWorkspaceRoot;
    const nextRoot = await openPromptModal(
      "Select Project Folder",
      "Enter the full project folder path:",
      currentRoot,
      "Open Project"
    );
    if (!nextRoot || normalizeWorkspacePath(nextRoot) === currentRoot) return;
    try {
      const saved = await invoke<AiConfig>("workspace_switch_to", { path: nextRoot });
      await applyWorkspaceSwitch(saved);
    } catch (err) {
      if (!studioState.aiConfig) await loadAiProviderConfig();
      showToast(String(err), true);
    }
  }
}

const LS_PINNED_WORKSPACES = "darkdev.studio.pinnedWorkspaces";

function loadPinnedWorkspaces(): string[] {
  try {
    const raw = localStorage.getItem(LS_PINNED_WORKSPACES);
    const parsed = raw ? JSON.parse(raw) : [];
    return Array.isArray(parsed)
      ? parsed.filter((s): s is string => typeof s === "string" && s.trim().length > 0)
      : [];
  } catch {
    return [];
  }
}

function isWorkspacePinned(path: string): boolean {
  const norm = normalizeWorkspacePath(path);
  return loadPinnedWorkspaces().some((p) => normalizeWorkspacePath(p) === norm);
}

function togglePinWorkspace(path: string): boolean {
  const norm = normalizeWorkspacePath(path);
  if (!norm) return false;
  const list = loadPinnedWorkspaces();
  const exists = list.some((p) => normalizeWorkspacePath(p) === norm);
  const next = exists
    ? list.filter((p) => normalizeWorkspacePath(p) !== norm)
    : [norm, ...list].slice(0, 20);
  try {
    localStorage.setItem(LS_PINNED_WORKSPACES, JSON.stringify(next));
  } catch {
    // ignore storage quota
  }
  return !exists;
}

function pinIconSvg(pinned: boolean): string {
  return `<svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="${pinned ? "currentColor" : "none"}" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>`;
}

async function renderProjectSwitcherPopover(): Promise<void> {
  const popover = document.getElementById("project-switcher-popover");
  if (!popover) return;
  popover.innerHTML = `<div class="px-2 py-3 text-center text-[11px] text-[#85858b]">Loading projects...</div>`;

  let data: ProjectSwitcherData;
  try {
    data = await invoke<ProjectSwitcherData>("workspace_list_projects");
    studioState.currentWindowLabel = data.currentWindowLabel;
  } catch (err) {
    popover.innerHTML = `<div class="px-2 py-2 text-[11px] text-[#e5484d]">${escapeHtml(String(err))}</div>`;
    return;
  }

  popover.innerHTML = "";
  const currentNorm = normalizeWorkspacePath(data.currentWorkspaceRoot);

  // 1. Active Project
  const activeSec = document.createElement("div");
  activeSec.className = "mb-2";
  const activeHeader = document.createElement("div");
  activeHeader.className = "px-2 py-1 text-[11px] font-medium text-[#85858b]";
  activeHeader.textContent = "Active project";
  activeSec.appendChild(activeHeader);

  const activeRow = document.createElement("div");
  activeRow.className = "flex items-center justify-between gap-2 rounded-lg bg-[#19191b] px-2 py-1.5";
  activeRow.innerHTML = `
    <div class="min-w-0 flex-1">
      <div class="truncate text-[12px] font-medium text-[#ededed]">${escapeHtml(projectNameFromPath(currentNorm))}</div>
      <div class="truncate font-mono text-[10px] text-[#85858b]" title="${escapeHtml(currentNorm)}">${escapeHtml(currentNorm || "(Not set)")}</div>
    </div>
  `;
  if (currentNorm) {
    const pinned = isWorkspacePinned(currentNorm);
    const pinBtn = document.createElement("button");
    pinBtn.type = "button";
    pinBtn.title = pinned ? "Unpin workspace" : "Pin workspace";
    pinBtn.setAttribute("aria-label", pinBtn.title);
    pinBtn.className = `flex h-6 w-6 shrink-0 items-center justify-center rounded-md transition-colors duration-150 hover:bg-[#232325] ${
      pinned ? "text-[#e5a93c]" : "text-[#85858b] hover:text-[#ededed]"
    }`;
    pinBtn.innerHTML = pinIconSvg(pinned);
    pinBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      togglePinWorkspace(currentNorm);
      void renderProjectSwitcherPopover();
    });
    activeRow.appendChild(pinBtn);
  }
  const checkSpan = document.createElement("span");
  checkSpan.className = "shrink-0 text-[#4cc38a]";
  checkSpan.innerHTML = STUDIO_ICONS.check;
  activeRow.appendChild(checkSpan);
  activeSec.appendChild(activeRow);
  popover.appendChild(activeSec);

  // 2. Other Open Windows (only shown when > 1 window is open)
  const otherWindows = data.openWindows.filter((w) => !w.isCurrent);
  if (otherWindows.length > 0) {
    const winSec = document.createElement("div");
    winSec.className = "mb-2 border-t border-white/[0.08] pt-2";
    const hdr = document.createElement("div");
    hdr.className = "px-2 py-1 text-[11px] font-medium text-[#85858b]";
    hdr.textContent = "Other open windows";
    winSec.appendChild(hdr);

    for (const win of otherWindows) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.dataset.switcherItem = "true";
      btn.className =
        "flex w-full items-center justify-between gap-2 rounded-md px-2 py-1.5 text-left transition-colors duration-150 hover:bg-[#232325] focus:bg-[#232325]";
      btn.innerHTML = `
        <div class="min-w-0">
          <div class="truncate text-[12px] text-[#ededed]">${escapeHtml(win.projectName)}</div>
          <div class="truncate font-mono text-[10px] text-[#85858b]">${escapeHtml(win.workspaceRoot)}</div>
        </div>
        <span class="shrink-0 rounded-md border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1a6]">${escapeHtml(win.label)}</span>
      `;
      btn.addEventListener("click", async () => {
        closeProjectSwitcher();
        try {
          await invoke("studio_focus_window", { label: win.label });
        } catch (err) {
          showToast(String(err), true);
        }
      });
      winSec.appendChild(btn);
    }
    popover.appendChild(winSec);
  }

  // 3. Pinned + Recent Projects (pinned sorted first)
  const pinnedPaths = loadPinnedWorkspaces();
  const knownByNorm = new Map(
    data.recentProjects.map((p) => [normalizeWorkspacePath(p.path), p])
  );
  for (const pinnedPath of pinnedPaths) {
    const norm = normalizeWorkspacePath(pinnedPath);
    if (norm && norm !== currentNorm && !knownByNorm.has(norm)) {
      knownByNorm.set(norm, {
        path: norm,
        name: projectNameFromPath(norm),
        exists: true,
      });
    }
  }
  const recentList = Array.from(knownByNorm.values())
    .filter((p) => normalizeWorkspacePath(p.path) !== currentNorm)
    .sort((a, b) => Number(isWorkspacePinned(b.path)) - Number(isWorkspacePinned(a.path)));

  if (recentList.length > 0) {
    const recSec = document.createElement("div");
    recSec.className = "mb-2 border-t border-white/[0.08] pt-2";
    const hdr = document.createElement("div");
    hdr.className = "px-2 py-1 text-[11px] font-medium text-[#85858b]";
    hdr.textContent = "Workspaces";
    recSec.appendChild(hdr);

    for (const proj of recentList) {
      const row = document.createElement("div");
      row.className = "flex items-center gap-1 rounded-md transition-colors duration-150 hover:bg-[#232325]";

      if (proj.exists) {
        const mainBtn = document.createElement("button");
        mainBtn.type = "button";
        mainBtn.dataset.switcherItem = "true";
        mainBtn.dataset.projectPath = proj.path;
        mainBtn.title = `${proj.path} (Enter: this window · Shift+Enter: new window)`;
        mainBtn.className = "min-w-0 flex-1 rounded-md px-2 py-1.5 text-left focus:bg-[#232325]";
        mainBtn.innerHTML = `
          <div class="truncate text-[12px] text-[#ededed]">${escapeHtml(proj.name)}</div>
          <div class="truncate font-mono text-[10px] text-[#85858b]">${escapeHtml(proj.path)}</div>
        `;
        mainBtn.addEventListener("click", () => {
          void switchProjectInCurrentWindow(proj.path);
        });

        const pinned = isWorkspacePinned(proj.path);
        const pinBtn = document.createElement("button");
        pinBtn.type = "button";
        pinBtn.title = pinned ? `Unpin ${proj.name}` : `Pin ${proj.name}`;
        pinBtn.setAttribute("aria-label", pinBtn.title);
        pinBtn.className = `flex h-7 w-7 shrink-0 items-center justify-center rounded-md transition-colors duration-150 hover:bg-[#19191b] ${
          pinned ? "text-[#e5a93c]" : "text-[#85858b] hover:text-[#ededed]"
        }`;
        pinBtn.innerHTML = pinIconSvg(pinned);
        pinBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePinWorkspace(proj.path);
          void renderProjectSwitcherPopover();
        });

        const newWinBtn = document.createElement("button");
        newWinBtn.type = "button";
        newWinBtn.title = `Open ${proj.name} in new window`;
        newWinBtn.setAttribute("aria-label", `Open ${proj.name} in new window`);
        newWinBtn.className =
          "mr-1 flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[#85858b] transition-colors duration-150 hover:bg-[#19191b] hover:text-[#ededed]";
        newWinBtn.innerHTML = STUDIO_ICONS.externalWindow;
        newWinBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          void openProjectInNewWindow(proj.path);
        });

        row.append(mainBtn, pinBtn, newWinBtn);
      } else {
        const missingInfo = document.createElement("div");
        missingInfo.className = "min-w-0 flex-1 px-2 py-1.5 opacity-60";
        missingInfo.innerHTML = `
          <div class="flex items-center gap-1.5">
            <span class="truncate text-[12px] text-[#85858b] line-through">${escapeHtml(proj.name)}</span>
            <span class="shrink-0 rounded-md border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 text-[10px] text-[#e5484d]">Not found</span>
          </div>
          <div class="truncate font-mono text-[10px] text-[#85858b]">${escapeHtml(proj.path)}</div>
        `;

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.title = "Remove from recent projects";
        delBtn.setAttribute("aria-label", `Remove ${proj.name} from recent projects`);
        delBtn.className =
          "mr-1 flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-[#85858b] transition-colors duration-150 hover:bg-[#e5484d]/20 hover:text-[#f2a2a5]";
        delBtn.innerHTML = STUDIO_ICONS.trash;
        delBtn.addEventListener("click", async (e) => {
          e.stopPropagation();
          try {
            await invoke("workspace_remove_recent", { path: proj.path });
            await renderProjectSwitcherPopover();
          } catch (err) {
            showToast(String(err), true);
          }
        });

        row.appendChild(missingInfo);
        row.appendChild(delBtn);
      }

      recSec.appendChild(row);
    }
    popover.appendChild(recSec);
  }

  // 4. Footer: Pick Folder
  const footer = document.createElement("div");
  footer.className = "border-t border-white/10 pt-2";
  const pickBtn = document.createElement("button");
  pickBtn.type = "button";
  pickBtn.dataset.switcherItem = "true";
  pickBtn.className =
    "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12px] font-medium text-slate-200 hover:bg-white/[0.08] focus:bg-white/[0.08]";
  pickBtn.innerHTML = `${STUDIO_ICONS.plus}<span>Select Project Folder</span>`;
  pickBtn.addEventListener("click", () => {
    void pickFolderForCurrentWindow();
  });
  footer.appendChild(pickBtn);
  popover.appendChild(footer);

  // Focus first actionable item for keyboard ergonomics
  const firstItem = popover.querySelector<HTMLButtonElement>('[data-switcher-item="true"]');
  firstItem?.focus();
}

export function setupWorkspaceEvents(): void {
  // Project Switcher toggle + keyboard navigation + outside click
  const switcherBtn = document.getElementById("project-switcher-btn");
  const popover = document.getElementById("project-switcher-popover");

  switcherBtn?.addEventListener("click", () => {
    if (!popover) return;
    const isHidden = popover.classList.contains("hidden");
    if (isHidden) {
      popover.classList.remove("hidden");
      switcherBtn.setAttribute("aria-expanded", "true");
      void renderProjectSwitcherPopover();
    } else {
      closeProjectSwitcher();
    }
  });

  popover?.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      closeProjectSwitcher(true);
      return;
    }
    const items = Array.from(
      popover.querySelectorAll<HTMLButtonElement>('[data-switcher-item="true"]')
    );
    if (items.length === 0) return;
    const idx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(idx + 1) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(idx - 1 + items.length) % items.length]?.focus();
    } else if (event.key === "Enter" && event.shiftKey) {
      const active = document.activeElement as HTMLElement | null;
      const projPath = active?.dataset.projectPath;
      if (projPath) {
        event.preventDefault();
        void openProjectInNewWindow(projPath);
      }
    }
  });

  document.addEventListener("click", (event) => {
    if (!popover || popover.classList.contains("hidden")) return;
    const target = event.target as Node | null;
    if (target && !popover.contains(target) && !switcherBtn?.contains(target)) {
      closeProjectSwitcher();
    }
  });

  // New Studio Window button
  document.getElementById("new-window-btn")?.addEventListener("click", async () => {
    try {
      await invoke<StudioWindowInfo>("open_studio_window", {
        workspacePath: null,
        forceNew: true,
      });
    } catch (err) {
      showToast(String(err), true);
    }
  });

  // VS Code-style footer Git branch & Android emulator picker events
  document.getElementById("footer-branch-btn")?.addEventListener("click", () => {
    switchTab("diff");
  });

  document.getElementById("footer-android-btn")?.addEventListener("click", (e) => {
    e.stopPropagation();
    androidPopoverOpen = !androidPopoverOpen;
    const pop = document.getElementById("footer-android-popover");
    const btn = document.getElementById("footer-android-btn");
    if (androidPopoverOpen) {
      renderAndroidEmulatorPopover();
      pop?.classList.remove("hidden");
      btn?.setAttribute("aria-expanded", "true");
      void refreshAndroidEmulatorFooter();
    } else {
      closeAndroidPopover();
    }
  });

  document.addEventListener("click", (e) => {
    if (!androidPopoverOpen) return;
    const wrap = document.getElementById("footer-android-wrap");
    if (wrap && e.target instanceof Node && !wrap.contains(e.target)) {
      closeAndroidPopover();
    }
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && androidPopoverOpen) {
      closeAndroidPopover();
    }
  });

  // Global Search form
  document.getElementById("global-search-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    const input = document.getElementById("global-search-input") as HTMLInputElement | null;
    if (input) void runGlobalSearch(input.value);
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
      "New File",
      "Enter file path relative to workspace:",
      "notes.md",
      "Create File"
    );
    if (!relPath) return;
    try {
      await invoke("workspace_create_entry", { relPath, isDir: false });
      await refreshWorkspace();
      await openFileInEditor(relPath, true);
      showToast(`File created: ${relPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("new-folder-btn")?.addEventListener("click", async () => {
    const relPath = await openPromptModal(
      "New Folder",
      "Enter folder path relative to workspace:",
      "src/new-module",
      "Create Folder"
    );
    if (!relPath) return;
    try {
      await invoke("workspace_create_entry", { relPath, isDir: true });
      await refreshWorkspace();
      showToast(`Folder created: ${relPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });
}

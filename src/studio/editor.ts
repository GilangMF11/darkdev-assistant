import { invoke } from "@tauri-apps/api/core";
import { renderMarkdownToHtml } from "../markdownPreview";
import { detectLanguage, highlightCode } from "../syntaxHighlight";
import { updateChatContextStrip } from "./chat";
import { loadGitDiff, refreshGitStatus } from "./git";
import {
  openConfirmModal,
  openPromptModal,
  restoreStudioViewportAfterModal,
} from "./modals";
import { showToast, studioState, switchTab } from "./state";
import { refreshWorkspace, renderFileTree } from "./workspace";

function setEditorToolbarEnabled(_enabled: boolean, readOnly = false): void {
  // Keep normal toolbar buttons interactive for guidance toasts,
  // but disable mutating / LLM-sending buttons for read-only Postman buffers (AC-6, AC-8, AC-10).
  const restrictedIds = [
    "editor-save-btn",
    "editor-rename-btn",
    "editor-delete-btn",
    "editor-refactor-btn",
    "editor-ask-ai-btn",
  ];
  for (const id of restrictedIds) {
    const btn = document.getElementById(id) as HTMLButtonElement | null;
    if (btn) btn.disabled = readOnly;
  }
}

function isActiveTabReadOnly(): boolean {
  if (!studioState.activeFilePath) return false;
  return Boolean(studioState.openTabs.get(studioState.activeFilePath)?.readOnly);
}

export function renderEditorTabs(): void {
  const tabsEl = document.getElementById("editor-tabs");
  if (!tabsEl) return;

  if (studioState.openTabs.size === 0) {
    tabsEl.innerHTML = `<span class="text-[11px] text-[#85858b]">No open files</span>`;
    return;
  }

  tabsEl.innerHTML = "";
  for (const [path, tab] of studioState.openTabs.entries()) {
    const isActive = path === studioState.activeFilePath;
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

export function syncEditorVisuals(): void {
  const textarea = document.getElementById("editor-textarea");
  const gutter = document.getElementById("editor-gutter");
  const highlight = document.getElementById("editor-highlight");
  const dot = document.getElementById("editor-dirty-dot");
  const linesEl = document.getElementById("status-lines");
  const langEl = document.getElementById("status-lang");

  if (!(textarea instanceof HTMLTextAreaElement)) return;

  const value = textarea.value;
  if (studioState.activeFilePath) {
    const tab = studioState.openTabs.get(studioState.activeFilePath);
    if (tab) tab.content = value;
  }

  const lineCount = value ? value.split("\n").length : 1;
  if (gutter) {
    const nums: string[] = [];
    for (let i = 1; i <= lineCount; i++) nums.push(String(i));
    gutter.textContent = nums.join("\n");
  }

  if (highlight) {
    highlight.innerHTML = studioState.activeFilePath
      ? highlightCode(value, studioState.activeFilePath)
      : "";
  }

  if (dot) {
    const tab = studioState.activeFilePath
      ? studioState.openTabs.get(studioState.activeFilePath)
      : null;
    const dirty = Boolean(tab && tab.content !== tab.savedContent);
    dot.classList.toggle("hidden", !dirty);
  }

  if (linesEl) {
    linesEl.textContent = `${lineCount} line${lineCount === 1 ? "" : "s"} · ${value.length} chars`;
  }
  if (langEl) {
    langEl.textContent = detectLanguage(studioState.activeFilePath);
  }

  updateCursorStatus();
  renderEditorTabs();
  if (studioState.sidePaneMode === "markdown") {
    renderEditorSidePane();
  }
}

export function renderEditorSidePane(): void {
  const pane = document.getElementById("editor-side-pane");
  const titleEl = document.getElementById("editor-side-title");
  const bodyEl = document.getElementById("editor-side-body");
  const previewBtn = document.getElementById("editor-preview-btn");
  const splitBtn = document.getElementById("editor-split-btn");
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;

  if (!pane || !titleEl || !bodyEl) return;

  const isMd = studioState.sidePaneMode === "markdown";
  const isSplit = studioState.sidePaneMode === "split";
  previewBtn?.setAttribute("aria-pressed", String(isMd));
  previewBtn?.classList.toggle("btn-primary", isMd);
  previewBtn?.classList.toggle("btn-neutral", !isMd);
  splitBtn?.setAttribute("aria-pressed", String(isSplit));
  splitBtn?.classList.toggle("btn-primary", isSplit);
  splitBtn?.classList.toggle("btn-neutral", !isSplit);

  if (studioState.sidePaneMode === "none") {
    pane.classList.add("hidden");
    pane.classList.remove("flex");
    return;
  }

  pane.classList.remove("hidden");
  pane.classList.add("flex");

  if (studioState.sidePaneMode === "markdown") {
    titleEl.textContent = `Markdown Preview — ${studioState.activeFilePath ?? "Untitled"}`;
    bodyEl.innerHTML = renderMarkdownToHtml(textarea?.value ?? "");
  } else if (studioState.sidePaneMode === "split") {
    titleEl.textContent = `Split Reference — ${studioState.splitPinnedPath ?? ""}`;
    const highlighted = highlightCode(studioState.splitPinnedContent, studioState.splitPinnedPath);
    bodyEl.innerHTML = `<pre class="font-mono text-[12px] leading-5 whitespace-pre overflow-x-auto text-slate-100">${highlighted}</pre>`;
  }
}

export function updateCursorStatus(): void {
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

export function activateEditorTab(relPath: string | null, skipTreeRender = false): void {
  const textarea = document.getElementById("editor-textarea");
  const pathLabel = document.getElementById("editor-file-path");

  studioState.activeFilePath = relPath;

  if (!relPath || !studioState.openTabs.has(relPath)) {
    if (textarea instanceof HTMLTextAreaElement) {
      textarea.value = "";
      textarea.disabled = true;
      textarea.readOnly = false;
    }
    if (pathLabel) pathLabel.textContent = "Select a file from Explorer to start editing";
    setEditorToolbarEnabled(false);
    syncEditorVisuals();
    updateChatContextStrip();
    if (!skipTreeRender) {
      void renderFileTree();
    }
    return;
  }

  const tab = studioState.openTabs.get(relPath)!;
  if (textarea instanceof HTMLTextAreaElement) {
    textarea.disabled = false;
    textarea.readOnly = Boolean(tab.readOnly);
    textarea.value = tab.content;
  }
  if (pathLabel) pathLabel.textContent = tab.readOnly ? `${relPath} (Read-only)` : relPath;
  setEditorToolbarEnabled(true, Boolean(tab.readOnly));
  syncEditorVisuals();
  updateChatContextStrip();
  switchTab("editor");
  if (!skipTreeRender) {
    void renderFileTree();
  }
}

export async function openFileInEditor(relPath: string, forceReload = false): Promise<void> {
  if (!forceReload && studioState.openTabs.has(relPath)) {
    activateEditorTab(relPath);
    return;
  }

  try {
    const content = await invoke<string>("workspace_read_file", { relPath });
    studioState.openTabs.set(relPath, {
      path: relPath,
      content,
      savedContent: content,
    });
    activateEditorTab(relPath);
  } catch (err) {
    showToast(String(err), true);
  }
}

export function openReadOnlyBufferInEditor(tabKey: string, content: string): void {
  studioState.openTabs.set(tabKey, {
    path: tabKey,
    content,
    savedContent: content,
    readOnly: true,
  });
  activateEditorTab(tabKey);
}

export async function openFileAtLine(relPath: string, lineNumber: number): Promise<void> {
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

export async function closeEditorTab(relPath: string): Promise<void> {
  const tab = studioState.openTabs.get(relPath);
  if (!tab) return;

  if (tab.content !== tab.savedContent) {
    const ok = await openConfirmModal(
      "Close without saving?",
      `File '${relPath}' has unsaved changes. Close anyway?`,
      "Close Tab"
    );
    if (!ok) return;
  }

  studioState.openTabs.delete(relPath);
  if (studioState.activeFilePath === relPath) {
    const nextPath = Array.from(studioState.openTabs.keys()).pop() ?? null;
    activateEditorTab(nextPath);
  } else {
    renderEditorTabs();
  }
}

export async function saveActiveFile(): Promise<void> {
  const textarea = document.getElementById("editor-textarea");
  if (!studioState.activeFilePath || !(textarea instanceof HTMLTextAreaElement)) {
    showToast("Select a file in Workspace Explorer first", true);
    return;
  }
  const activeTab = studioState.openTabs.get(studioState.activeFilePath);
  if (activeTab?.readOnly) {
    showToast("Postman files are opened in read-only mode", true);
    return;
  }
  try {
    const bytes = await invoke<number>("workspace_write_file", {
      relPath: studioState.activeFilePath,
      content: textarea.value,
    });
    const tab = studioState.openTabs.get(studioState.activeFilePath);
    if (tab) {
      tab.content = textarea.value;
      tab.savedContent = textarea.value;
    }
    syncEditorVisuals();
    showToast(`Saved: ${studioState.activeFilePath} (${bytes} bytes)`);
    await refreshGitStatus();
  } catch (err) {
    showToast(String(err), true);
  }
}

const lastFileSignatures = new Map<string, string>();
let realtimeSyncInFlight = false;

export function resetEditorRealtimeState(): void {
  lastFileSignatures.clear();
}

export async function reloadOpenTabsFromDisk(): Promise<void> {
  const scrollEl = document.getElementById("editor-scroll");
  let anyChanged = false;
  for (const [path, tab] of studioState.openTabs.entries()) {
    // Only reload tabs without unsaved manual edits so we never clobber user work
    if (tab.readOnly || tab.content !== tab.savedContent) continue;
    try {
      const fresh = await invoke<string>("workspace_read_file", { relPath: path });
      if (fresh === tab.content) continue;
      tab.content = fresh;
      tab.savedContent = fresh;
      anyChanged = true;
      if (path === studioState.activeFilePath) {
        const textarea = document.getElementById("editor-textarea");
        if (textarea instanceof HTMLTextAreaElement) {
          const prevScrollTop = scrollEl?.scrollTop ?? 0;
          const prevStart = textarea.selectionStart;
          const prevEnd = textarea.selectionEnd;
          textarea.value = fresh;
          const maxLen = fresh.length;
          textarea.setSelectionRange(Math.min(prevStart, maxLen), Math.min(prevEnd, maxLen));
          if (scrollEl) scrollEl.scrollTop = prevScrollTop;
        }
      }
    } catch {
      // File may have been deleted or moved externally
    }
  }
  if (anyChanged) {
    syncEditorVisuals();
  }
}

async function pollRealtimeEditorFiles(): Promise<void> {
  if (realtimeSyncInFlight || document.hidden) return;
  const openPaths = Array.from(studioState.openTabs.entries())
    .filter(([, tab]) => !tab.readOnly)
    .map(([path]) => path);
  if (openPaths.length === 0) return;

  realtimeSyncInFlight = true;
  try {
    const entries = await invoke<[string, string][]>("workspace_files_signature", {
      relPaths: openPaths,
    });
    const openSet = new Set(openPaths);
    for (const key of Array.from(lastFileSignatures.keys())) {
      if (!openSet.has(key)) lastFileSignatures.delete(key);
    }

    let changedOnDisk = false;
    for (const [path, sig] of entries) {
      const prev = lastFileSignatures.get(path);
      lastFileSignatures.set(path, sig);
      if (prev !== undefined && prev !== sig) {
        changedOnDisk = true;
      }
    }
    if (changedOnDisk) {
      await reloadOpenTabsFromDisk();
      void refreshGitStatus();
    }
  } catch {
    // Ignore transient IPC errors during window switch/shutdown
  } finally {
    realtimeSyncInFlight = false;
  }
}

export function toggleWordWrap(): void {
  studioState.wordWrapEnabled = !studioState.wordWrapEnabled;
  const textarea = document.getElementById("editor-textarea");
  const highlight = document.getElementById("editor-highlight");
  const codeWrap = document.getElementById("editor-code-wrap");
  const btn = document.getElementById("editor-wrap-btn");

  if (codeWrap) {
    codeWrap.classList.toggle("min-w-0", studioState.wordWrapEnabled);
    codeWrap.classList.toggle("w-0", studioState.wordWrapEnabled);
  }
  if (textarea) {
    textarea.classList.toggle("whitespace-pre-wrap", studioState.wordWrapEnabled);
    textarea.classList.toggle("whitespace-pre", !studioState.wordWrapEnabled);
    textarea.classList.toggle("break-words", studioState.wordWrapEnabled);
  }
  if (highlight) {
    highlight.classList.toggle("whitespace-pre-wrap", studioState.wordWrapEnabled);
    highlight.classList.toggle("whitespace-pre", !studioState.wordWrapEnabled);
    highlight.classList.toggle("break-words", studioState.wordWrapEnabled);
  }
  if (btn) {
    btn.setAttribute("aria-pressed", String(studioState.wordWrapEnabled));
    btn.title = studioState.wordWrapEnabled ? "Word Wrap: On" : "Word Wrap: Off";
    btn.classList.toggle("btn-primary", studioState.wordWrapEnabled);
    btn.classList.toggle("btn-neutral", !studioState.wordWrapEnabled);
  }
}

// Find & Replace

export function openFindBar(): void {
  if (!studioState.activeFilePath) {
    showToast("Select a file first to search text", true);
    return;
  }
  const bar = document.getElementById("editor-find-bar");
  const input = document.getElementById("find-input") as HTMLInputElement | null;
  if (!bar || !input) return;
  bar.classList.remove("hidden");
  bar.classList.add("flex");
  const findBtn = document.getElementById("editor-find-btn");
  findBtn?.setAttribute("aria-pressed", "true");
  findBtn?.classList.add("btn-primary");
  findBtn?.classList.remove("btn-neutral");
  input.focus();
  input.select();
  recomputeFindMatches(false);
}

export function closeFindBar(): void {
  const bar = document.getElementById("editor-find-bar");
  if (!bar) return;
  bar.classList.add("hidden");
  bar.classList.remove("flex");
  const findBtn = document.getElementById("editor-find-btn");
  findBtn?.setAttribute("aria-pressed", "false");
  findBtn?.classList.remove("btn-primary");
  findBtn?.classList.add("btn-neutral");
  studioState.findMatches = [];
  studioState.findCurrentIdx = -1;
}

export function recomputeFindMatches(jumpToFirst = true): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const countEl = document.getElementById("find-count");
  if (!textarea || !findInput || !countEl) return;

  const query = findInput.value;
  studioState.findMatches = [];
  studioState.findCurrentIdx = -1;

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
    studioState.findMatches.push(idx);
    start = idx + Math.max(1, needle.length);
  }

  if (studioState.findMatches.length === 0) {
    countEl.textContent = "0/0";
    return;
  }

  if (jumpToFirst) {
    selectFindMatch(0, false);
  } else {
    countEl.textContent = `0/${studioState.findMatches.length}`;
  }
}

export function selectFindMatch(index: number, focusTextarea = true): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const countEl = document.getElementById("find-count");
  if (!textarea || !findInput || !countEl || studioState.findMatches.length === 0) return;

  const normalized =
    ((index % studioState.findMatches.length) + studioState.findMatches.length) %
    studioState.findMatches.length;
  studioState.findCurrentIdx = normalized;
  const start = studioState.findMatches[normalized];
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
  countEl.textContent = `${normalized + 1}/${studioState.findMatches.length}`;
}

function replaceCurrentMatch(): void {
  const textarea = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
  const findInput = document.getElementById("find-input") as HTMLInputElement | null;
  const replaceInput = document.getElementById("replace-input") as HTMLInputElement | null;
  if (!textarea || !findInput || !replaceInput || !findInput.value) return;

  if (studioState.findCurrentIdx === -1) {
    recomputeFindMatches(true);
    return;
  }

  const start = studioState.findMatches[studioState.findCurrentIdx];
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
    showToast("No matches found to replace");
    return;
  }
  textarea.value = textarea.value.replace(re, replaceInput.value);
  syncEditorVisuals();
  recomputeFindMatches(false);
  showToast(`Replaced ${count} match${count === 1 ? "" : "es"}`);
}

export function setupEditorEvents(): void {
  studioState.syncEditorVisualsFn = syncEditorVisuals;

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

    if (!studioState.activeFilePath || !textarea || !modal || !origEl || !resEl) {
      showToast("Select a file first for AI Refactor", true);
      return;
    }
    if (isActiveTabReadOnly()) {
      showToast("AI Refactor is disabled for read-only Postman files", true);
      return;
    }

    const hasSelection = textarea.selectionEnd > textarea.selectionStart;
    refactorSelectionStart = hasSelection ? textarea.selectionStart : 0;
    refactorSelectionEnd = hasSelection ? textarea.selectionEnd : textarea.value.length;
    const sourceCode = textarea.value.slice(refactorSelectionStart, refactorSelectionEnd);

    if (!sourceCode.trim()) {
      showToast("File or code selection is empty", true);
      return;
    }

    refactorGeneratedCode = "";
    if (scopeLabel) {
      scopeLabel.textContent = hasSelection
        ? `${studioState.activeFilePath} (selection: ${sourceCode.length} chars)`
        : `${studioState.activeFilePath} (entire file)`;
    }
    origEl.textContent = sourceCode;
    resEl.textContent = "Enter instructions and click Generate";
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

    if (!studioState.activeFilePath || !instInput || !origEl || !resEl) return;
    const instruction = instInput.value.trim();
    if (!instruction) {
      showToast("Enter refactor instructions", true);
      return;
    }

    if (genBtn) {
      genBtn.disabled = true;
      genBtn.textContent = "Generating";
    }
    resEl.textContent = "Refactoring code";
    try {
      const result = await invoke<string>("studio_ai_refactor", {
        filePath: studioState.activeFilePath,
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
    showToast("AI Refactor applied to Editor (press Cmd/Ctrl+S to save)");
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
        const lang = detectLanguage(studioState.activeFilePath);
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
    if (!studioState.activeFilePath) {
      showToast("Select a Markdown (.md) file first to preview", true);
      return;
    }
    studioState.sidePaneMode = studioState.sidePaneMode === "markdown" ? "none" : "markdown";
    renderEditorSidePane();
  });
  document.getElementById("editor-split-btn")?.addEventListener("click", () => {
    const ta = document.getElementById("editor-textarea") as HTMLTextAreaElement | null;
    if (!studioState.activeFilePath || !ta) {
      showToast("Select a file first to open in Split View", true);
      return;
    }
    if (
      studioState.sidePaneMode === "split" &&
      studioState.splitPinnedPath === studioState.activeFilePath
    ) {
      studioState.sidePaneMode = "none";
      studioState.splitPinnedPath = null;
    } else {
      studioState.sidePaneMode = "split";
      studioState.splitPinnedPath = studioState.activeFilePath;
      studioState.splitPinnedContent = ta.value;
      showToast(
        `Pinned in Split View: ${studioState.activeFilePath} (open another file in Explorer to compare)`
      );
    }
    renderEditorSidePane();
  });
  document.getElementById("editor-side-close-btn")?.addEventListener("click", () => {
    studioState.sidePaneMode = "none";
    renderEditorSidePane();
  });
  document.getElementById("editor-save-btn")?.addEventListener("click", () => {
    void saveActiveFile();
  });
  document.getElementById("editor-diff-btn")?.addEventListener("click", () => {
    void loadGitDiff(studioState.activeFilePath ?? undefined);
  });
  // Real-time file sync: watch open tabs every 1s and refresh workspace on window focus
  window.setInterval(() => {
    void pollRealtimeEditorFiles();
  }, 1000);
  window.addEventListener("focus", () => {
    void pollRealtimeEditorFiles();
    void refreshWorkspace();
  });
  document.getElementById("editor-rename-btn")?.addEventListener("click", async () => {
    if (!studioState.activeFilePath) {
      showToast("Select a file first to rename", true);
      return;
    }
    if (isActiveTabReadOnly()) {
      showToast("Postman files are read-only and cannot be renamed", true);
      return;
    }
    const oldPath = studioState.activeFilePath;
    const newPath = await openPromptModal(
      "Rename / Move File",
      `Enter new path for '${oldPath}':`,
      oldPath,
      "Rename"
    );
    if (!newPath || newPath === oldPath) return;
    try {
      await invoke("workspace_rename_entry", { oldRelPath: oldPath, newRelPath: newPath });
      const oldTab = studioState.openTabs.get(oldPath);
      studioState.openTabs.delete(oldPath);
      if (oldTab) {
        studioState.openTabs.set(newPath, { ...oldTab, path: newPath });
      }
      activateEditorTab(newPath);
      await refreshWorkspace();
      showToast(`Renamed to: ${newPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });
  document.getElementById("editor-ask-ai-btn")?.addEventListener("click", () => {
    if (isActiveTabReadOnly()) {
      showToast("Use Attach to AI Chat in the Postman panel so sensitive values stay redacted", true);
      return;
    }
    switchTab("chat");
    const chatInput = document.getElementById("chat-input") as HTMLInputElement | null;
    if (chatInput) {
      if (studioState.activeFilePath) {
        chatInput.value = `Explain and review ${studioState.activeFilePath} for potential bugs or improvements.`;
      }
      chatInput.focus();
    }
  });
  document.getElementById("editor-delete-btn")?.addEventListener("click", async () => {
    if (!studioState.activeFilePath) {
      showToast("Select a file first to delete", true);
      return;
    }
    if (isActiveTabReadOnly()) {
      showToast("Postman files are read-only and cannot be deleted", true);
      return;
    }
    const target = studioState.activeFilePath;
    const ok = await openConfirmModal(
      "Delete File",
      `Permanently delete '${target}' from workspace?`,
      "Delete Permanently"
    );
    if (!ok) return;
    try {
      await invoke("workspace_delete_entry", { relPath: target });
      studioState.openTabs.delete(target);
      const nextPath = Array.from(studioState.openTabs.keys()).pop() ?? null;
      activateEditorTab(nextPath);
      await refreshWorkspace();
      showToast(`Deleted: ${target}`);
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
      selectFindMatch(
        e.shiftKey ? studioState.findCurrentIdx - 1 : studioState.findCurrentIdx + 1
      );
    } else if (e.key === "Escape") {
      closeFindBar();
    }
  });
  document.getElementById("find-prev-btn")?.addEventListener("click", () => {
    selectFindMatch(studioState.findCurrentIdx - 1);
  });
  document.getElementById("find-next-btn")?.addEventListener("click", () => {
    selectFindMatch(studioState.findCurrentIdx + 1);
  });
  document.getElementById("replace-one-btn")?.addEventListener("click", replaceCurrentMatch);
  document.getElementById("replace-all-btn")?.addEventListener("click", replaceAllMatches);
  document.getElementById("find-close-btn")?.addEventListener("click", closeFindBar);
}

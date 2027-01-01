import { invoke } from "@tauri-apps/api/core";
import { renderMarkdownToHtml } from "../markdownPreview";
import { WikiPageContent, WikiPageSummary } from "../types";
import { openFileInEditor } from "./editor";
import { openPromptModal } from "./modals";
import { escapeHtml, showToast, switchTab, triggerChatPromptImmediately } from "./state";

let wikiPages: WikiPageSummary[] = [];
let activePage: WikiPageContent | null = null;
let filterText = "";
let editMode = false;

function slugifyWikiTarget(raw: string): string {
  return raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

function renderMarkdownWithWikilinks(markdown: string): string {
  const baseHtml = renderMarkdownToHtml(markdown);
  return baseHtml.replace(/\[\[([^\[\]]+)\]\]/g, (_match, rawTarget: string) => {
    const label = rawTarget.trim();
    if (!label) return "";
    return `<button type="button" data-wikilink="${escapeHtml(label)}" class="wiki-link-btn inline rounded border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[11px] text-[#ededed] transition-colors duration-150 hover:border-white/25 hover:bg-[#232325]">${escapeHtml(label)}</button>`;
  });
}

async function openWikiLink(target: string): Promise<void> {
  const norm = target.trim().toLowerCase();
  const slug = slugifyWikiTarget(target);
  const found = wikiPages.find((p) => {
    const stem = p.relPath.split("/").pop()?.replace(/\.md$/i, "").toLowerCase() || "";
    return (
      p.title.toLowerCase() === norm ||
      p.relPath.toLowerCase() === norm ||
      stem === norm ||
      stem === slug
    );
  });
  if (found) {
    await selectWikiPage(found.relPath);
    return;
  }
  const newPath = `docs/${slug || "new-page"}.md`;
  try {
    const created = await invoke<WikiPageContent>("wiki_save_page", {
      relPath: newPath,
      content: `# ${target.trim()}\n\n`,
    });
    await loadWikiPages(created.relPath);
    editMode = true;
    renderWikiContent();
    showToast(`Created ${created.relPath}`);
  } catch (err) {
    showToast(String(err), true);
  }
}

function renderWikiTree(): void {
  const listEl = document.getElementById("wiki-page-list");
  const countEl = document.getElementById("wiki-page-count");
  if (countEl) {
    countEl.textContent = `${wikiPages.length} ${wikiPages.length === 1 ? "page" : "pages"}`;
  }
  if (!listEl) return;

  const q = filterText.toLowerCase();
  const filtered = wikiPages.filter(
    (p) =>
      !q ||
      p.title.toLowerCase().includes(q) ||
      p.relPath.toLowerCase().includes(q) ||
      p.folder.toLowerCase().includes(q)
  );

  if (filtered.length === 0) {
    listEl.innerHTML = `<div class="px-2 py-4 text-[11px] text-[#85858b]">No wiki pages found. Click "New Page" to create one in docs/.</div>`;
    return;
  }

  const grouped = new Map<string, WikiPageSummary[]>();
  for (const page of filtered) {
    const list = grouped.get(page.folder) ?? [];
    list.push(page);
    grouped.set(page.folder, list);
  }

  listEl.innerHTML = "";
  for (const [folder, pages] of grouped.entries()) {
    const section = document.createElement("div");
    section.className = "space-y-0.5 pb-2";

    const heading = document.createElement("div");
    heading.className = "px-2 py-1 text-[10px] font-medium text-[#85858b]";
    heading.textContent = folder;
    section.appendChild(heading);

    for (const page of pages) {
      const isActive = activePage?.relPath === page.relPath;
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs transition-colors duration-150 ${
        isActive
          ? "bg-[#232325] text-[#ededed]"
          : "text-[#a1a1a6] hover:bg-[#232325] hover:text-[#ededed]"
      }`;
      btn.title = page.relPath;
      btn.innerHTML = `
        <svg class="h-3.5 w-3.5 shrink-0 text-[#85858b]" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/></svg>
        <span class="truncate">${escapeHtml(page.title)}</span>
      `;
      btn.addEventListener("click", () => {
        void selectWikiPage(page.relPath);
      });
      section.appendChild(btn);
    }

    listEl.appendChild(section);
  }
}

function renderWikiContent(): void {
  const titleEl = document.getElementById("wiki-active-title");
  const pathEl = document.getElementById("wiki-active-path");
  const previewEl = document.getElementById("wiki-preview-body");
  const editorWrap = document.getElementById("wiki-editor-wrap");
  const textarea = document.getElementById("wiki-editor-textarea") as HTMLTextAreaElement | null;
  const toggleBtn = document.getElementById("wiki-toggle-edit-btn");
  const openEditorBtn = document.getElementById("wiki-open-editor-btn") as HTMLButtonElement | null;
  const saveBtn = document.getElementById("wiki-save-btn");

  if (!activePage) {
    if (titleEl) titleEl.textContent = "Workspace Wiki";
    if (pathEl) pathEl.textContent = "Select a Markdown page from docs/ or create a new one";
    if (previewEl) {
      previewEl.classList.remove("hidden");
      previewEl.innerHTML = `<div class="text-xs text-[#85858b]">Select a page on the left to view rendered documentation, or click <strong class="text-[#ededed]">Generate with AI</strong> to draft docs from your codebase.</div>`;
    }
    editorWrap?.classList.add("hidden");
    saveBtn?.classList.add("hidden");
    if (toggleBtn) toggleBtn.classList.add("hidden");
    if (openEditorBtn) openEditorBtn.disabled = true;
    return;
  }

  if (titleEl) titleEl.textContent = activePage.title;
  if (pathEl) pathEl.textContent = activePage.relPath;
  if (openEditorBtn) openEditorBtn.disabled = false;
  if (toggleBtn) {
    toggleBtn.classList.remove("hidden");
    toggleBtn.textContent = editMode ? "Preview" : "Edit";
  }

  if (editMode) {
    previewEl?.classList.add("hidden");
    editorWrap?.classList.remove("hidden");
    saveBtn?.classList.remove("hidden");
    if (textarea) textarea.value = activePage.content;
  } else {
    editorWrap?.classList.add("hidden");
    saveBtn?.classList.add("hidden");
    if (previewEl) {
      previewEl.classList.remove("hidden");
      previewEl.innerHTML = renderMarkdownWithWikilinks(activePage.content);
      previewEl.querySelectorAll<HTMLButtonElement>(".wiki-link-btn").forEach((btn) => {
        btn.addEventListener("click", () => {
          const target = btn.dataset.wikilink;
          if (target) void openWikiLink(target);
        });
      });
    }
  }
}

export async function selectWikiPage(relPath: string): Promise<void> {
  try {
    activePage = await invoke<WikiPageContent>("wiki_read_page", { relPath });
    editMode = false;
    renderWikiTree();
    renderWikiContent();
  } catch (err) {
    showToast(String(err), true);
  }
}

export async function loadWikiPages(preferredRelPath?: string): Promise<void> {
  try {
    wikiPages = await invoke<WikiPageSummary[]>("wiki_list_pages");
    const targetPath =
      preferredRelPath ??
      (activePage && wikiPages.some((p) => p.relPath === activePage?.relPath)
        ? activePage.relPath
        : wikiPages[0]?.relPath);
    if (targetPath) {
      activePage = await invoke<WikiPageContent>("wiki_read_page", { relPath: targetPath });
    } else {
      activePage = null;
    }
    renderWikiTree();
    renderWikiContent();
  } catch {
    wikiPages = [];
    activePage = null;
    renderWikiTree();
    renderWikiContent();
  }
}

export function setupWikiEvents(): void {
  document.getElementById("wiki-filter-input")?.addEventListener("input", (event) => {
    filterText = ((event.target as HTMLInputElement).value || "").trim();
    renderWikiTree();
  });

  document.getElementById("wiki-new-btn")?.addEventListener("click", async () => {
    const name = await openPromptModal(
      "New Wiki Page",
      "Enter a page name or path (saved under docs/ by default):",
      "docs/architecture.md",
      "Create Page"
    );
    if (!name || !name.trim()) return;
    const cleanTitle = name
      .trim()
      .split("/")
      .pop()
      ?.replace(/\.md$/i, "")
      .replace(/[-_]+/g, " ") || "Untitled";
    try {
      const saved = await invoke<WikiPageContent>("wiki_save_page", {
        relPath: name.trim(),
        content: `# ${cleanTitle}\n\n`,
      });
      editMode = true;
      await loadWikiPages(saved.relPath);
      editMode = true;
      renderWikiContent();
      showToast(`Created ${saved.relPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("wiki-toggle-edit-btn")?.addEventListener("click", () => {
    if (!activePage) return;
    editMode = !editMode;
    renderWikiContent();
  });

  document.getElementById("wiki-save-btn")?.addEventListener("click", async () => {
    if (!activePage) return;
    const textarea = document.getElementById("wiki-editor-textarea") as HTMLTextAreaElement | null;
    const content = textarea?.value ?? activePage.content;
    try {
      activePage = await invoke<WikiPageContent>("wiki_save_page", {
        relPath: activePage.relPath,
        content,
      });
      editMode = false;
      await loadWikiPages(activePage.relPath);
      showToast(`Saved ${activePage.relPath}`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("wiki-open-editor-btn")?.addEventListener("click", () => {
    if (!activePage) return;
    switchTab("editor");
    void openFileInEditor(activePage.relPath);
  });

  document.getElementById("wiki-ai-generate-btn")?.addEventListener("click", () => {
    const targetHint = activePage
      ? `Update and improve the documentation in @${activePage.relPath} based on the current codebase structure and implementation.`
      : "Analyze the current workspace structure and draft a clear, concise architecture overview in Markdown suitable for docs/ARCHITECTURE_OVERVIEW.md (include [[wikilinks]] where helpful).";
    triggerChatPromptImmediately(targetHint);
  });
}

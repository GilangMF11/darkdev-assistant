import { invoke } from "@tauri-apps/api/core";
import { KanbanBoard, KanbanCard, KanbanColumnId, KanbanImportResult, KanbanPriority } from "../types";
import { openFileInEditor } from "./editor";
import { escapeHtml, showToast, switchTab, triggerChatPromptImmediately } from "./state";

const KANBAN_COLUMNS: { id: KanbanColumnId; label: string }[] = [
  { id: "backlog", label: "Backlog" },
  { id: "in_progress", label: "In Progress" },
  { id: "review", label: "Review" },
  { id: "done", label: "Done" },
];

const KANBAN_CARD_MIME = "application/x-darkdev-kanban-card";

let boardState: KanbanBoard = { cards: [] };
let searchQuery = "";
let draggingCardId: string | null = null;
let editingCardId: string | null = null;

function resolveDraggedCardId(event: DragEvent): string {
  const dt = event.dataTransfer;
  const candidates = [
    draggingCardId || "",
    dt?.getData(KANBAN_CARD_MIME) || "",
    dt?.getData("text/plain") || "",
  ];
  for (const id of candidates) {
    if (id && boardState.cards.some((c) => c.id === id)) return id;
  }
  return "";
}

function priorityDotClass(priority: KanbanPriority): string {
  if (priority === "high") return "bg-[#e5484d]";
  if (priority === "medium") return "bg-[#e5a93c]";
  return "bg-[#85858b]";
}

function priorityLabel(priority: KanbanPriority): string {
  if (priority === "high") return "High";
  if (priority === "low") return "Low";
  return "Medium";
}

function matchesSearch(card: KanbanCard, query: string): boolean {
  if (!query) return true;
  const q = query.toLowerCase();
  return (
    card.title.toLowerCase().includes(q) ||
    card.description.toLowerCase().includes(q) ||
    card.tags.some((t) => t.toLowerCase().includes(q)) ||
    (card.filePath ?? "").toLowerCase().includes(q)
  );
}

function openCardForm(card?: KanbanCard, defaultColumn: KanbanColumnId = "backlog"): void {
  const wrap = document.getElementById("kanban-form-wrap");
  const heading = document.getElementById("kanban-form-heading");
  const titleInput = document.getElementById("kanban-title-input") as HTMLInputElement | null;
  const descInput = document.getElementById("kanban-desc-input") as HTMLTextAreaElement | null;
  const colSel = document.getElementById("kanban-column-select") as HTMLSelectElement | null;
  const prioSel = document.getElementById("kanban-priority-select") as HTMLSelectElement | null;
  const tagsInput = document.getElementById("kanban-tags-input") as HTMLInputElement | null;
  const fileInput = document.getElementById("kanban-file-input") as HTMLInputElement | null;
  if (!wrap || !titleInput) return;

  editingCardId = card?.id ?? null;
  if (heading) heading.textContent = card ? "Edit Card" : "New Card";
  titleInput.value = card?.title ?? "";
  if (descInput) descInput.value = card?.description ?? "";
  if (colSel) colSel.value = card?.column ?? defaultColumn;
  if (prioSel) prioSel.value = card?.priority ?? "medium";
  if (tagsInput) tagsInput.value = card?.tags.join(", ") ?? "";
  if (fileInput) fileInput.value = card?.filePath ?? "";

  wrap.classList.remove("hidden");
  titleInput.focus();
}

function closeCardForm(): void {
  editingCardId = null;
  document.getElementById("kanban-form-wrap")?.classList.add("hidden");
}

function buildCardElement(card: KanbanCard): HTMLElement {
  const el = document.createElement("article");
  el.draggable = true;
  el.dataset.cardId = card.id;
  el.className =
    "kanban-card-draggable group space-y-2 rounded-lg border border-white/[0.08] bg-[#141415] p-2.5 transition-colors duration-150 hover:border-white/20 cursor-grab active:cursor-grabbing";

  el.addEventListener("dragstart", (event) => {
    draggingCardId = card.id;
    el.classList.add("opacity-50");
    event.dataTransfer?.setData(KANBAN_CARD_MIME, card.id);
    event.dataTransfer?.setData("text/plain", card.id);
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.dropEffect = "move";
    }
  });

  el.addEventListener("dragend", () => {
    draggingCardId = null;
    el.classList.remove("opacity-50");
    document.querySelectorAll(".kanban-drop-active").forEach((col) => {
      col.classList.remove("kanban-drop-active", "border-white/30");
    });
  });

  const topRow = document.createElement("div");
  topRow.className = "flex items-start justify-between gap-2";

  const titleWrap = document.createElement("div");
  titleWrap.className = "flex min-w-0 items-start gap-1.5";
  titleWrap.innerHTML = `
    <span class="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full ${priorityDotClass(card.priority)}" title="Priority: ${priorityLabel(card.priority)}"></span>
    <span class="text-xs font-medium leading-snug text-[#ededed] break-words">${escapeHtml(card.title)}</span>
  `;

  const controls = document.createElement("div");
  controls.className = "flex shrink-0 items-center gap-0.5 opacity-80 transition-opacity duration-150 group-hover:opacity-100";

  const askBtn = document.createElement("button");
  askBtn.type = "button";
  askBtn.title = "Send to AI Chat";
  askBtn.setAttribute("aria-label", "Send to AI Chat");
  askBtn.className =
    "flex h-6 items-center rounded-md px-1.5 text-[10px] font-medium text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
  askBtn.textContent = "AI";
  askBtn.addEventListener("click", (event) => {
    event.stopPropagation();
    const parts = [
      `Help me work on this Kanban task:`,
      `- Title: ${card.title}`,
      `- Status: ${card.column}`,
      `- Priority: ${card.priority}`,
    ];
    if (card.filePath) parts.push(`- File: @${card.filePath}`);
    if (card.description) parts.push(`\nDetails:\n${card.description}`);
    triggerChatPromptImmediately(parts.join("\n"));
  });

  const editBtn = document.createElement("button");
  editBtn.type = "button";
  editBtn.title = "Edit card";
  editBtn.setAttribute("aria-label", "Edit card");
  editBtn.className =
    "flex h-6 w-6 items-center justify-center rounded-md text-[#85858b] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
  editBtn.innerHTML = `<svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>`;
  editBtn.addEventListener("click", (event) => {
    event.stopPropagation();
    openCardForm(card);
  });

  const delBtn = document.createElement("button");
  delBtn.type = "button";
  delBtn.title = "Delete card";
  delBtn.setAttribute("aria-label", "Delete card");
  delBtn.className =
    "flex h-6 w-6 items-center justify-center rounded-md text-[#85858b] transition-colors duration-150 hover:bg-[#232325] hover:text-[#e5484d]";
  delBtn.innerHTML = `<svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18"/><path d="M8 6V4h8v2"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/></svg>`;
  delBtn.addEventListener("click", async (event) => {
    event.stopPropagation();
    try {
      boardState = await invoke<KanbanBoard>("kanban_delete_card", { id: card.id });
      renderKanbanBoard();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  controls.append(askBtn, editBtn, delBtn);
  topRow.append(titleWrap, controls);
  el.appendChild(topRow);

  if (card.description) {
    const desc = document.createElement("p");
    desc.className = "line-clamp-3 text-[11px] leading-relaxed text-[#a1a1a6]";
    desc.textContent = card.description;
    el.appendChild(desc);
  }

  if (card.filePath) {
    const fileBtn = document.createElement("button");
    fileBtn.type = "button";
    fileBtn.className =
      "flex max-w-full items-center gap-1 truncate rounded-md border border-white/[0.08] bg-[#0f0f10] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1a6] transition-colors duration-150 hover:border-white/20 hover:text-[#ededed]";
    fileBtn.title = `Open ${card.filePath} in Editor`;
    fileBtn.innerHTML = `<svg class="h-3 w-3 shrink-0 text-[#85858b]" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/></svg><span class="truncate">${escapeHtml(card.filePath)}</span>`;
    fileBtn.addEventListener("click", (event) => {
      event.stopPropagation();
      switchTab("editor");
      void openFileInEditor(card.filePath!);
    });
    el.appendChild(fileBtn);
  }

  if (card.tags.length > 0) {
    const tagRow = document.createElement("div");
    tagRow.className = "flex flex-wrap items-center gap-1";
    for (const tag of card.tags) {
      const chip = document.createElement("span");
      chip.className =
        "rounded-md border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[10px] text-[#a1a1a6]";
      chip.textContent = tag;
      tagRow.appendChild(chip);
    }
    el.appendChild(tagRow);
  }

  const statusRow = document.createElement("div");
  statusRow.className = "flex items-center gap-1.5";
  const statusLabel = document.createElement("span");
  statusLabel.className = "font-mono text-[10px] text-[#85858b]";
  statusLabel.textContent = "Status";
  const statusSel = document.createElement("select");
  statusSel.setAttribute("aria-label", "Change card status");
  statusSel.title = "Change status";
  statusSel.className =
    "h-6 flex-1 rounded-md border border-white/[0.08] bg-[#0f0f10] px-1.5 font-mono text-[10px] text-[#a1a1a6] outline-none focus:border-white/25";
  for (const col of KANBAN_COLUMNS) {
    const opt = document.createElement("option");
    opt.value = col.id;
    opt.textContent = col.label;
    opt.selected = col.id === card.column;
    statusSel.appendChild(opt);
  }
  statusSel.addEventListener("click", (event) => event.stopPropagation());
  statusSel.addEventListener("change", async (event) => {
    const targetCol = (event.target as HTMLSelectElement).value as KanbanColumnId;
    if (!targetCol || targetCol === card.column) return;
    try {
      boardState = await invoke<KanbanBoard>("kanban_move_card", { id: card.id, column: targetCol });
      renderKanbanBoard();
    } catch (err) {
      showToast(String(err), true);
    }
  });
  statusRow.append(statusLabel, statusSel);
  el.appendChild(statusRow);

  return el;
}

export function renderKanbanBoard(): void {
  const columnsHost = document.getElementById("kanban-columns");
  const countEl = document.getElementById("kanban-total-count");
  if (!columnsHost) return;

  const visibleCards = boardState.cards.filter((c) => matchesSearch(c, searchQuery));
  if (countEl) {
    const total = boardState.cards.length;
    countEl.textContent = `${total} ${total === 1 ? "card" : "cards"}`;
  }

  columnsHost.innerHTML = "";
  for (const col of KANBAN_COLUMNS) {
    const colCards = visibleCards.filter((c) => c.column === col.id);

    const colEl = document.createElement("div");
    colEl.className =
      "flex min-h-[260px] flex-col rounded-xl border border-white/[0.08] bg-[#19191b] transition-colors duration-150";
    colEl.dataset.columnId = col.id;

    colEl.addEventListener("dragover", (event) => {
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "move";
      colEl.classList.add("kanban-drop-active", "border-white/30");
    });

    colEl.addEventListener("dragleave", (event) => {
      if (!colEl.contains(event.relatedTarget as Node | null)) {
        colEl.classList.remove("kanban-drop-active", "border-white/30");
      }
    });

    colEl.addEventListener("drop", async (event) => {
      event.preventDefault();
      colEl.classList.remove("kanban-drop-active", "border-white/30");
      const id = resolveDraggedCardId(event);
      if (!id) return;
      const existing = boardState.cards.find((c) => c.id === id);
      if (!existing || existing.column === col.id) return;
      try {
        boardState = await invoke<KanbanBoard>("kanban_move_card", { id, column: col.id });
        renderKanbanBoard();
      } catch (err) {
        showToast(String(err), true);
      }
    });

    const header = document.createElement("div");
    header.className = "flex items-center justify-between gap-2 border-b border-white/[0.08] px-3 py-2";
    header.innerHTML = `
      <div class="flex items-center gap-2">
        <span class="text-xs font-medium text-[#ededed]">${col.label}</span>
        <span class="rounded-md border border-white/[0.08] bg-[#141415] px-1.5 py-0.5 font-mono text-[10px] tabular-nums text-[#85858b]">${colCards.length}</span>
      </div>
    `;

    const quickAddBtn = document.createElement("button");
    quickAddBtn.type = "button";
    quickAddBtn.title = `Add card to ${col.label}`;
    quickAddBtn.setAttribute("aria-label", `Add card to ${col.label}`);
    quickAddBtn.className =
      "flex h-6 w-6 items-center justify-center rounded-md text-[#85858b] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
    quickAddBtn.innerHTML = `<svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M12 5v14"/><path d="M5 12h14"/></svg>`;
    quickAddBtn.addEventListener("click", () => openCardForm(undefined, col.id));
    header.appendChild(quickAddBtn);
    colEl.appendChild(header);

    const list = document.createElement("div");
    list.className = "flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2";
    if (colCards.length === 0) {
      const empty = document.createElement("div");
      empty.className =
        "flex flex-1 items-center justify-center rounded-lg border border-dashed border-white/[0.06] px-2 py-6 text-center text-[11px] text-[#85858b]";
      empty.textContent = "Drop cards here";
      list.appendChild(empty);
    } else {
      for (const card of colCards) {
        list.appendChild(buildCardElement(card));
      }
    }

    colEl.appendChild(list);
    columnsHost.appendChild(colEl);
  }
}

export async function loadKanbanBoard(): Promise<void> {
  try {
    boardState = await invoke<KanbanBoard>("kanban_load");
    renderKanbanBoard();
  } catch {
    boardState = { cards: [] };
    renderKanbanBoard();
  }
}

export function setupKanbanEvents(): void {
  document.getElementById("kanban-new-btn")?.addEventListener("click", () => {
    openCardForm(undefined, "backlog");
  });

  document.getElementById("kanban-cancel-btn")?.addEventListener("click", () => {
    closeCardForm();
  });

  document.getElementById("kanban-filter-input")?.addEventListener("input", (event) => {
    searchQuery = ((event.target as HTMLInputElement).value || "").trim();
    renderKanbanBoard();
  });

  document.getElementById("kanban-import-squad-btn")?.addEventListener("click", async () => {
    try {
      const res = await invoke<KanbanImportResult>("kanban_import_squad_issues");
      boardState = res.board;
      renderKanbanBoard();
      showToast(
        res.importedCount > 0
          ? `Imported ${res.importedCount} open Squad ${res.importedCount === 1 ? "issue" : "issues"}.`
          : "No new open Squad issues to import."
      );
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("kanban-card-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const title = ((document.getElementById("kanban-title-input") as HTMLInputElement | null)?.value || "").trim();
    if (!title) {
      showToast("Card title is required.", true);
      return;
    }
    const description =
      (document.getElementById("kanban-desc-input") as HTMLTextAreaElement | null)?.value || "";
    const column =
      ((document.getElementById("kanban-column-select") as HTMLSelectElement | null)?.value as KanbanColumnId) ||
      "backlog";
    const priority =
      ((document.getElementById("kanban-priority-select") as HTMLSelectElement | null)?.value as KanbanPriority) ||
      "medium";
    const tagsRaw =
      (document.getElementById("kanban-tags-input") as HTMLInputElement | null)?.value || "";
    const tags = tagsRaw
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const filePath =
      ((document.getElementById("kanban-file-input") as HTMLInputElement | null)?.value || "").trim() ||
      null;

    try {
      boardState = await invoke<KanbanBoard>("kanban_upsert_card", {
        input: {
          id: editingCardId,
          title,
          description,
          column,
          priority,
          tags,
          filePath,
        },
      });
      closeCardForm();
      renderKanbanBoard();
    } catch (err) {
      showToast(String(err), true);
    }
  });
}

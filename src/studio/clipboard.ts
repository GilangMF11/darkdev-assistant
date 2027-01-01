import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ClipboardEntry, EVENT_CLIPBOARD_CHANGED } from "../types";
import { escapeHtml, showToast, studioState, triggerChatPromptImmediately } from "./state";

export function renderClipboardEntries(): void {
  const listEl = document.getElementById("clipboard-list");
  const countEl = document.getElementById("clipboard-count");
  const count = studioState.clipboardEntries.length;
  if (countEl) countEl.textContent = `${count} ${count === 1 ? "item" : "items"}`;
  if (!listEl) return;

  if (count === 0) {
    listEl.innerHTML = `<div class="text-[#85858b]">No clipboard history yet. Copy text, code snippets, or error messages — items will appear here (passwords, OTPs, and API keys are filtered automatically).</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const item of studioState.clipboardEntries) {
    const badgeCls =
      item.kind === "error"
        ? "border-[#e5484d]/35 bg-[#e5484d]/15 text-[#f2a2a5]"
        : item.kind === "code"
          ? "border-[#4cc38a]/35 bg-[#4cc38a]/15 text-[#7ad9ab]"
          : "border-white/[0.08] bg-[#232325] text-[#a1a1a6]";

    const kindLabel =
      item.kind === "error" ? "Error" : item.kind === "code" ? "Code" : "Text";

    const card = document.createElement("div");
    card.className = "space-y-1.5 rounded-lg border border-white/[0.08] bg-[#141415] p-2.5";

    const header = document.createElement("div");
    header.className = "flex flex-wrap items-center justify-between gap-2";
    header.innerHTML = `
      <div class="flex items-center gap-2">
        <span class="rounded-md border px-1.5 py-0.5 text-[10px] font-medium ${badgeCls}">${escapeHtml(kindLabel)}</span>
        <span class="text-[10px] tabular-nums text-[#85858b]">${escapeHtml(item.timestamp)}</span>
      </div>
    `;

    const actions = document.createElement("div");
    actions.className = "flex flex-wrap items-center gap-1";

    const explainBtn = document.createElement("button");
    explainBtn.type = "button";
    explainBtn.textContent = "Explain Error";
    explainBtn.className = "btn-accent rounded-md px-2 py-0.5 text-[10px] font-medium";
    explainBtn.addEventListener("click", () => {
      triggerChatPromptImmediately(
        `Please explain the root cause of the following error message or text clearly and concisely:\n\n\`\`\`\n${item.text}\n\`\`\``
      );
    });

    const fixBtn = document.createElement("button");
    fixBtn.type = "button";
    fixBtn.textContent = "Fix";
    fixBtn.className = "btn-primary rounded-md px-2 py-0.5 text-[10px] font-medium";
    fixBtn.addEventListener("click", () => {
      triggerChatPromptImmediately(
        `Please provide a concrete solution and fix steps for the following error or code snippet:\n\n\`\`\`\n${item.text}\n\`\`\``
      );
    });

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.textContent = "Copy";
    copyBtn.className = "btn-neutral rounded-md px-2 py-0.5 text-[10px] font-medium";
    copyBtn.addEventListener("click", async () => {
      try {
        await invoke("clipboard_copy", { text: item.text });
        showToast("Copied back to clipboard.");
      } catch (err) {
        showToast(String(err), true);
      }
    });

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.textContent = "Delete";
    delBtn.className = "btn-danger rounded-md px-2 py-0.5 text-[10px] font-medium";
    delBtn.addEventListener("click", async () => {
      studioState.clipboardEntries = await invoke<ClipboardEntry[]>("clipboard_delete", {
        id: item.id,
      });
      renderClipboardEntries();
    });

    actions.append(explainBtn, fixBtn, copyBtn, delBtn);
    header.appendChild(actions);
    card.appendChild(header);

    const pre = document.createElement("pre");
    pre.className =
      "max-h-28 overflow-auto whitespace-pre-wrap rounded-md border border-white/[0.06] bg-[#0f0f10] p-2 text-[11px] text-[#ededed]";
    pre.textContent = item.text;
    card.appendChild(pre);

    listEl.appendChild(card);
  }
}

export async function loadClipboardHistory(): Promise<void> {
  try {
    studioState.clipboardEntries = await invoke<ClipboardEntry[]>("clipboard_list");
    renderClipboardEntries();
  } catch {
    // ignore
  }
}

export async function setupClipboardEvents(): Promise<void> {
  await listen<ClipboardEntry>(EVENT_CLIPBOARD_CHANGED, (event) => {
    const entry = event.payload;
    studioState.clipboardEntries = [
      entry,
      ...studioState.clipboardEntries.filter((e) => e.id !== entry.id && e.text !== entry.text),
    ].slice(0, 30);
    renderClipboardEntries();
  });

  document.getElementById("clipboard-refresh-btn")?.addEventListener("click", () => {
    void loadClipboardHistory();
  });
  document.getElementById("clipboard-clear-btn")?.addEventListener("click", async () => {
    await invoke("clipboard_clear");
    studioState.clipboardEntries = [];
    renderClipboardEntries();
    showToast("Clipboard history cleared.");
  });
}

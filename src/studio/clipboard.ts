import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ClipboardEntry, EVENT_CLIPBOARD_CHANGED } from "../types";
import { escapeHtml, showToast, studioState, triggerChatPromptImmediately } from "./state";

export function renderClipboardEntries(): void {
  const listEl = document.getElementById("clipboard-list");
  const countEl = document.getElementById("clipboard-count");
  if (countEl) countEl.textContent = `${studioState.clipboardEntries.length} item`;
  if (!listEl) return;

  if (studioState.clipboardEntries.length === 0) {
    listEl.innerHTML = `<div class="text-slate-400">Belum ada riwayat clipboard. Salin teks, kode, atau pesan error — item akan tampil di sini (password/OTP/API key otomatis disaring).</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const item of studioState.clipboardEntries) {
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
      "max-h-28 overflow-auto whitespace-pre-wrap rounded bg-slate-950 p-2 text-[11px] text-slate-200";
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
    showToast("Riwayat clipboard dibersihkan.");
  });
}

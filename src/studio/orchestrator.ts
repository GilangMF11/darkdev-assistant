import { invoke } from "@tauri-apps/api/core";
import { renderMarkdownToHtml } from "../markdownPreview";
import { StudioWindowInfo, WorktreeInfo } from "../types";
import { escapeHtml, showToast, studioState } from "./state";

interface ParallelWorkerRun {
  id: string;
  title: string;
  prompt: string;
  status: "running" | "done" | "error";
  output: string;
  startedAt: string;
}

let worktrees: WorktreeInfo[] = [];
let workerRuns: ParallelWorkerRun[] = [];

function renderWorktrees(): void {
  const listEl = document.getElementById("orch-worktree-list");
  const countEl = document.getElementById("orch-worktree-count");
  if (countEl) {
    countEl.textContent = `${worktrees.length} ${worktrees.length === 1 ? "worktree" : "worktrees"}`;
  }
  if (!listEl) return;

  if (worktrees.length === 0) {
    listEl.innerHTML = `<div class="rounded-lg border border-white/[0.08] bg-[#141415] p-3 text-xs text-[#85858b]">No Git worktrees detected in this workspace.</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const wt of worktrees) {
    const row = document.createElement("div");
    row.className =
      "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-white/[0.08] bg-[#141415] px-3 py-2";

    const info = document.createElement("div");
    info.className = "min-w-0 flex-1 space-y-0.5";
    info.innerHTML = `
      <div class="flex items-center gap-2">
        <span class="truncate text-xs font-medium text-[#ededed]">${escapeHtml(wt.branch)}</span>
        ${wt.isMain ? `<span class="rounded-md border border-white/[0.08] bg-[#19191b] px-1.5 py-0.5 font-mono text-[10px] text-[#4cc38a]">Main</span>` : ""}
        <span class="font-mono text-[10px] tabular-nums text-[#85858b]">${escapeHtml(wt.head)}</span>
      </div>
      <div class="truncate font-mono text-[10px] text-[#85858b]" title="${escapeHtml(wt.path)}">${escapeHtml(wt.path)}</div>
    `;

    const actions = document.createElement("div");
    actions.className = "flex shrink-0 items-center gap-1.5";

    if (!wt.isMain) {
      const openBtn = document.createElement("button");
      openBtn.type = "button";
      openBtn.className = "btn-neutral h-7 rounded-lg px-2.5 text-[11px] font-medium";
      openBtn.textContent = "Open Window";
      openBtn.addEventListener("click", async () => {
        try {
          await invoke<StudioWindowInfo>("open_studio_window", {
            workspacePath: wt.path,
            forceNew: true,
          });
        } catch (err) {
          showToast(String(err), true);
        }
      });

      const rmBtn = document.createElement("button");
      rmBtn.type = "button";
      rmBtn.className = "btn-danger h-7 rounded-lg px-2 text-[11px] font-medium";
      rmBtn.textContent = "Remove";
      rmBtn.addEventListener("click", async () => {
        rmBtn.disabled = true;
        try {
          await invoke<string>("orchestrator_remove_worktree", { worktreePath: wt.path });
          showToast(`Removed worktree ${wt.branch}`);
          await loadOrchestratorData();
        } catch (err) {
          showToast(String(err), true);
          rmBtn.disabled = false;
        }
      });

      actions.append(openBtn, rmBtn);
    }

    row.append(info, actions);
    listEl.appendChild(row);
  }
}

function renderWorkerRuns(): void {
  const host = document.getElementById("orch-workers-grid");
  const activeCount = document.getElementById("orch-running-count");
  if (activeCount) {
    const running = workerRuns.filter((w) => w.status === "running").length;
    activeCount.textContent = `${running} running · ${workerRuns.length} total`;
  }
  if (!host) return;

  if (workerRuns.length === 0) {
    host.innerHTML = `<div class="col-span-full rounded-lg border border-dashed border-white/[0.08] bg-[#141415] p-5 text-center text-xs text-[#85858b]">Launch one or more parallel tasks above to run concurrent AI workers side by side.</div>`;
    return;
  }

  host.innerHTML = "";
  for (const run of workerRuns) {
    const card = document.createElement("div");
    card.className = "flex flex-col rounded-xl border border-white/[0.08] bg-[#141415] overflow-hidden";

    const dotCls =
      run.status === "running"
        ? "bg-[#e5a93c]"
        : run.status === "done"
          ? "bg-[#4cc38a]"
          : "bg-[#e5484d]";
    const statusLabel =
      run.status === "running" ? "Running" : run.status === "done" ? "Done" : "Error";

    const header = document.createElement("div");
    header.className = "flex items-center justify-between gap-2 border-b border-white/[0.08] px-3 py-2";
    header.innerHTML = `
      <div class="flex min-w-0 items-center gap-2">
        <span class="h-1.5 w-1.5 shrink-0 rounded-full ${dotCls}"></span>
        <span class="truncate text-xs font-medium text-[#ededed]">${escapeHtml(run.title)}</span>
      </div>
      <div class="flex shrink-0 items-center gap-2">
        <span class="font-mono text-[10px] tabular-nums text-[#85858b]">${statusLabel} · ${escapeHtml(run.startedAt)}</span>
      </div>
    `;

    const dismissBtn = document.createElement("button");
    dismissBtn.type = "button";
    dismissBtn.title = "Dismiss worker";
    dismissBtn.className = "text-[10px] text-[#85858b] hover:text-[#ededed]";
    dismissBtn.textContent = "×";
    dismissBtn.addEventListener("click", () => {
      workerRuns = workerRuns.filter((w) => w.id !== run.id);
      renderWorkerRuns();
    });
    header.lastElementChild?.appendChild(dismissBtn);

    const body = document.createElement("div");
    body.className = "max-h-64 overflow-y-auto bg-[#0f0f10] p-3 text-xs leading-relaxed text-[#ededed]";
    if (run.status === "running") {
      body.innerHTML = `<div class="text-[#85858b]">Working on: ${escapeHtml(run.prompt)}</div>`;
    } else if (run.status === "error") {
      body.innerHTML = `<div class="font-mono text-[11px] text-[#f2a2a5]">${escapeHtml(run.output)}</div>`;
    } else {
      body.innerHTML = renderMarkdownToHtml(run.output);
    }

    card.append(header, body);
    host.appendChild(card);
  }
}

function activeProviderValue(): string | null {
  const select = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
  const value = select?.value?.trim();
  return value || studioState.aiConfig?.llmProvider || null;
}

async function launchParallelWorker(title: string, prompt: string): Promise<void> {
  const id = `worker-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
  const startedAt = new Date().toLocaleTimeString("en-US", {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });

  const run: ParallelWorkerRun = {
    id,
    title: title || prompt.slice(0, 42),
    prompt,
    status: "running",
    output: "",
    startedAt,
  };
  workerRuns = [run, ...workerRuns].slice(0, 12);
  renderWorkerRuns();

  try {
    const reply = await invoke<string>("studio_ai_chat", {
      prompt,
      includeWorkspaceContext: true,
      activeFilePath: null,
      provider: activeProviderValue(),
    });
    run.status = "done";
    run.output = reply || "(Empty response)";
  } catch (err) {
    run.status = "error";
    run.output = String(err);
  }
  renderWorkerRuns();
}

export async function loadOrchestratorData(): Promise<void> {
  try {
    worktrees = await invoke<WorktreeInfo[]>("orchestrator_list_worktrees");
  } catch {
    worktrees = [];
  }
  renderWorktrees();
  renderWorkerRuns();
}

export function setupOrchestratorEvents(): void {
  document.getElementById("orch-refresh-btn")?.addEventListener("click", () => {
    void loadOrchestratorData();
  });

  document.getElementById("orch-worktree-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const input = document.getElementById("orch-worktree-name") as HTMLInputElement | null;
    const name = (input?.value || "").trim();
    if (!name) return;
    try {
      const created = await invoke<WorktreeInfo>("orchestrator_create_worktree", {
        taskName: name,
      });
      if (input) input.value = "";
      showToast(`Created worktree ${created.branch}`);
      await loadOrchestratorData();
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("orch-worker-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    const titleInput = document.getElementById("orch-worker-title") as HTMLInputElement | null;
    const promptInput = document.getElementById("orch-worker-prompt") as HTMLInputElement | null;
    const prompt = (promptInput?.value || "").trim();
    if (!prompt) {
      showToast("Enter a task prompt to launch a worker.", true);
      return;
    }
    const title = (titleInput?.value || "").trim();
    if (titleInput) titleInput.value = "";
    if (promptInput) promptInput.value = "";
    void launchParallelWorker(title, prompt);
  });
}

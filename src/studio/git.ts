import { invoke } from "@tauri-apps/api/core";
import { renderMarkdownToHtml } from "../markdownPreview";
import { GitBranchesInfo, GitFileStatus } from "../types";
import { openFileInEditor } from "./editor";
import { openConfirmModal } from "./modals";
import {
  escapeHtml,
  showToast,
  studioState,
  switchTab,
  triggerChatPromptImmediately,
} from "./state";
import { refreshWorkspace } from "./workspace";

export async function refreshGitStatus(): Promise<void> {
  const listEl = document.getElementById("git-status-list");
  const panelFilesEl = document.getElementById("git-panel-files");
  const branchSelect = document.getElementById("git-branch-select") as HTMLSelectElement | null;
  studioState.gitStatusMap.clear();
  try {
    const [items, branchInfo] = await Promise.all([
      invoke<GitFileStatus[]>("workspace_git_status"),
      invoke<GitBranchesInfo>("workspace_git_branches").catch(() => null),
    ]);
    items.forEach((item) => studioState.gitStatusMap.set(item.path, item.status));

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
                if (studioState.activeFilePath === item.path) {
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

export async function loadGitDiff(relPath?: string): Promise<void> {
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

export function setupGitEvents(): void {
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
  const gitReviewFixBtn = document.getElementById(
    "git-review-fix-agent-btn"
  ) as HTMLButtonElement | null;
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

  document.getElementById("view-all-diff-btn")?.addEventListener("click", () => {
    void loadGitDiff();
  });
  document.getElementById("diff-refresh-btn")?.addEventListener("click", () => {
    void loadGitDiff();
  });
}

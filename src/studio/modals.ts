import { escapeHtml, studioState } from "./state";

// Custom In-Page Modal (macOS WKWebView-safe replacement for prompt/confirm)

let activeModalCancel: (() => void) | null = null;

/** Dismisses any open approval/prompt/confirm modal (e.g. when Stop Squad is clicked). */
export function dismissActiveModal(): void {
  if (activeModalCancel) {
    activeModalCancel();
  }
}

export function restoreStudioViewportAfterModal(): void {
  window.scrollTo(0, 0);
  document.documentElement.scrollTop = 0;
  document.body.scrollTop = 0;
  const editorPanel = document.getElementById("panel-editor");
  const editorVisible = Boolean(editorPanel && !editorPanel.classList.contains("hidden"));
  if (editorVisible && studioState.activeFilePath) {
    const textarea = document.getElementById("editor-textarea");
    if (textarea instanceof HTMLTextAreaElement && !textarea.disabled) {
      textarea.focus({ preventScroll: true });
    }
    studioState.syncEditorVisualsFn?.();
  }
}

export function openPromptModal(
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

function renderApprovalDiffHtml(text: string): string {
  return text
    .split("\n")
    .map((line) => {
      const safe = escapeHtml(line || " ");
      if (line.startsWith("+ ")) {
        return `<div class="bg-emerald-500/15 px-1.5 text-emerald-200">${safe}</div>`;
      }
      if (line.startsWith("- ")) {
        return `<div class="bg-rose-500/15 px-1.5 text-rose-200">${safe}</div>`;
      }
      if (line.startsWith("@@ ")) {
        return `<div class="px-1.5 font-semibold text-cyan-300">${safe}</div>`;
      }
      if (line.startsWith("... (")) {
        return `<div class="px-1.5 italic text-slate-400">${safe}</div>`;
      }
      return `<div class="px-1.5 text-slate-300">${safe}</div>`;
    })
    .join("");
}

export interface ApprovalModalOptions {
  summary?: string;
  isDiff?: boolean;
  isHighRisk?: boolean;
  timeoutSecs?: number;
}

export function openApprovalModal(
  title: string,
  detail: string,
  opts: ApprovalModalOptions = {}
): Promise<{ approved: boolean; allowAllSession: boolean }> {
  if (activeModalCancel) {
    activeModalCancel();
  }

  const { summary = "", isDiff = false, isHighRisk = false, timeoutSecs = 120 } = opts;

  return new Promise((resolve) => {
    const modal = document.getElementById("studio-modal");
    const form = document.getElementById("studio-modal-form");
    const titleEl = document.getElementById("studio-modal-title");
    const metaEl = document.getElementById("studio-modal-meta");
    const subtitleEl = document.getElementById("studio-modal-subtitle");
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
    if (subtitleEl) {
      subtitleEl.textContent = summary;
      subtitleEl.classList.toggle("hidden", !summary);
    }
    if (isHighRisk) {
      form.classList.remove("border-cyan-500/40");
      form.classList.add("border-amber-500/60");
      titleEl.classList.remove("text-cyan-200");
      titleEl.classList.add("text-amber-300");
    }
    if (isDiff) {
      descEl.innerHTML = renderApprovalDiffHtml(detail);
      form.classList.remove("max-w-md");
      form.classList.add("max-w-2xl");
      descEl.classList.remove("max-h-60");
      descEl.classList.add("max-h-96");
    } else {
      descEl.textContent = detail;
    }
    inputEl.classList.add("hidden");
    const prevCancelText = cancelBtn.textContent ?? "Batal";
    cancelBtn.textContent = "Tolak";
    okBtn.textContent = "Izinkan";
    allowAllBtn?.classList.remove("hidden");
    modal.style.display = "flex";

    // ponytail: simple 1s countdown synced with Rust APPROVAL_TIMEOUT_SECS so modal never lingers stale
    let remaining = timeoutSecs;
    let countdownTimer: number | null = null;
    if (metaEl && timeoutSecs > 0) {
      metaEl.textContent = `${remaining}s`;
      metaEl.classList.remove("hidden");
      countdownTimer = window.setInterval(() => {
        remaining -= 1;
        if (remaining <= 0) {
          cleanup({ approved: false, allowAllSession: false });
          return;
        }
        metaEl.textContent = `${remaining}s`;
      }, 1000);
    }

    let closed = false;
    const cleanup = (result: { approved: boolean; allowAllSession: boolean }) => {
      if (closed) return;
      closed = true;
      if (countdownTimer !== null) window.clearInterval(countdownTimer);
      activeModalCancel = null;
      modal.style.display = "none";
      cancelBtn.textContent = prevCancelText;
      allowAllBtn?.classList.add("hidden");
      metaEl?.classList.add("hidden");
      subtitleEl?.classList.add("hidden");
      if (isHighRisk) {
        form.classList.remove("border-amber-500/60");
        form.classList.add("border-cyan-500/40");
        titleEl.classList.remove("text-amber-300");
        titleEl.classList.add("text-cyan-200");
      }
      if (isDiff) {
        form.classList.remove("max-w-2xl");
        form.classList.add("max-w-md");
        descEl.classList.remove("max-h-96");
        descEl.classList.add("max-h-60");
      }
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
    // Focus cancel by default so an accidental Enter while typing never approves mutating tools
    cancelBtn.focus({ preventScroll: true });
  });
}

export function openConfirmModal(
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

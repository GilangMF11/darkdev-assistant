import { studioState } from "./state";

// Custom In-Page Modal (macOS WKWebView-safe replacement for prompt/confirm)

let activeModalCancel: (() => void) | null = null;

export function restoreStudioViewportAfterModal(): void {
  window.scrollTo(0, 0);
  document.documentElement.scrollTop = 0;
  document.body.scrollTop = 0;
  if (studioState.activeFilePath) {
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

export function openApprovalModal(
  title: string,
  desc: string
): Promise<{ approved: boolean; allowAllSession: boolean }> {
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
    const allowAllBtn = document.getElementById("studio-modal-allow-all");
    const okBtn = document.getElementById("studio-modal-ok");

    if (!modal || !form || !titleEl || !descEl || !inputEl || !cancelBtn || !okBtn) {
      resolve({ approved: false, allowAllSession: false });
      return;
    }

    titleEl.textContent = title;
    descEl.textContent = desc;
    inputEl.classList.add("hidden");
    okBtn.textContent = "Izinkan";
    allowAllBtn?.classList.remove("hidden");
    modal.style.display = "flex";

    let closed = false;
    const cleanup = (result: { approved: boolean; allowAllSession: boolean }) => {
      if (closed) return;
      closed = true;
      activeModalCancel = null;
      modal.style.display = "none";
      allowAllBtn?.classList.add("hidden");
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
    okBtn.focus({ preventScroll: true });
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

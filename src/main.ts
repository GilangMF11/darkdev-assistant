import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { attachPetPhysics, isOpaquePixel } from "./petPhysics";
import { LOGICAL_SIZE, SpriteAnimator } from "./spriteAnimator";
import {
  EVENT_ACTIVITY_CHANGED,
  EVENT_AGENT_APPROVAL,
  EVENT_AGENT_RESULT,
  EVENT_ATTENTION,
  EVENT_AUDIO_AMPLITUDE,
  EVENT_CHAT_RESPONSE,
  EVENT_FACING_CHANGED,
  EVENT_FOCUS_STATUS,
  EVENT_OPEN_SETTINGS,
  EVENT_SETTINGS_CHANGED,
  EVENT_STATE_CHANGED,
  EVENT_TOGGLE_PROMPT,
  type ActivityChangedPayload,
  type AgentResultPayload,
  type AiConfig,
  type ApprovalRequestPayload,
  type AttentionPayload,
  type AudioAmplitudePayload,
  type ChatResponsePayload,
  type FacingDirection,
  type FocusConfig,
  type FocusStatus,
  type PetSettings,
  type PetState,
  type StateChangedPayload,
} from "./types";

let currentState: PetState = "idle";
let currentSettings: PetSettings = {
  autonomousMovement: false,
  silentMode: false,
  windowTitleContext: false,
  deepAppContext: false,
  screenVisionEnabled: false,
  agentMode: false,
  proactiveReactions: true,
  studioTheme: "cyber-cyan",
  petSkin: "classic",
  petAccessory: "none",
};
let facing: FacingDirection = "right";
let audioAmplitude = 0;
let elapsed = 0;

let isContextMenuOpen = false;
let isPromptOpen = false;
let isSettingsOpen = false;
let isFocusOpen = false;
let isApprovalOpen = false;
let isActivityOpen = false;
let isBubbleOpen = false;
let bubbleTimeoutId: number | null = null;

function syncUiInteractive(): void {
  const interactive =
    isContextMenuOpen ||
    isPromptOpen ||
    isSettingsOpen ||
    isFocusOpen ||
    isApprovalOpen ||
    isActivityOpen ||
    isBubbleOpen;
  void invoke("set_ui_interactive", { interactive });
}

function setupCanvas(
  canvas: HTMLCanvasElement,
): CanvasRenderingContext2D | null {
  const dpr = window.devicePixelRatio || 1;
  canvas.width = LOGICAL_SIZE * dpr;
  canvas.height = LOGICAL_SIZE * dpr;
  canvas.style.width = `${LOGICAL_SIZE}px`;
  canvas.style.height = `${LOGICAL_SIZE}px`;

  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return ctx;
}

type BubbleTone = "info" | "success" | "warning" | "error";

const BUBBLE_TONES: Record<
  BubbleTone,
  { border: string; text: string; shadow: string }
> = {
  info: {
    border: "border-cyan-400/60",
    text: "text-cyan-50",
    shadow: "shadow-cyan-500/20",
  },
  success: {
    border: "border-emerald-400/60",
    text: "text-emerald-50",
    shadow: "shadow-emerald-500/25",
  },
  warning: {
    border: "border-amber-400/70",
    text: "text-amber-100",
    shadow: "shadow-amber-500/25",
  },
  error: {
    border: "border-rose-400/60",
    text: "text-rose-50",
    shadow: "shadow-rose-500/25",
  },
};

const ALL_TONE_BORDERS = Object.values(BUBBLE_TONES).map((tone) => tone.border);
const ALL_TONE_TEXT = Object.values(BUBBLE_TONES).map((tone) => tone.text);
const ALL_TONE_SHADOWS = Object.values(BUBBLE_TONES).map((tone) => tone.shadow);

function setupSpeechBubble(): {
  showBubble: (text: string, durationMs: number, tone?: BubbleTone) => void;
  hideBubble: () => void;
} {
  const bubble = document.getElementById("speech-bubble");
  const bubbleText = document.getElementById("speech-bubble-text");
  const bubbleArrow = document.getElementById("speech-bubble-arrow");

  const applyTone = (tone: BubbleTone) => {
    const styles = BUBBLE_TONES[tone];
    bubble?.classList.remove(...ALL_TONE_BORDERS, ...ALL_TONE_SHADOWS);
    bubble?.classList.add(styles.border, styles.shadow);
    bubbleText?.classList.remove(...ALL_TONE_TEXT);
    bubbleText?.classList.add(styles.text);
    bubbleArrow?.classList.remove(...ALL_TONE_BORDERS);
    bubbleArrow?.classList.add(styles.border);
  };

  const hideBubble = () => {
    if (bubbleTimeoutId !== null) {
      window.clearTimeout(bubbleTimeoutId);
      bubbleTimeoutId = null;
    }
    bubble?.classList.add("hidden");
    if (isBubbleOpen) {
      isBubbleOpen = false;
      syncUiInteractive();
    }
  };

  const showBubble = (text: string, durationMs: number, tone: BubbleTone = "info") => {
    if (!bubble || !bubbleText) return;
    const trimmed = text.trim();
    if (!trimmed) return;

    bubbleText.textContent = trimmed;
    applyTone(tone);
    bubble.classList.remove("hidden");
    if (!isBubbleOpen) {
      isBubbleOpen = true;
      syncUiInteractive();
    }

    if (bubbleTimeoutId !== null) {
      window.clearTimeout(bubbleTimeoutId);
    }
    bubbleTimeoutId = window.setTimeout(hideBubble, Math.max(1500, durationMs));
  };

  bubble?.addEventListener("click", hideBubble);
  return { showBubble, hideBubble };
}

function setupActivityIndicator(): {
  showActivity: (text: string) => void;
  hideActivity: () => void;
} {
  const pill = document.getElementById("activity-pill");
  const textEl = document.getElementById("activity-text");
  let timeoutId: number | null = null;

  const hideActivity = () => {
    if (timeoutId !== null) {
      window.clearTimeout(timeoutId);
      timeoutId = null;
    }
    pill?.classList.add("hidden");
    if (isActivityOpen) {
      isActivityOpen = false;
      syncUiInteractive();
    }
  };

  const showActivity = (text: string) => {
    if (!pill || !textEl) return;
    const trimmed = text.trim();
    if (!trimmed) return;

    textEl.textContent = trimmed;
    pill.classList.remove("hidden");
    if (!isActivityOpen) {
      isActivityOpen = true;
      syncUiInteractive();
    }

    if (timeoutId !== null) {
      window.clearTimeout(timeoutId);
    }
    timeoutId = window.setTimeout(hideActivity, 15_000);
  };

  return { showActivity, hideActivity };
}

function setupQuickPrompt(): {
  openPrompt: () => void;
  closePrompt: () => void;
  togglePrompt: () => void;
} {
  const form = document.getElementById("quick-prompt-form");
  const input = document.getElementById("quick-prompt-input");
  const pttBtn = document.getElementById("ptt-voice-btn");
  let isRecording = false;

  const setRecordingVisual = (recording: boolean) => {
    isRecording = recording;
    if (!pttBtn) return;
    pttBtn.textContent = recording ? "Rec..." : "Mic";
    pttBtn.classList.toggle("bg-rose-500/35", recording);
    pttBtn.classList.toggle("text-rose-200", recording);
    pttBtn.classList.toggle("border-rose-400/70", recording);
  };

  if (pttBtn) {
    pttBtn.addEventListener("pointerdown", async (event) => {
      event.preventDefault();
      if (isRecording) return;
      try {
        await invoke("start_voice_capture");
        setRecordingVisual(true);
      } catch (err) {
        console.error("Gagal memulai rekaman mic:", err);
      }
    });

    const stopPtt = async () => {
      if (!isRecording) return;
      setRecordingVisual(false);
      try {
        await invoke<string>("stop_voice_capture");
        closePrompt();
      } catch (err) {
        console.warn("STT status:", err);
      }
    };

    pttBtn.addEventListener("pointerup", () => {
      void stopPtt();
    });
    pttBtn.addEventListener("pointercancel", () => {
      void stopPtt();
    });
  }

  const closePrompt = () => {
    if (!isPromptOpen) return;
    isPromptOpen = false;
    form?.classList.add("hidden");
    syncUiInteractive();
  };

  const openPrompt = () => {
    if (!form) return;
    isPromptOpen = true;
    form.classList.remove("hidden");
    syncUiInteractive();
    if (input instanceof HTMLInputElement) {
      input.focus();
      input.select();
    }
  };

  const togglePrompt = () => {
    if (isPromptOpen) {
      closePrompt();
    } else {
      openPrompt();
    }
  };

  form?.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!(input instanceof HTMLInputElement)) return;
    const text = input.value.trim();
    if (!text) {
      closePrompt();
      return;
    }

    input.value = "";
    closePrompt();

    try {
      await invoke("send_user_prompt", { text });
    } catch (err) {
      console.error("Gagal mengirim prompt:", err);
    }
  });

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && isPromptOpen) {
      closePrompt();
    }
  });

  return { openPrompt, closePrompt, togglePrompt };
}

function setupSettingsPanel(): {
  openSettings: () => Promise<void>;
  closeSettings: () => void;
} {
  const panel = document.getElementById("settings-panel");
  const modelInput = document.getElementById("setting-gemini-model");
  const geminiKeyInput = document.getElementById("setting-gemini-key");
  const openaiKeyInput = document.getElementById("setting-openai-key");
  const voiceInput = document.getElementById("setting-tts-voice");
  const closeBtn = document.getElementById("settings-close-btn");
  const cancelBtn = document.getElementById("settings-cancel-btn");
  const toggleVisibilityBtn = document.getElementById("toggle-key-visibility");
  const windowTitleToggle = document.getElementById("setting-window-title-context");
  const deepAppToggle = document.getElementById("setting-deep-app-context");
  const screenVisionToggle = document.getElementById("setting-screen-vision");
  const agentModeToggle = document.getElementById("setting-agent-mode");
  const workspaceRootInput = document.getElementById("setting-workspace-root");
  const accessibilityStatusText = document.getElementById("accessibility-status-text");
  const openAccessibilityBtn = document.getElementById("open-accessibility-btn");
  const screenRecordingStatusText = document.getElementById("screen-recording-status-text");
  const openScreenRecordingBtn = document.getElementById("open-screen-recording-btn");

  const refreshPermissionStatus = async () => {
    try {
      const [axTrusted, screenGranted] = await Promise.all([
        invoke<boolean>("get_accessibility_permission"),
        invoke<boolean>("get_screen_recording_permission"),
      ]);
      if (accessibilityStatusText) {
        accessibilityStatusText.textContent = axTrusted
          ? "Izin Accessibility: Aktif"
          : "Perlu izin Accessibility (fallback ke Level 1)";
      }
      if (openAccessibilityBtn) {
        openAccessibilityBtn.classList.toggle("hidden", axTrusted);
      }
      if (screenRecordingStatusText) {
        screenRecordingStatusText.textContent = screenGranted
          ? "Izin Screen Recording: Aktif"
          : "Perlu izin Screen Recording";
      }
      if (openScreenRecordingBtn) {
        openScreenRecordingBtn.classList.toggle("hidden", screenGranted);
      }
    } catch {
      if (accessibilityStatusText) {
        accessibilityStatusText.textContent = "Izin Accessibility: tidak tersedia";
      }
      if (screenRecordingStatusText) {
        screenRecordingStatusText.textContent = "Izin Screen Recording: tidak tersedia";
      }
    }
  };

  openAccessibilityBtn?.addEventListener("click", async () => {
    try {
      await invoke("open_accessibility_settings");
    } catch (err) {
      console.error("Gagal membuka System Settings Accessibility:", err);
    }
  });

  openScreenRecordingBtn?.addEventListener("click", async () => {
    try {
      await invoke("open_screen_recording_settings");
    } catch (err) {
      console.error("Gagal membuka System Settings Screen Recording:", err);
    }
  });

  const closeSettings = () => {
    if (!isSettingsOpen) return;
    isSettingsOpen = false;
    panel?.classList.add("hidden");
    if (geminiKeyInput instanceof HTMLInputElement) {
      geminiKeyInput.type = "password";
    }
    if (openaiKeyInput instanceof HTMLInputElement) {
      openaiKeyInput.type = "password";
    }
    if (toggleVisibilityBtn) {
      toggleVisibilityBtn.textContent = "Lihat";
    }
    syncUiInteractive();
  };

  let lastLoadedAiConfig: AiConfig | null = null;

  const openSettings = async () => {
    if (!panel) return;
    try {
      const [cfg, petSettings] = await Promise.all([
        invoke<AiConfig>("get_ai_config"),
        invoke<PetSettings>("get_settings"),
      ]);
      lastLoadedAiConfig = cfg;
      if (modelInput instanceof HTMLInputElement) {
        modelInput.value = cfg.geminiModel;
      }
      if (geminiKeyInput instanceof HTMLInputElement) {
        geminiKeyInput.value = cfg.geminiApiKey;
      }
      if (openaiKeyInput instanceof HTMLInputElement) {
        openaiKeyInput.value = cfg.openaiApiKey;
      }
      if (voiceInput instanceof HTMLInputElement) {
        voiceInput.value = cfg.ttsVoice;
      }
      if (workspaceRootInput instanceof HTMLInputElement) {
        workspaceRootInput.value = cfg.workspaceRoot ?? "";
      }
      if (windowTitleToggle instanceof HTMLInputElement) {
        windowTitleToggle.checked = Boolean(petSettings.windowTitleContext);
      }
      if (deepAppToggle instanceof HTMLInputElement) {
        deepAppToggle.checked = Boolean(petSettings.deepAppContext);
      }
      if (screenVisionToggle instanceof HTMLInputElement) {
        screenVisionToggle.checked = Boolean(petSettings.screenVisionEnabled);
      }
      if (agentModeToggle instanceof HTMLInputElement) {
        agentModeToggle.checked = Boolean(petSettings.agentMode);
      }
    } catch (err) {
      console.error("Gagal memuat konfigurasi AI:", err);
    }

    await refreshPermissionStatus();

    isSettingsOpen = true;
    panel.classList.remove("hidden");
    syncUiInteractive();
    if (modelInput instanceof HTMLInputElement) {
      modelInput.focus();
    }
  };

  toggleVisibilityBtn?.addEventListener("click", () => {
    if (!(geminiKeyInput instanceof HTMLInputElement)) return;
    const nextType = geminiKeyInput.type === "password" ? "text" : "password";
    geminiKeyInput.type = nextType;
    if (openaiKeyInput instanceof HTMLInputElement) {
      openaiKeyInput.type = nextType;
    }
    toggleVisibilityBtn.textContent = nextType === "text" ? "Sembunyikan" : "Lihat";
  });

  closeBtn?.addEventListener("click", closeSettings);
  cancelBtn?.addEventListener("click", closeSettings);
  document.getElementById("settings-check-updates-btn")?.addEventListener("click", () => {
    closeSettings();
    void invoke("open_updater_modal");
  });

  panel?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const config: AiConfig = {
      ...(lastLoadedAiConfig ?? {
        llmProvider: "gemini",
        anthropicApiKey: "",
        ollamaBaseUrl: "http://localhost:11434",
        llmModel: "",
      }),
      geminiModel:
        modelInput instanceof HTMLInputElement ? modelInput.value.trim() : "",
      geminiApiKey:
        geminiKeyInput instanceof HTMLInputElement
          ? geminiKeyInput.value.trim()
          : "",
      openaiApiKey:
        openaiKeyInput instanceof HTMLInputElement
          ? openaiKeyInput.value.trim()
          : "",
      ttsVoice:
        voiceInput instanceof HTMLInputElement ? voiceInput.value.trim() : "",
      workspaceRoot:
        workspaceRootInput instanceof HTMLInputElement
          ? workspaceRootInput.value.trim()
          : "",
    };

    try {
      lastLoadedAiConfig = await invoke<AiConfig>("save_ai_config", { config });
      if (windowTitleToggle instanceof HTMLInputElement) {
        await invoke("set_window_title_context", {
          enabled: windowTitleToggle.checked,
        });
      }
      if (deepAppToggle instanceof HTMLInputElement) {
        await invoke("set_deep_app_context", {
          enabled: deepAppToggle.checked,
        });
      }
      if (screenVisionToggle instanceof HTMLInputElement) {
        await invoke("set_screen_vision_enabled", {
          enabled: screenVisionToggle.checked,
        });
      }
      if (agentModeToggle instanceof HTMLInputElement) {
        await invoke("set_agent_mode", {
          enabled: agentModeToggle.checked,
        });
      }
      closeSettings();
    } catch (err) {
      console.error("Gagal menyimpan konfigurasi AI:", err);
    }
  });

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && isSettingsOpen) {
      closeSettings();
    }
  });

  return { openSettings, closeSettings };
}

function setupApprovalPanel(): {
  showApproval: (req: ApprovalRequestPayload) => void;
} {
  const panel = document.getElementById("approval-panel");
  const toolBadge = document.getElementById("approval-tool-badge");
  const summaryEl = document.getElementById("approval-summary");
  const detailEl = document.getElementById("approval-detail");
  const allowBtn = document.getElementById("approval-allow-btn");
  const denyBtn = document.getElementById("approval-deny-btn");
  const stopBtn = document.getElementById("agent-stop-btn");

  stopBtn?.addEventListener("click", async () => {
    try {
      await invoke("agent_cancel");
      document.getElementById("activity-pill")?.classList.add("hidden");
      if (isActivityOpen) {
        isActivityOpen = false;
        syncUiInteractive();
      }
    } catch (err) {
      console.error("Gagal menghentikan agent:", err);
    }
  });

  let activeRequestId: string | null = null;

  const respond = async (approved: boolean) => {
    const id = activeRequestId;
    activeRequestId = null;
    isApprovalOpen = false;
    panel?.classList.add("hidden");
    syncUiInteractive();
    if (!id) return;
    try {
      await invoke("agent_respond_approval", { id, approved });
    } catch (err) {
      console.error("Gagal mengirim respon approval agent:", err);
    }
  };

  allowBtn?.addEventListener("click", () => void respond(true));
  denyBtn?.addEventListener("click", () => void respond(false));

  const showApproval = (req: ApprovalRequestPayload) => {
    activeRequestId = req.id;
    if (toolBadge) toolBadge.textContent = req.tool;
    if (summaryEl) summaryEl.textContent = req.summary;
    if (detailEl) detailEl.textContent = req.detail;
    isApprovalOpen = true;
    panel?.classList.remove("hidden");
    syncUiInteractive();
  };

  return { showApproval };
}

function setupFocusPanel(): {
  openFocus: () => Promise<void>;
  closeFocus: () => void;
  updateStatus: (status: FocusStatus) => void;
} {
  const panel = document.getElementById("focus-panel");
  const enabledInput = document.getElementById("focus-silent-enabled");
  const startInput = document.getElementById("focus-start");
  const endInput = document.getElementById("focus-end");
  const allowFinishInput = document.getElementById("focus-allow-finish");
  const statusText = document.getElementById("focus-status-text");
  const badge = document.getElementById("focus-badge");
  const badgeText = document.getElementById("focus-badge-text");
  const closeBtn = document.getElementById("focus-close-btn");
  const snoozeBtn = document.getElementById("focus-snooze-btn");
  const skipBtn = document.getElementById("focus-skip-btn");
  const dayInputs = Array.from(
    document.querySelectorAll<HTMLInputElement>('input[name="focus-day"]'),
  );

  const updateStatus = (status: FocusStatus) => {
    if (badge) {
      if (status.silentHoursActive) {
        badge.classList.remove("hidden");
        if (badgeText) {
          badgeText.textContent = status.until
            ? `until ${status.until}`
            : "Silent Hours";
        }
        badge.title = status.until
          ? `Silent Hours aktif sampai ${status.until}`
          : "Silent Hours aktif";
      } else {
        badge.classList.add("hidden");
      }
    }

    if (!statusText) return;
    if (!status.silentHoursEnabled) {
      statusText.textContent = "Silent Hours: nonaktif";
    } else if (status.silentHoursActive) {
      statusText.textContent = `Silent Hours: aktif${status.until ? ` sampai ${status.until}` : ""}`;
    } else if (status.snoozeUntil) {
      statusText.textContent = `Silent Hours: di-snooze sampai ${status.snoozeUntil}`;
    } else {
      statusText.textContent = "Silent Hours: menunggu jadwal";
    }
  };

  const notifyError = (error: unknown) => {
    if (statusText) {
      statusText.textContent = `Gagal: ${String(error)}`;
    }
  };

  const closeFocus = () => {
    if (!isFocusOpen) return;
    isFocusOpen = false;
    panel?.classList.add("hidden");
    syncUiInteractive();
  };

  const openFocus = async () => {
    if (!panel) return;
    try {
      const config = await invoke<FocusConfig>("focus_get_config");
      if (enabledInput instanceof HTMLInputElement) {
        enabledInput.checked = config.silentHours.enabled;
      }
      if (startInput instanceof HTMLInputElement) {
        startInput.value = config.silentHours.start;
      }
      if (endInput instanceof HTMLInputElement) {
        endInput.value = config.silentHours.end;
      }
      if (allowFinishInput instanceof HTMLInputElement) {
        allowFinishInput.checked = config.silentHours.allowFinishSound;
      }
      const selectedDays = new Set(config.silentHours.days);
      dayInputs.forEach((input) => {
        input.checked = selectedDays.has(Number(input.value));
      });
      updateStatus(await invoke<FocusStatus>("focus_get_status"));
    } catch (err) {
      console.error("Gagal memuat konfigurasi fokus:", err);
    }

    isFocusOpen = true;
    panel.classList.remove("hidden");
    syncUiInteractive();
  };

  panel?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const config: FocusConfig = {
      silentHours: {
        enabled: enabledInput instanceof HTMLInputElement ? enabledInput.checked : false,
        start: startInput instanceof HTMLInputElement ? startInput.value : "22:00",
        end: endInput instanceof HTMLInputElement ? endInput.value : "08:00",
        days: dayInputs
          .filter((input) => input.checked)
          .map((input) => Number(input.value)),
        allowFinishSound:
          allowFinishInput instanceof HTMLInputElement
            ? allowFinishInput.checked
            : false,
      },
    };

    try {
      updateStatus(await invoke<FocusStatus>("focus_save_config", { config }));
      closeFocus();
    } catch (err) {
      notifyError(err);
    }
  });

  snoozeBtn?.addEventListener("click", async () => {
    try {
      updateStatus(await invoke<FocusStatus>("focus_snooze", { minutes: 60 }));
    } catch (err) {
      notifyError(err);
    }
  });

  skipBtn?.addEventListener("click", async () => {
    try {
      updateStatus(await invoke<FocusStatus>("focus_skip_today"));
    } catch (err) {
      notifyError(err);
    }
  });

  closeBtn?.addEventListener("click", closeFocus);
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && isFocusOpen) {
      closeFocus();
    }
  });

  return { openFocus, closeFocus, updateStatus };
}

function setupContextMenu(
  canvas: HTMLCanvasElement,
  ctx: CanvasRenderingContext2D,
  onOpenPrompt: () => void,
  onOpenSettings: () => void,
  onOpenFocus: () => void,
): { updateMenuUI: () => void } {
  const menu = document.getElementById("context-menu");
  const modeSelect = document.getElementById("pet-mode-select") as HTMLSelectElement | null;
  const toggleBtn = document.getElementById("toggle-autonomous-btn");
  const silentBtn = document.getElementById("toggle-silent-btn");

  const updateMenuUI = () => {
    if (toggleBtn) {
      toggleBtn.textContent = `Auto Walk: ${currentSettings.autonomousMovement ? "ON" : "OFF"}`;
    }
    if (silentBtn) {
      silentBtn.textContent = `Silent Mode: ${currentSettings.silentMode ? "ON" : "OFF"}`;
    }
    if (modeSelect && ["idle", "working", "talking", "sleep"].includes(currentState)) {
      modeSelect.value = currentState;
    }
  };

  const closeMenu = () => {
    if (!isContextMenuOpen) return;
    isContextMenuOpen = false;
    menu?.classList.add("hidden");
    canvas.classList.remove("menu-shift-left", "menu-shift-right");
    syncUiInteractive();
  };

  const openMenu = (clientX: number, clientY: number) => {
    if (!menu) return;
    updateMenuUI();

    // Place menu along the side edge and shift avatar to the opposite side so the menu never covers the icon
    const placeLeft = clientX < window.innerWidth * 0.42;
    canvas.classList.toggle("menu-shift-right", placeLeft);
    canvas.classList.toggle("menu-shift-left", !placeLeft);

    menu.classList.remove("hidden");
    const menuHeight = menu.offsetHeight || 240;
    const clampedY = Math.max(8, Math.min(clientY - 24, window.innerHeight - menuHeight - 8));
    menu.style.left = placeLeft ? "6px" : "";
    menu.style.right = placeLeft ? "" : "6px";
    menu.style.top = `${clampedY}px`;

    isContextMenuOpen = true;
    syncUiInteractive();
  };

  canvas.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    if (!isOpaquePixel(canvas, ctx, event.clientX, event.clientY)) {
      closeMenu();
      return;
    }
    openMenu(event.clientX, event.clientY);
  });

  modeSelect?.addEventListener("change", () => {
    const requestedState = modeSelect.value as PetState;
    void invoke("set_pet_state", {
      newState: requestedState,
      reason: "context-menu",
    });
    closeMenu();
  });

  if (menu) {
    menu.addEventListener("click", (event) => {
      const target = event.target;
      if (!(target instanceof HTMLButtonElement)) return;

      if (target.id === "open-prompt-btn") {
        closeMenu();
        onOpenPrompt();
        return;
      }

      if (target.id === "open-studio-btn") {
        closeMenu();
        void invoke("open_studio_window");
        return;
      }

      if (target.id === "test-voice-btn") {
        closeMenu();
        void invoke("test_cat_voice", { text: null });
        return;
      }

      if (target.id === "open-settings-btn") {
        closeMenu();
        onOpenSettings();
        return;
      }

      if (target.id === "check-updates-btn") {
        closeMenu();
        void invoke("open_updater_modal");
        return;
      }

      if (target.id === "open-focus-btn") {
        closeMenu();
        onOpenFocus();
        return;
      }

      if (target.id === "clear-memory-btn") {
        closeMenu();
        void invoke("chat_clear_memory");
        return;
      }

      if (target.id === "toggle-autonomous-btn") {
        const next = !currentSettings.autonomousMovement;
        void invoke("set_autonomous_movement", { enabled: next });
        closeMenu();
      }

      if (target.id === "toggle-silent-btn") {
        const next = !currentSettings.silentMode;
        void invoke("set_silent_mode", { enabled: next });
        closeMenu();
      }
    });
  }

  window.addEventListener("pointerdown", (event) => {
    if (!isContextMenuOpen || !menu) return;
    const target = event.target;
    if (target instanceof Node && !menu.contains(target)) {
      closeMenu();
    }
  });

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && isContextMenuOpen) {
      closeMenu();
    }
  });

  window.addEventListener("blur", () => {
    // Native <select> popups on macOS WKWebView can briefly blur the window
    if (document.activeElement === modeSelect) return;
    closeMenu();
  });

  return { updateMenuUI };
}

async function bootstrap(): Promise<void> {
  const canvas = document.getElementById("darkdev-canvas");
  if (!(canvas instanceof HTMLCanvasElement)) {
    throw new Error("Element #darkdev-canvas tidak ditemukan.");
  }

  const initialCtx = setupCanvas(canvas);
  if (!initialCtx) {
    throw new Error("Gagal membuat CanvasRenderingContext2D.");
  }
  let ctx: CanvasRenderingContext2D = initialCtx;

  // Re-sync Retina / multi-monitor DPI scaling when moving across displays
  let lastDpr = window.devicePixelRatio || 1;
  window.addEventListener("resize", () => {
    const nextDpr = window.devicePixelRatio || 1;
    if (nextDpr !== lastDpr) {
      lastDpr = nextDpr;
      const updated = setupCanvas(canvas);
      if (updated) {
        ctx = updated;
      }
    }
  });

  const animator = new SpriteAnimator();
  await animator.preload();

  const { showBubble } = setupSpeechBubble();
  const { showActivity, hideActivity } = setupActivityIndicator();
  const { openPrompt, togglePrompt } = setupQuickPrompt();
  const { openSettings, closeSettings } = setupSettingsPanel();
  const { showApproval } = setupApprovalPanel();
  const {
    openFocus,
    closeFocus,
    updateStatus: updateFocusStatus,
  } = setupFocusPanel();
  const { updateMenuUI } = setupContextMenu(
    canvas,
    ctx,
    openPrompt,
    () => {
      closeFocus();
      void openSettings();
    },
    () => {
      closeSettings();
      void openFocus();
    },
  );

  // Sync initial state & settings from Rust backend
  try {
    currentState = await invoke<PetState>("get_current_state");
    currentSettings = await invoke<PetSettings>("get_settings");
    updateMenuUI();
  } catch (err) {
    console.warn("Gagal sinkronisasi state awal:", err);
  }

  // Subscribe to backend events
  await listen<StateChangedPayload>(EVENT_STATE_CHANGED, (event) => {
    currentState = event.payload.state;
    if (currentState !== "talking") {
      audioAmplitude = 0;
    }
    if (currentState === "idle" || currentState === "sleep") {
      hideActivity();
    }
    updateMenuUI();
  });

  await listen<PetSettings>(EVENT_SETTINGS_CHANGED, (event) => {
    currentSettings = event.payload;
    updateMenuUI();
  });

  await listen<FacingDirection>(EVENT_FACING_CHANGED, (event) => {
    facing = event.payload;
  });

  await listen<AudioAmplitudePayload>(EVENT_AUDIO_AMPLITUDE, (event) => {
    audioAmplitude = Math.max(0, Math.min(1, event.payload.level));
  });

  await listen<ChatResponsePayload>(EVENT_CHAT_RESPONSE, (event) => {
    showBubble(event.payload.text, event.payload.duration_ms);
  });

  await listen<ActivityChangedPayload>(EVENT_ACTIVITY_CHANGED, (event) => {
    showActivity(event.payload.activity);
  });

  await listen<AttentionPayload>(EVENT_ATTENTION, (event) => {
    const toolPrefix = event.payload.tool ? `${event.payload.tool}: ` : "";
    showBubble(`⚠ ${toolPrefix}${event.payload.reason}`, 6000, "warning");
  });

  await listen<AgentResultPayload>(EVENT_AGENT_RESULT, (event) => {
    const tone: BubbleTone = event.payload.status === "error" ? "error" : "success";
    showBubble(event.payload.summary, event.payload.duration_ms, tone);
  });

  await listen<FocusStatus>(EVENT_FOCUS_STATUS, (event) => {
    updateFocusStatus(event.payload);
  });

  await listen<ApprovalRequestPayload>(EVENT_AGENT_APPROVAL, (event) => {
    if (event.payload.targetWindow && event.payload.targetWindow !== "main") {
      return;
    }
    showApproval(event.payload);
  });

  try {
    updateFocusStatus(await invoke<FocusStatus>("focus_get_status"));
  } catch (err) {
    console.warn("Gagal memuat status fokus awal:", err);
  }

  await listen(EVENT_TOGGLE_PROMPT, () => {
    togglePrompt();
  });

  await listen(EVENT_OPEN_SETTINGS, () => {
    void openSettings();
  });

  // Wake Darkdev on click when sleeping
  canvas.addEventListener("click", (event) => {
    if (!isOpaquePixel(canvas, ctx, event.clientX, event.clientY)) return;
    if (currentState === "sleep") {
      void invoke("touch_activity");
    }
  });

  // Double-click Darkdev opens Quick Prompt
  canvas.addEventListener("dblclick", (event) => {
    if (!isOpaquePixel(canvas, ctx, event.clientX, event.clientY)) return;
    openPrompt();
  });

  // Attach drag-and-drop physics
  attachPetPhysics({
    canvas,
    ctx,
    onDragChange: (dragging) => {
      if (dragging) {
        currentState = "dragging";
      }
    },
  });

  // Delta-time throttled animation loop
  let lastFrameTime = performance.now();
  let accumulator = 0;

  const tick = (now: number) => {
    const dt = Math.min((now - lastFrameTime) / 1000, 0.1);
    lastFrameTime = now;
    elapsed += dt;

    const frameInterval = 1 / animator.getTargetFps(currentState);
    accumulator += dt;

    if (accumulator >= frameInterval) {
      accumulator %= frameInterval;
      animator.render(ctx, {
        state: currentState,
        timeSec: elapsed,
        facing,
        amplitude: audioAmplitude,
        petSkin: currentSettings.petSkin,
        petAccessory: currentSettings.petAccessory,
      });
    }

    requestAnimationFrame(tick);
  };

  animator.render(ctx, {
    state: currentState,
    timeSec: 0,
    facing,
    amplitude: audioAmplitude,
  });
  requestAnimationFrame(tick);
}

void bootstrap();

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { attachPetPhysics, isOpaquePixel } from "./petPhysics";
import { LOGICAL_SIZE, SpriteAnimator } from "./spriteAnimator";
import {
  EVENT_ACTIVITY_CHANGED,
  EVENT_AGENT_APPROVAL,
  EVENT_AGENT_APPROVAL_RESOLVED,
  EVENT_AGENT_RESULT,
  EVENT_ATTENTION,
  EVENT_AUDIO_AMPLITUDE,
  EVENT_CHAT_RESPONSE,
  EVENT_FACING_CHANGED,
  EVENT_FOCUS_STATUS,
  EVENT_OPEN_SETTINGS,
  EVENT_SETTINGS_CHANGED,
  EVENT_SQUAD_AVATAR_STATUS,
  EVENT_STATE_CHANGED,
  EVENT_TOGGLE_PROMPT,
  type ActivityChangedPayload,
  type AgentResultPayload,
  type AiConfig,
  type ApprovalRequestPayload,
  type ApprovalResolvedPayload,
  type AttentionPayload,
  type AudioAmplitudePayload,
  type ChatResponsePayload,
  type FacingDirection,
  type FocusConfig,
  type FocusStatus,
  type PetSettings,
  type PetState,
  type SquadAvatarStatusPayload,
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
  petScale: 100,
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
  // Only true interactive overlays capture clicks; passive bubbles/activity/HUD stay click-through
  // so typing and clicking around the avatar is never interrupted.
  const interactive =
    isContextMenuOpen ||
    isPromptOpen ||
    isSettingsOpen ||
    isFocusOpen ||
    isApprovalOpen;
  void invoke("set_ui_interactive", { interactive });
}

const MIN_PET_SCALE = 60;
const MAX_PET_SCALE = 150;
const PET_SCALE_STEP = 15;

function clampPetScale(scale: number | undefined): number {
  const n = typeof scale === "number" && Number.isFinite(scale) ? Math.round(scale) : 100;
  return Math.max(MIN_PET_SCALE, Math.min(MAX_PET_SCALE, n));
}

function syncAvatarOverlayLayout(): void {
  const canvas = document.getElementById("darkdev-canvas");
  if (!(canvas instanceof HTMLCanvasElement)) return;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return;
  const winW = window.innerWidth;
  const winH = window.innerHeight;

  // Speech bubble hugs the space just above the avatar's head
  const bubble = document.getElementById("speech-bubble");
  if (bubble) {
    const bubbleBottomY = Math.max(4, rect.top + rect.height * 0.24 - 6);
    bubble.style.top = "auto";
    bubble.style.bottom = `${Math.max(4, winH - bubbleBottomY)}px`;
  }

  // Squad running-role HUD sits near the avatar's upper-right shoulder
  const squadBadge = document.getElementById("squad-status-badge");
  if (squadBadge) {
    squadBadge.style.top = `${Math.max(4, rect.top + rect.height * 0.16)}px`;
    squadBadge.style.right = `${Math.max(6, winW - rect.right + 24)}px`;
  }

  const focusBadge = document.getElementById("focus-badge");
  if (focusBadge) {
    focusBadge.style.top = `${Math.max(4, rect.top + rect.height * 0.16)}px`;
    focusBadge.style.left = `${Math.max(6, rect.left - 24)}px`;
  }

  // Quick prompt + activity readout hug the bottom of the avatar
  const promptForm = document.getElementById("quick-prompt-form");
  if (promptForm) {
    const formH = promptForm.offsetHeight || 42;
    const idealTop = rect.top + rect.height * 0.86 + 6;
    const top = Math.min(Math.max(4, winH - formH - 4), Math.max(4, idealTop));
    promptForm.style.top = `${top}px`;
    promptForm.style.bottom = "auto";
  }
  const activity = document.getElementById("activity-pill");
  if (activity) {
    const pillH = activity.offsetHeight || 24;
    const idealTop = rect.top + rect.height * 0.86 + 6;
    const top = Math.min(Math.max(4, winH - pillH - 4), Math.max(4, idealTop));
    activity.style.top = `${top}px`;
    activity.style.bottom = "auto";
  }
}

function setupCanvas(
  canvas: HTMLCanvasElement,
  scalePct = 100,
): CanvasRenderingContext2D | null {
  const dpr = window.devicePixelRatio || 1;
  const factor = clampPetScale(scalePct) / 100;
  const cssSize = Math.round(LOGICAL_SIZE * factor);
  canvas.width = Math.round(cssSize * dpr);
  canvas.height = Math.round(cssSize * dpr);
  canvas.style.width = `${cssSize}px`;
  canvas.style.height = `${cssSize}px`;

  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;
  ctx.setTransform(dpr * factor, 0, 0, dpr * factor, 0, 0);
  return ctx;
}

type BubbleTone = "info" | "success" | "warning" | "error";

const BUBBLE_TONES: Record<
  BubbleTone,
  { border: string; text: string }
> = {
  info: {
    border: "border-white/[0.10]",
    text: "text-[#ededed]",
  },
  success: {
    border: "border-[#4cc38a]/40",
    text: "text-[#ededed]",
  },
  warning: {
    border: "border-[#e5a93c]/45",
    text: "text-[#ededed]",
  },
  error: {
    border: "border-[#e5484d]/45",
    text: "text-[#ededed]",
  },
};

const ALL_TONE_BORDERS = Object.values(BUBBLE_TONES).map((tone) => tone.border);
const ALL_TONE_TEXT = Object.values(BUBBLE_TONES).map((tone) => tone.text);

function setupSpeechBubble(): {
  showBubble: (text: string, durationMs: number, tone?: BubbleTone) => void;
  hideBubble: () => void;
} {
  const bubble = document.getElementById("speech-bubble");
  const bubbleText = document.getElementById("speech-bubble-text");
  const bubbleArrow = document.getElementById("speech-bubble-arrow");

  const applyTone = (tone: BubbleTone) => {
    const styles = BUBBLE_TONES[tone];
    bubble?.classList.remove(...ALL_TONE_BORDERS);
    bubble?.classList.add(styles.border);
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
    pttBtn.textContent = recording ? "Rec" : "Mic";
    pttBtn.classList.toggle("bg-[#232325]", recording);
    pttBtn.classList.toggle("text-[#e5484d]", recording);
    pttBtn.classList.toggle("border-[#e5484d]/50", recording);
  };

  if (pttBtn) {
    pttBtn.addEventListener("pointerdown", async (event) => {
      event.preventDefault();
      if (isRecording) return;
      try {
        await invoke("start_voice_capture");
        setRecordingVisual(true);
      } catch (err) {
        console.error("Failed to start mic recording:", err);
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
    syncAvatarOverlayLayout();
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
      console.error("Failed to send prompt:", err);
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
          ? "Accessibility: granted"
          : "Accessibility required (Level 1 fallback)";
      }
      if (openAccessibilityBtn) {
        openAccessibilityBtn.classList.toggle("hidden", axTrusted);
      }
      if (screenRecordingStatusText) {
        screenRecordingStatusText.textContent = screenGranted
          ? "Screen Recording: granted"
          : "Screen Recording required";
      }
      if (openScreenRecordingBtn) {
        openScreenRecordingBtn.classList.toggle("hidden", screenGranted);
      }
    } catch {
      if (accessibilityStatusText) {
        accessibilityStatusText.textContent = "Accessibility: unavailable";
      }
      if (screenRecordingStatusText) {
        screenRecordingStatusText.textContent = "Screen Recording: unavailable";
      }
    }
  };

  openAccessibilityBtn?.addEventListener("click", async () => {
    try {
      await invoke("open_accessibility_settings");
    } catch (err) {
      console.error("Failed to open System Settings Accessibility:", err);
    }
  });

  openScreenRecordingBtn?.addEventListener("click", async () => {
    try {
      await invoke("open_screen_recording_settings");
    } catch (err) {
      console.error("Failed to open System Settings Screen Recording:", err);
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
      toggleVisibilityBtn.textContent = "Show";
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
      console.error("Failed to load AI configuration:", err);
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
    toggleVisibilityBtn.textContent = nextType === "text" ? "Hide" : "Show";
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
      console.error("Failed to save AI configuration:", err);
    }
  });

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && isSettingsOpen) {
      closeSettings();
    }
  });

  return { openSettings, closeSettings };
}

function setupSquadStatusHud(): {
  updateSquadStatus: (status: SquadAvatarStatusPayload) => void;
  setWaitingPermission: (waiting: boolean) => void;
} {
  const badge = document.getElementById("squad-status-badge");
  const dot = document.getElementById("squad-status-dot");
  const roleEl = document.getElementById("squad-status-role");
  let currentStatus: SquadAvatarStatusPayload = { active: false };
  let waitingPermission = false;

  const render = () => {
    if (!badge || !roleEl) return;
    if (!currentStatus.active || !currentStatus.roleLabel) {
      badge.classList.add("hidden");
      return;
    }
    roleEl.textContent = currentStatus.roleLabel;
    const statusNote = waitingPermission
      ? "Awaiting permission"
      : currentStatus.sessionTitle || "Squad active";
    badge.title = `${currentStatus.roleLabel} — ${statusNote}`;
    if (dot) {
      dot.classList.toggle("bg-[#4cc38a]", !waitingPermission);
      dot.classList.toggle("bg-[#e5a93c]", waitingPermission);
    }
    badge.classList.remove("hidden");
  };

  const updateSquadStatus = (status: SquadAvatarStatusPayload) => {
    currentStatus = status;
    if (!status.active) {
      waitingPermission = false;
    }
    render();
  };

  const setWaitingPermission = (waiting: boolean) => {
    waitingPermission = waiting;
    render();
  };

  return { updateSquadStatus, setWaitingPermission };
}

function setupApprovalPanel(
  onWaitingChange: (waiting: boolean) => void,
): {
  showApproval: (req: ApprovalRequestPayload) => void;
  resolveApproval: (id: string) => void;
} {
  const panel = document.getElementById("approval-panel");
  const titleEl = document.getElementById("approval-title");
  const toolBadge = document.getElementById("approval-tool-badge");
  const summaryEl = document.getElementById("approval-summary");
  const detailEl = document.getElementById("approval-detail");
  const allowBtn = document.getElementById("approval-allow-btn");
  const allowAllBtn = document.getElementById("approval-allow-all-btn");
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
      console.error("Failed to stop agent:", err);
    }
  });

  let activeRequest: ApprovalRequestPayload | null = null;
  const pendingQueue: ApprovalRequestPayload[] = [];
  const resolvedIds = new Set<string>();

  const presentNext = () => {
    while (pendingQueue.length > 0) {
      const next = pendingQueue.shift()!;
      if (resolvedIds.delete(next.id)) continue;
      activeRequest = next;
      if (titleEl) {
        titleEl.textContent = next.contextLabel
          ? `${next.contextLabel} permission`
          : "Agent permission";
      }
      if (toolBadge) toolBadge.textContent = next.tool;
      if (summaryEl) summaryEl.textContent = next.summary;
      if (detailEl) detailEl.textContent = next.detail;
      if (allowAllBtn) {
        allowAllBtn.classList.toggle("hidden", next.tool === "copilot_agent");
      }
      isApprovalOpen = true;
      panel?.classList.remove("hidden");
      onWaitingChange(true);
      syncUiInteractive();
      return;
    }

    activeRequest = null;
    isApprovalOpen = false;
    panel?.classList.add("hidden");
    onWaitingChange(false);
    syncUiInteractive();
  };

  const respond = async (approved: boolean, allowAllSession = false) => {
    const req = activeRequest;
    if (!req) return;
    resolvedIds.add(req.id);
    activeRequest = null;
    presentNext();
    try {
      await invoke("agent_respond_approval", {
        id: req.id,
        approved,
        allowAllSession,
      });
    } catch (err) {
      console.error("Failed to send agent approval response:", err);
    }
  };

  allowBtn?.addEventListener("click", () => void respond(true, false));
  allowAllBtn?.addEventListener("click", () => void respond(true, true));
  denyBtn?.addEventListener("click", () => void respond(false, false));

  const showApproval = (req: ApprovalRequestPayload) => {
    if (resolvedIds.delete(req.id)) return;
    if (activeRequest?.id === req.id) return;
    if (pendingQueue.some((item) => item.id === req.id)) return;
    pendingQueue.push(req);
    if (!activeRequest) {
      presentNext();
    }
  };

  const resolveApproval = (id: string) => {
    if (id === "*") {
      pendingQueue.length = 0;
      activeRequest = null;
      presentNext();
      return;
    }
    resolvedIds.add(id);
    const queuedIdx = pendingQueue.findIndex((item) => item.id === id);
    if (queuedIdx !== -1) {
      pendingQueue.splice(queuedIdx, 1);
    }
    if (activeRequest?.id === id) {
      activeRequest = null;
      presentNext();
    }
  };

  return { showApproval, resolveApproval };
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
          ? `Silent Hours active until ${status.until}`
          : "Silent Hours active";
      } else {
        badge.classList.add("hidden");
      }
    }

    if (!statusText) return;
    if (!status.silentHoursEnabled) {
      statusText.textContent = "Silent Hours: off";
    } else if (status.silentHoursActive) {
      statusText.textContent = `Silent Hours: active${status.until ? ` until ${status.until}` : ""}`;
    } else if (status.snoozeUntil) {
      statusText.textContent = `Silent Hours: snoozed until ${status.snoozeUntil}`;
    } else {
      statusText.textContent = "Silent Hours: scheduled";
    }
  };

  const notifyError = (error: unknown) => {
    if (statusText) {
      statusText.textContent = `Error: ${String(error)}`;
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
      console.error("Failed to load focus configuration:", err);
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
  const scaleDownBtn = document.getElementById("pet-scale-down-btn") as HTMLButtonElement | null;
  const scaleResetBtn = document.getElementById("pet-scale-reset-btn") as HTMLButtonElement | null;
  const scaleUpBtn = document.getElementById("pet-scale-up-btn") as HTMLButtonElement | null;
  const toggleBtn = document.getElementById("toggle-autonomous-btn");
  const silentBtn = document.getElementById("toggle-silent-btn");

  const updateMenuUI = () => {
    const scale = clampPetScale(currentSettings.petScale);
    if (scaleResetBtn) {
      scaleResetBtn.textContent = `${scale}%`;
    }
    if (scaleDownBtn) {
      scaleDownBtn.disabled = scale <= MIN_PET_SCALE;
    }
    if (scaleUpBtn) {
      scaleUpBtn.disabled = scale >= MAX_PET_SCALE;
    }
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
    menu.style.left = placeLeft ? "8px" : "";
    menu.style.right = placeLeft ? "" : "8px";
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

      if (target.id === "pet-scale-down-btn") {
        const next = clampPetScale(clampPetScale(currentSettings.petScale) - PET_SCALE_STEP);
        void invoke("set_pet_scale", { scale: next });
        return;
      }

      if (target.id === "pet-scale-reset-btn") {
        void invoke("set_pet_scale", { scale: 100 });
        return;
      }

      if (target.id === "pet-scale-up-btn") {
        const next = clampPetScale(clampPetScale(currentSettings.petScale) + PET_SCALE_STEP);
        void invoke("set_pet_scale", { scale: next });
        return;
      }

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
    throw new Error("Element #darkdev-canvas not found.");
  }

  let appliedScale = clampPetScale(currentSettings.petScale);
  const initialCtx = setupCanvas(canvas, appliedScale);
  if (!initialCtx) {
    throw new Error("Failed to create CanvasRenderingContext2D.");
  }
  let ctx: CanvasRenderingContext2D = initialCtx;

  const syncCanvasScale = (force = false) => {
    const nextScale = clampPetScale(currentSettings.petScale);
    if (!force && nextScale === appliedScale) {
      syncAvatarOverlayLayout();
      return;
    }
    appliedScale = nextScale;
    const updated = setupCanvas(canvas, appliedScale);
    if (updated) {
      ctx = updated;
    }
    syncAvatarOverlayLayout();
  };

  syncAvatarOverlayLayout();

  // Re-sync Retina / multi-monitor DPI scaling when moving across displays
  let lastDpr = window.devicePixelRatio || 1;
  window.addEventListener("resize", () => {
    syncAvatarOverlayLayout();
    const nextDpr = window.devicePixelRatio || 1;
    if (nextDpr !== lastDpr) {
      lastDpr = nextDpr;
      syncCanvasScale(true);
    }
  });
  window.addEventListener("focus", () => syncAvatarOverlayLayout());

  const animator = new SpriteAnimator();
  await animator.preload();

  const { showBubble } = setupSpeechBubble();
  const { showActivity, hideActivity } = setupActivityIndicator();
  const { openPrompt, togglePrompt } = setupQuickPrompt();
  const { openSettings, closeSettings } = setupSettingsPanel();
  const { updateSquadStatus, setWaitingPermission } = setupSquadStatusHud();
  const { showApproval, resolveApproval } = setupApprovalPanel(setWaitingPermission);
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
    syncCanvasScale();
    updateMenuUI();
  } catch (err) {
    console.warn("Failed to sync initial state:", err);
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
    syncCanvasScale();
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
    showBubble(`${toolPrefix}${event.payload.reason}`, 6000, "warning");
  });

  await listen<AgentResultPayload>(EVENT_AGENT_RESULT, (event) => {
    const tone: BubbleTone = event.payload.status === "error" ? "error" : "success";
    showBubble(event.payload.summary, event.payload.duration_ms, tone);
  });

  await listen<FocusStatus>(EVENT_FOCUS_STATUS, (event) => {
    updateFocusStatus(event.payload);
  });

  await listen<SquadAvatarStatusPayload>(EVENT_SQUAD_AVATAR_STATUS, (event) => {
    updateSquadStatus(event.payload);
  });

  await listen<ApprovalRequestPayload>(EVENT_AGENT_APPROVAL, (event) => {
    if (event.payload.targetWindow && event.payload.targetWindow !== "main") {
      return;
    }
    showApproval(event.payload);
  });

  await listen<ApprovalResolvedPayload>(EVENT_AGENT_APPROVAL_RESOLVED, (event) => {
    resolveApproval(event.payload.id);
  });

  try {
    updateFocusStatus(await invoke<FocusStatus>("focus_get_status"));
  } catch (err) {
    console.warn("Failed to load initial focus status:", err);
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

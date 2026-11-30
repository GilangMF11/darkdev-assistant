export type PetState = "idle" | "working" | "talking" | "sleep" | "dragging";

export type FacingDirection = "left" | "right";

export interface StateChangedPayload {
  state: PetState;
  reason?: string;
}

export interface PetSettings {
  autonomousMovement: boolean;
  silentMode: boolean;
  windowTitleContext: boolean;
  deepAppContext: boolean;
  screenVisionEnabled: boolean;
  agentMode: boolean;
}

export interface ApprovalRequestPayload {
  id: string;
  tool: string;
  summary: string;
  detail: string;
}

export type AppCategory =
  | "coding"
  | "browser"
  | "meeting"
  | "communication"
  | "design"
  | "media"
  | "other";

export interface ActiveApp {
  name: string;
  bundleId?: string;
  pid: number;
  category: AppCategory;
  windowTitle?: string;
  url?: string;
  mediaTrack?: string;
}

export interface AudioAmplitudePayload {
  level: number;
}

export interface ChatResponsePayload {
  text: string;
  duration_ms: number;
}

export interface ActivityChangedPayload {
  activity: string;
  state: PetState;
}

export interface AttentionPayload {
  reason: string;
  tool?: string;
}

export interface AgentResultPayload {
  status: "success" | "error";
  summary: string;
  duration_ms: number;
}

export interface SilentHoursConfig {
  enabled: boolean;
  start: string;
  end: string;
  days: number[];
  allowFinishSound: boolean;
}

export interface FocusConfig {
  silentHours: SilentHoursConfig;
}

export interface FocusStatus {
  silentHoursActive: boolean;
  silentHoursEnabled: boolean;
  allowFinishSound: boolean;
  until?: string | null;
  snoozeUntil?: string | null;
  reason?: string | null;
}

export interface AiConfig {
  geminiModel: string;
  geminiApiKey: string;
  openaiApiKey: string;
  ttsVoice: string;
  workspaceRoot: string;
}

export interface SpriteSheetEntry {
  file: string;
  frameWidth: number;
  frameHeight: number;
  frameCount: number;
  fps: number;
}

export interface SpriteManifest {
  version: string;
  states: Record<PetState, SpriteSheetEntry>;
}

export const EVENT_STATE_CHANGED = "darkdev://state-changed";
export const EVENT_SETTINGS_CHANGED = "darkdev://settings-changed";
export const EVENT_FACING_CHANGED = "darkdev://facing-changed";
export const EVENT_AUDIO_AMPLITUDE = "darkdev://audio-amplitude";
export const EVENT_CHAT_RESPONSE = "darkdev://chat-response";
export const EVENT_TOGGLE_PROMPT = "darkdev://toggle-prompt";
export const EVENT_OPEN_SETTINGS = "darkdev://open-settings";
export const EVENT_ACTIVITY_CHANGED = "darkdev://activity-changed";
export const EVENT_ATTENTION = "darkdev://attention";
export const EVENT_AGENT_RESULT = "darkdev://agent-result";
export const EVENT_FOCUS_STATUS = "darkdev://focus-status";
export const EVENT_ACTIVE_APP_CHANGED = "darkdev://active-app-changed";
export const EVENT_AGENT_APPROVAL = "darkdev://agent-approval";

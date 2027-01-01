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
  proactiveReactions: boolean;
  studioTheme: "cyber-cyan" | "matrix-emerald" | "synthwave-violet" | "amber-forge" | string;
  petSkin:
    | "classic"
    | "neon-pink"
    | "emerald-hacker"
    | "gold-dev"
    | "orange-tabby"
    | "british-shorthair"
    | "calico"
    | "tuxedo"
    | string;
  petAccessory: "none" | "glasses" | "crown" | "headphones" | "halo" | string;
  petScale?: number;
  autoCheckUpdates?: boolean;
  skippedVersion?: string | null;
  lastUpdateCheckAt?: string | null;
}

export interface ApprovalRequestPayload {
  id: string;
  tool: string;
  summary: string;
  detail: string;
  targetWindow?: "main" | "studio" | string;
  contextLabel?: string | null;
}

export interface ApprovalResolvedPayload {
  id: string;
}

export interface SquadAvatarStatusPayload {
  active: boolean;
  role?: SquadRole | null;
  roleLabel?: string | null;
  sessionTitle?: string | null;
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
  openaiBaseUrl?: string;
  ttsVoice: string;
  workspaceRoot: string;
  llmProvider?: string;
  anthropicApiKey?: string;
  ollamaBaseUrl?: string;
  llmModel?: string;
  commandcodeApiKey?: string;
  commandcodeBinPath?: string;
}

export interface TerminalStatus {
  running: boolean;
  sessionId?: number | null;
  cwd: string;
  shell: string;
}

export interface TerminalOutputPayload {
  sessionId: number;
  data: string;
}

export interface TerminalExitPayload {
  sessionId: number;
  code: number | null;
}

export interface ProjectScript {
  source: string;
  name: string;
  command: string;
}

export interface TerminalAiAssistResult {
  command: string;
  explanation: string;
}

export interface TerminalLinkMatch {
  kind: "file" | "url";
  text: string;
  startCol: number;
  endCol: number;
  filePath?: string;
  line?: number;
  col?: number;
}

export interface WorkspaceInfo {
  root: string;
  gitBranch?: string | null;
  isGitRepo: boolean;
}

export interface AndroidEmulatorInfo {
  isAndroidProject: boolean;
  sdkAvailable: boolean;
  avds: string[];
  runningDevices: string[];
}

export interface StudioWindowInfo {
  label: string;
  workspaceRoot: string;
  projectName: string;
  isCurrent: boolean;
  focusedExisting: boolean;
}

export interface RecentProjectInfo {
  path: string;
  name: string;
  exists: boolean;
}

export interface ProjectSwitcherData {
  currentWindowLabel: string;
  currentWorkspaceRoot: string;
  openWindows: StudioWindowInfo[];
  recentProjects: RecentProjectInfo[];
}

export interface StudioWindowInfo {
  label: string;
  workspaceRoot: string;
  projectName: string;
  isCurrent: boolean;
  focusedExisting: boolean;
}

export interface RecentProjectInfo {
  path: string;
  name: string;
  exists: boolean;
}

export interface ProjectSwitcherData {
  currentWindowLabel: string;
  currentWorkspaceRoot: string;
  openWindows: StudioWindowInfo[];
  recentProjects: RecentProjectInfo[];
}

export interface WorkspaceEntry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  extension?: string | null;
}

export interface GitFileStatus {
  status: string;
  path: string;
  staged: boolean;
  unstaged: boolean;
}

export interface GitBranchesInfo {
  current: string;
  branches: string[];
}

export interface SearchMatch {
  path: string;
  line: number;
  column: number;
  preview: string;
}

export interface StudioChatMessage {
  role: "user" | "assistant";
  text: string;
  timestamp: string;
}

export interface ChatStreamPayload {
  streamId: string;
  chunk: string;
  done: boolean;
  cancelled?: boolean;
  error?: string | null;
}

export interface AgentLogEntry {
  id: number;
  timestamp: string;
  provider: string;
  tool: string;
  argsSummary: string;
  status: "ok" | "running" | "error" | "denied" | string;
  outputPreview: string;
}

export interface ClipboardEntry {
  id: number;
  text: string;
  preview: string;
  timestamp: string;
  kind: "error" | "code" | "text" | string;
}

export interface CustomMacro {
  id: string;
  name: string;
  command: string;
  shortcut: string;
  description: string;
  runInTerminal: boolean;
}

export interface MacroRunResult {
  id: string;
  name: string;
  exitCode: number;
  output: string;
  sentToTerminal: boolean;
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
export const EVENT_OPEN_EDITOR = "darkdev://open-editor";
export const EVENT_OPEN_SETTINGS = "darkdev://open-settings";
export const EVENT_ACTIVITY_CHANGED = "darkdev://activity-changed";
export const EVENT_ATTENTION = "darkdev://attention";
export const EVENT_AGENT_RESULT = "darkdev://agent-result";
export const EVENT_FOCUS_STATUS = "darkdev://focus-status";
export const EVENT_ACTIVE_APP_CHANGED = "darkdev://active-app-changed";
export const EVENT_AGENT_APPROVAL = "darkdev://agent-approval";
export const EVENT_AGENT_APPROVAL_RESOLVED = "darkdev://agent-approval-resolved";
export const EVENT_AI_CONFIG_CHANGED = "darkdev://ai-config-changed";
export const EVENT_CHAT_STREAM = "darkdev://chat-stream";
export const EVENT_AGENT_LOG = "darkdev://agent-log";
export const EVENT_CLIPBOARD_CHANGED = "darkdev://clipboard-changed";
export type UpdaterState =
  | "idle"
  | "checking"
  | "up_to_date"
  | "available"
  | "downloading"
  | "ready_to_restart"
  | "error";

export interface UpdaterStatusSnapshot {
  state: UpdaterState;
  currentVersion: string;
  latestVersion?: string | null;
  notes?: string | null;
  pubDate?: string | null;
  error?: string | null;
  downloadedBytes: number;
  totalBytes?: number | null;
  percent?: number | null;
  devMode: boolean;
  canAutoInstall?: boolean;
  platformHint?: string | null;
}

export interface UpdaterProgressPayload {
  downloadedBytes: number;
  totalBytes?: number | null;
  percent?: number | null;
}

export interface AgyModelInfo {
  id: string;
  label: string;
}

export interface CopilotAuthStatus {
  installed: boolean;
  authenticated: boolean;
  binaryPath: string;
  version?: string | null;
  account?: string | null;
  detail: string;
}

export type CommandCodeModelInfo = AgyModelInfo;

export interface CommandCodeAuthStatus {
  installed: boolean;
  authenticated: boolean;
  binaryPath: string;
  version?: string | null;
  credentialSource?: string | null;
  detail: string;
}

export interface GenericCliAuthStatus {
  provider: string;
  installed: boolean;
  authenticated: boolean;
  binaryPath: string;
  version?: string | null;
  loginCommand: string;
  detail: string;
}

export type SquadRole = "pm" | "ui_ux" | "architect" | "engineer" | "reviewer" | "qa";

export type StageStatus =
  | "pending"
  | "running"
  | "waiting_approval"
  | "changes_requested"
  | "approved"
  | "skipped";

export type SquadPreset = "full" | "backend" | "quick_bugfix";

export type SquadHandoffMode = "auto" | "manual_gate";

export type UiUxEngine = "auto" | "figcraft" | "local_canvas";

export interface FigcraftStatus {
  available: boolean;
  binaryPath?: string | null;
  version?: string | null;
  detail: string;
  installUrl: string;
}

export interface FigcraftArtifactsMeta {
  hasDesignFile: boolean;
  previewFile?: string | null;
  previewMime?: string | null;
  previewOversized: boolean;
  summaryReady: boolean;
}

export interface SquadStageInfo {
  role: SquadRole;
  status: StageStatus;
  artifactFile: string;
  verdict?: string | null;
  updatedAt?: string | null;
}

export interface SquadIssue {
  id: string;
  reporterRole: SquadRole;
  severity: string;
  title: string;
  detail: string;
  status: string;
  createdAt: string;
}

export interface SquadSkillInfo {
  name: string;
  description: string;
  source: string;
  path: string;
}

export interface RoleAiProfile {
  provider?: string | null;
  model?: string | null;
}

export interface SquadBoard {
  slug: string;
  title: string;
  brief: string;
  preset: SquadPreset;
  activeStage: SquadRole;
  stages: SquadStageInfo[];
  roleAi?: Record<string, RoleAiProfile>;
  /** @deprecated Legacy field; migrated automatically to roleAi by backend. */
  roleModels?: Record<string, string>;
  roleSkills: Record<string, string[]>;
  autoLoopCount: number;
  handoffMode?: SquadHandoffMode;
  maxRevisionLoops?: number;
  designRef?: string | null;
  uiUxExecMode?: string | null;
  uiUxEngine?: UiUxEngine;
  figcraftBinPath?: string | null;
  figcraftLiveUrl?: string | null;
  uiUxFallbackReason?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface SquadSessionDetail {
  board: SquadBoard;
  artifacts: Record<string, string>;
  decisions: string;
  issues: SquadIssue[];
  figcraft?: FigcraftArtifactsMeta | null;
}

export type SquadStreamKind = "ask" | "stage" | "handoff";

export interface SquadHandoffInfo {
  fromRole: SquadRole;
  toRole: SquadRole;
  reason: string;
  issueId: string;
  loopCount: number;
  isRevision?: boolean;
  maxLoops?: number;
  engineerOutput?: string | null;
}

export interface SquadStageResult {
  board: SquadBoard;
  role: SquadRole;
  output: string;
  verdict?: string | null;
  handoff?: SquadHandoffInfo | null;
  loopLimitReached?: boolean;
}

export interface SquadAskResult {
  board: SquadBoard;
  role: SquadRole;
  answer: string;
  handoff?: SquadHandoffInfo | null;
  loopLimitReached: boolean;
}

export interface SquadStreamPayload {
  slug: string;
  role: SquadRole;
  chunk: string;
  done: boolean;
  kind?: SquadStreamKind;
  fromRole?: SquadRole | null;
  loopCount?: number | null;
  direction?: "forward" | "revision" | null;
  maxLoops?: number | null;
}

export const EVENT_TERMINAL_OUTPUT = "darkdev://terminal-output";
export const EVENT_TERMINAL_EXIT = "darkdev://terminal-exit";
export const EVENT_UPDATER_STATUS = "darkdev://updater-status";
export const EVENT_UPDATER_PROGRESS = "darkdev://updater-progress";
export const EVENT_OPEN_UPDATER = "darkdev://open-updater";
export const EVENT_SQUAD_UPDATE = "darkdev://squad-update";
export const EVENT_SQUAD_STREAM = "darkdev://squad-stream";
export const EVENT_SQUAD_AVATAR_STATUS = "darkdev://squad-avatar-status";
export const EVENT_POSTMAN_UPDATED = "darkdev://postman-updated";
export const EVENT_SQUAD_FIGCRAFT_UPDATED = "darkdev://squad-figcraft-updated";

export interface FigcraftLiveEventPayload {
  slug: string;
  status: "exporting" | "ready" | "error" | "paused" | "offline" | "stopped" | string;
  artifacts?: FigcraftArtifactsMeta | null;
  previewFile?: string | null;
  previewContent?: string | null;
  error?: string | null;
  updatedAtMs: number;
}

export type PostmanConnectionStatus = "unlinked" | "missing" | "empty" | "ready";

export interface PostmanKeyValue {
  key: string;
  value: string;
  disabled: boolean;
  redacted: boolean;
}

export interface PostmanBodySummary {
  mode: "none" | "raw" | "formdata" | "urlencoded" | "other" | string;
  language?: string | null;
  raw?: string | null;
  fields: PostmanKeyValue[];
}

export interface PostmanAuthSummary {
  authType: string;
  inherited: boolean;
  details: PostmanKeyValue[];
}

export interface PostmanRequestItem {
  id: string;
  name: string;
  method: string;
  url: string;
  pathVariables?: PostmanKeyValue[];
  queryParams: PostmanKeyValue[];
  headers: PostmanKeyValue[];
  body: PostmanBodySummary;
  description?: string | null;
  auth?: PostmanAuthSummary | null;
  sourceRelPath: string;
}

export interface PostmanFolderNode {
  name: string;
  folders: PostmanFolderNode[];
  requests: PostmanRequestItem[];
}

export interface PostmanCollection {
  name: string;
  sourceRelPath: string;
  folders: PostmanFolderNode[];
  requests: PostmanRequestItem[];
  requestCount: number;
}

export interface PostmanEnvironmentVar {
  key: string;
  value: string;
  enabled: boolean;
  varType: string;
  redacted: boolean;
}

export interface PostmanEnvironment {
  name: string;
  sourceRelPath: string;
  values: PostmanEnvironmentVar[];
}

export interface PostmanFileIssue {
  sourceRelPath: string;
  reason: string;
  canOpenInEditor: boolean;
}

export interface PostmanWorkspaceData {
  workspaceRoot: string;
  linkedFolder?: string | null;
  status: PostmanConnectionStatus;
  errorMessage?: string | null;
  collections: PostmanCollection[];
  environments: PostmanEnvironment[];
  issues: PostmanFileIssue[];
  scannedAtMs: number;
}

export type KanbanColumnId = "backlog" | "in_progress" | "review" | "done";
export type KanbanPriority = "low" | "medium" | "high";

export interface KanbanCard {
  id: string;
  title: string;
  description: string;
  column: KanbanColumnId;
  priority: KanbanPriority;
  tags: string[];
  filePath?: string | null;
  sourceIssueId?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface KanbanBoard {
  cards: KanbanCard[];
}

export interface KanbanImportResult {
  board: KanbanBoard;
  importedCount: number;
}

export interface WikiPageSummary {
  relPath: string;
  title: string;
  folder: string;
}

export interface WikiPageContent {
  relPath: string;
  title: string;
  content: string;
}

export interface SshProfile {
  id: string;
  name: string;
  host: string;
  user: string;
  port: number;
  identityFile?: string | null;
  source: "ssh_config" | "workspace" | string;
}

export interface DockerContainer {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  ports: string;
}

export interface DockerWorkspaceStatus {
  dockerAvailable: boolean;
  daemonRunning: boolean;
  hasDockerfile: boolean;
  composeFile?: string | null;
  containers: DockerContainer[];
  detail: string;
}

export interface WorktreeInfo {
  path: string;
  head: string;
  branch: string;
  isMain: boolean;
}

export type DbEngine = "sqlite" | "postgres" | "mysql" | "redis";

export interface DbConnection {
  id: string;
  name: string;
  engine: DbEngine | string;
  target: string;
  source: "workspace" | "discovered" | string;
  host?: string;
  port?: number | null;
  database?: string;
  username?: string;
  password?: string;
}

export interface DbQueryResult {
  columns: string[];
  rows: string[][];
  rawOutput: string;
  rowCount: number;
  elapsedMs: number;
}

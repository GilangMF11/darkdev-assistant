import type { AiConfig, RoleAiProfile, SquadIssue, SquadRole } from "../types";

export interface EffectiveProfile {
  provider: string;
  model: string;
  providerInherited: boolean;
  modelInherited: boolean;
}

/**
 * Resolves the effective provider/model for a role, mirroring the backend rules:
 * explicit role override wins, otherwise the global AI config applies at runtime.
 */
export function resolveEffectiveProfile(
  role: SquadRole,
  roleAi: Record<string, RoleAiProfile> | null | undefined,
  cfg: AiConfig | null
): EffectiveProfile {
  const entry = roleAi?.[role] ?? {};
  const providerOverride = (entry.provider ?? "").trim().toLowerCase();
  const modelOverride = (entry.model ?? "").trim();
  const provider =
    providerOverride || (cfg?.llmProvider ?? "").trim().toLowerCase() || "gemini";
  const globalModel = (provider === "gemini" ? cfg?.geminiModel : cfg?.llmModel)?.trim() ?? "";
  return {
    provider,
    model: modelOverride || globalModel,
    providerInherited: !providerOverride,
    modelInherited: !modelOverride,
  };
}

export interface ParsedAskMention {
  role: SquadRole;
  question: string;
  mentioned: boolean;
}

export interface ParsedDecisionEntry {
  timestamp: string;
  role: SquadRole;
  question: string;
  answer: string;
  handoffNote?: string;
}

const MENTION_ALIASES: Record<string, SquadRole> = {
  pm: "pm",
  ui_ux: "ui_ux",
  design: "ui_ux",
  architect: "architect",
  engineer: "engineer",
  dev: "engineer",
  reviewer: "reviewer",
  qa: "qa",
};

const MENTION_PREFIX_RE = /^@(pm|ui_ux|design|architect|engineer|dev|reviewer|qa)(?:\s+([\s\S]*))?$/i;

/**
 * Parses an optional leading `@role` mention (including `@design` -> `ui_ux`, `@dev` -> `engineer`)
 * and strips the prefix from the question sent to the backend.
 */
export function parseAskMention(raw: string, fallbackRole: SquadRole): ParsedAskMention {
  const trimmed = raw.trim();
  const match = trimmed.match(MENTION_PREFIX_RE);
  const rawKey = match?.[1];
  if (!match || !rawKey) {
    return { role: fallbackRole, question: trimmed, mentioned: false };
  }
  const key = rawKey.toLowerCase();
  const role = MENTION_ALIASES[key] ?? fallbackRole;
  const rest = (match[2] ?? "").trim();
  return { role, question: rest, mentioned: true };
}

/**
 * Hydrates chronological chat entries directly from `.darkdev/squad/<slug>/decisions.md`.
 * ponytail: hydrate chat thread directly from decisions.md
 */
export function parseDecisionsHistory(decisionsMd: string): ParsedDecisionEntry[] {
  if (!decisionsMd || !decisionsMd.trim()) return [];
  const normalized = decisionsMd.replace(/\r\n/g, "\n");
  const entries: ParsedDecisionEntry[] = [];
  const headerRe = /^## \[([^\]]+)\]\s+@([a-z_]+)\s*$/gm;
  const matches = Array.from(normalized.matchAll(headerRe));

  for (let i = 0; i < matches.length; i++) {
    const m = matches[i];
    if (!m) continue;
    const nextMatch = matches[i + 1];
    const start = (m.index ?? 0) + m[0].length;
    const end = nextMatch?.index ?? normalized.length;
    const timestamp = (m[1] ?? "").trim();
    const rawRole = (m[2] ?? "").toLowerCase();
    const role = MENTION_ALIASES[rawRole];
    if (!role) continue;

    const block = normalized.slice(start, end).trim();
    const qMatch = block.match(/\*\*Pertanyaan:\*\*\s*([\s\S]*?)\n+\*\*Jawaban:\*\*\s*\n([\s\S]*)$/);
    if (!qMatch) continue;

    const question = (qMatch[1] ?? "").trim();
    let answerBody = (qMatch[2] ?? "").trim();
    let handoffNote: string | undefined;

    const handoffMatch = answerBody.match(
      /\n>\s*\*\*(?:Auto-Handoff|Handoff Maju|Loop Revisi):\*\*\s*(.+)\s*$/
    );
    if (handoffMatch && handoffMatch[1]) {
      handoffNote = handoffMatch[1].trim();
      answerBody = answerBody.slice(0, handoffMatch.index).trim();
    }
    answerBody = answerBody.replace(/\n---\s*$/, "").trim();

    if (question || answerBody) {
      entries.push({ timestamp, role, question, answer: answerBody, handoffNote });
    }
  }
  return entries;
}

/**
 * Formats `issues.json` entries into standard Markdown so the Issues tab renders
 * with the exact same `.md` view layout and typography as Role Artifacts and Decisions.
 */
export function formatIssuesAsMarkdown(title: string, issues: SquadIssue[]): string {
  if (issues.length === 0) return "";
  const openCount = issues.filter((i) => i.status === "open").length;
  const resolvedCount = issues.length - openCount;
  const summary =
    openCount === 0
      ? `> **Status:** Semua temuan (${issues.length}) telah terselesaikan.`
      : `> **Status:** ${openCount} terbuka · ${resolvedCount} selesai (total ${issues.length} temuan).`;

  const sections = issues.map((iss) => {
    const meta = `**Reporter:** \`@${iss.reporterRole}\` · **Severity:** \`${iss.severity}\` · **Status:** \`${iss.status}\``;
    const detail = (iss.detail ?? "").trim() || "_Tidak ada detail tambahan._";
    return `## ${iss.id} · ${iss.title}\n\n${meta}\n\n${detail}`;
  });

  return `# Issues Log — ${title}\n\n${summary}\n\n---\n\n${sections.join("\n\n---\n\n")}\n`;
}

export type ProviderStatusKind = "ready" | "needs_auth" | "missing" | "checking";

export interface ProviderStatusInfo {
  state: ProviderStatusKind;
  label: string;
}

export interface ProviderRuntimeStatusMap {
  antigravity?: ProviderStatusInfo;
  copilot?: ProviderStatusInfo;
  commandcode?: ProviderStatusInfo;
  claude_code?: ProviderStatusInfo;
  codex?: ProviderStatusInfo;
  gemini_cli?: ProviderStatusInfo;
}

export interface ProviderModelOption {
  id: string;
  label: string;
}

const PROVIDER_PRESET_MODELS: Record<string, ReadonlyArray<ProviderModelOption>> = {
  gemini: [
    { id: "gemini-3.8-flash", label: "gemini-3.8-flash" },
    { id: "gemini-2.5-flash", label: "gemini-2.5-flash" },
    { id: "gemini-2.5-pro", label: "gemini-2.5-pro" },
    { id: "gemini-2.0-flash", label: "gemini-2.0-flash" },
  ],
  openai: [
    { id: "gpt-5", label: "gpt-5" },
    { id: "gpt-4o", label: "gpt-4o" },
    { id: "gpt-4o-mini", label: "gpt-4o-mini" },
    { id: "o3-mini", label: "o3-mini" },
  ],
  anthropic: [
    { id: "claude-sonnet-4-5", label: "claude-sonnet-4-5" },
    { id: "claude-3-7-sonnet-latest", label: "claude-3-7-sonnet-latest" },
    { id: "claude-3-5-sonnet-latest", label: "claude-3-5-sonnet-latest" },
    { id: "claude-3-5-haiku-latest", label: "claude-3-5-haiku-latest" },
  ],
  ollama: [
    { id: "llama3.2", label: "llama3.2" },
    { id: "qwen2.5-coder", label: "qwen2.5-coder" },
    { id: "deepseek-r1", label: "deepseek-r1" },
    { id: "mistral", label: "mistral" },
  ],
  copilot: [
    { id: "claude-sonnet-4.5", label: "claude-sonnet-4.5" },
    { id: "gpt-5", label: "gpt-5" },
    { id: "gpt-4.1", label: "gpt-4.1" },
    { id: "claude-3.7-sonnet", label: "claude-3.7-sonnet" },
    { id: "o3-mini", label: "o3-mini" },
  ],
  claude_code: [
    { id: "claude-sonnet-4-6", label: "claude-sonnet-4-6" },
    { id: "claude-opus-4-6", label: "claude-opus-4-6" },
    { id: "claude-haiku-4-5", label: "claude-haiku-4-5" },
  ],
  codex: [
    { id: "o4-mini", label: "o4-mini" },
    { id: "o3", label: "o3" },
    { id: "gpt-4.1", label: "gpt-4.1" },
    { id: "codex-mini-latest", label: "codex-mini-latest" },
  ],
  gemini_cli: [
    { id: "gemini-2.5-pro", label: "gemini-2.5-pro" },
    { id: "gemini-2.5-flash", label: "gemini-2.5-flash" },
    { id: "gemini-2.0-flash", label: "gemini-2.0-flash" },
  ],
};

export function getProviderModelOptions(
  provider: string,
  dynamicModels?: Partial<Record<string, ReadonlyArray<ProviderModelOption>>> | null
): ProviderModelOption[] {
  const key = provider.trim().toLowerCase();
  const dynamic = dynamicModels?.[key];
  const source = dynamic && dynamic.length > 0 ? dynamic : PROVIDER_PRESET_MODELS[key] ?? [];
  const seen = new Set<string>();
  const out: ProviderModelOption[] = [];
  for (const item of source) {
    const id = item.id.trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    out.push({ id, label: item.label?.trim() || id });
  }
  return out;
}

export function resolveProviderConfigStatus(
  provider: string,
  aiConfig?: Partial<AiConfig> | null,
  runtimeStatuses?: ProviderRuntimeStatusMap | null
): ProviderStatusInfo {
  const key = provider.trim().toLowerCase();
  if (key === "gemini") {
    return aiConfig?.geminiApiKey?.trim()
      ? { state: "ready", label: "Configured" }
      : { state: "needs_auth", label: "No API key" };
  }
  if (key === "openai") {
    return aiConfig?.openaiApiKey?.trim()
      ? { state: "ready", label: "Configured" }
      : { state: "needs_auth", label: "No API key" };
  }
  if (key === "anthropic") {
    return aiConfig?.anthropicApiKey?.trim()
      ? { state: "ready", label: "Configured" }
      : { state: "needs_auth", label: "No API key" };
  }
  if (key === "ollama") {
    return { state: "ready", label: "Local" };
  }
  if (key === "antigravity") {
    return runtimeStatuses?.antigravity ?? { state: "checking", label: "Checking" };
  }
  if (key === "copilot") {
    return runtimeStatuses?.copilot ?? { state: "checking", label: "Checking" };
  }
  if (key === "commandcode") {
    return runtimeStatuses?.commandcode ?? { state: "checking", label: "Checking" };
  }
  if (key === "claude_code") {
    return runtimeStatuses?.claude_code ?? { state: "checking", label: "Checking" };
  }
  if (key === "codex") {
    return runtimeStatuses?.codex ?? { state: "checking", label: "Checking" };
  }
  if (key === "gemini_cli") {
    return runtimeStatuses?.gemini_cli ?? { state: "checking", label: "Checking" };
  }
  return { state: "missing", label: "Unknown" };
}

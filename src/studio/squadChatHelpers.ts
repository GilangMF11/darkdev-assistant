import type { SquadRole } from "../types";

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

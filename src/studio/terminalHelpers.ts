// ponytail: pure terminal helper functions (0 DOM/Tauri imports, directly runnable by Node test runner)
import type { TerminalLinkMatch } from "../types";

export interface DangerousCheckResult {
  dangerous: boolean;
  reason: string | null;
}

export interface TerminalFindMatch {
  row: number;
  col: number;
  length: number;
}

const DANGEROUS_PATTERNS: Array<{ re: RegExp; reason: string }> = [
  {
    re: /\brm\s+(?:-[a-zA-Z]*r[a-zA-Z]*f[a-zA-Z]*|-[a-zA-Z]*f[a-zA-Z]*r[a-zA-Z]*|-r\s+-f|-f\s+-r)\s+(?:\/(?:\s|$|\*)|~(?:\/|\s|$)|\$HOME(?:\/|\s|$)|\.\.(?:\/|\s|$)|\*(?:\s|$))/i,
    reason: "Menghapus direktori kritis secara rekursif (rm -rf).",
  },
  {
    re: /\bgit\s+reset\s+--hard\b/i,
    reason: "Membuang seluruh perubahan lokal secara permanen (git reset --hard).",
  },
  {
    re: /\bgit\s+push\b[^\n;|&]*(?:\s--force(?:\s|$)|\s-f(?:\s|$))/i,
    reason: "Menimpa riwayat remote branch secara paksa (git push --force / -f).",
  },
  {
    re: /\bmkfs(?:\.[a-z0-9]+)?\b/i,
    reason: "Memformat filesystem / partisi disk (mkfs).",
  },
  {
    re: /\bdd\s+if=/i,
    reason: "Menulis langsung ke perangkat/disk mentah (dd if=).",
  },
  {
    re: /\bDROP\s+(?:DATABASE|TABLE)\b/i,
    reason: "Menghapus database atau tabel permanen (DROP DATABASE/TABLE).",
  },
];

export function detectDangerousCommand(input: string): DangerousCheckResult {
  const trimmed = input.trim();
  if (!trimmed) return { dangerous: false, reason: null };
  for (const rule of DANGEROUS_PATTERNS) {
    if (rule.re.test(trimmed)) {
      return { dangerous: true, reason: rule.reason };
    }
  }
  return { dangerous: false, reason: null };
}

export function stripAnsiCodes(raw: string): string {
  return raw
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "")
    .replace(/\r/g, "");
}

export function hasTerminalErrorIndicator(raw: string): boolean {
  const clean = stripAnsiCodes(raw);
  return /(?:\berror(?:\[[^\]]+\])?:|ERR!|\bFAILED\b|Traceback|panic:)/i.test(clean);
}

export function resolveWorkspaceRelativePath(
  rawFilePath: string,
  workspaceRoot: string,
  tabCwd?: string
): string {
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "");
  const file = norm(rawFilePath);
  const ws = norm(workspaceRoot);

  if (file.startsWith("/") || /^[A-Za-z]:\//.test(file)) {
    if (ws && (file === ws || file.startsWith(`${ws}/`))) {
      return file.slice(ws.length).replace(/^\/+/, "");
    }
    return file;
  }

  let combined = file;
  if (tabCwd && ws) {
    const cwd = norm(tabCwd);
    if (cwd.startsWith(`${ws}/`)) {
      const subDir = cwd.slice(ws.length + 1);
      if (subDir) combined = `${subDir}/${file}`;
    }
  }

  const stack: string[] = [];
  for (const part of combined.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") {
      if (stack.length > 0) stack.pop();
    } else {
      stack.push(part);
    }
  }
  return stack.join("/");
}

export function redactSensitiveOutput(raw: string): string {
  let clean = stripAnsiCodes(raw);
  clean = clean.replace(/(Bearer\s+)[A-Za-z0-9._~+/=-]{8,}/gi, "$1[REDACTED]");
  clean = clean.replace(
    /\b(sk-[A-Za-z0-9_-]{12,}|AIza[0-9A-Za-z_-]{20,}|gh[pousr]_[A-Za-z0-9]{16,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{12,}|AKIA[0-9A-Z]{16})\b/g,
    "[REDACTED]"
  );
  clean = clean.replace(
    /\b([A-Z0-9_]*(?:API_KEY|SECRET|TOKEN|PASSWORD|PASSWD|PRIVATE_KEY)\s*[=:]\s*)(["']?)[^\s"']{6,}\2/gi,
    "$1[REDACTED]"
  );
  return clean;
}

const URL_RE = /https?:\/\/[^\s<>"'`)\]}]+/g;
const FILE_LINK_RE =
  /(?:^|[\s([{"'`])((?:\/|\.{1,2}\/|[A-Za-z0-9_@.-]+\/)[A-Za-z0-9_@./-]+\.[A-Za-z0-9]{1,10}(?::(\d+)(?::(\d+))?)?)/g;

export function extractTerminalLinks(line: string): TerminalLinkMatch[] {
  const matches: TerminalLinkMatch[] = [];
  const occupied: Array<[number, number]> = [];

  URL_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = URL_RE.exec(line)) !== null) {
    const raw = m[0];
    const trimmed = raw.replace(/[.,;:!?]+$/, "");
    if (!trimmed) continue;
    const start = m.index;
    const end = start + trimmed.length;
    occupied.push([start, end]);
    matches.push({
      kind: "url",
      text: trimmed,
      startCol: start + 1,
      endCol: end,
    });
  }

  FILE_LINK_RE.lastIndex = 0;
  while ((m = FILE_LINK_RE.exec(line)) !== null) {
    const token = m[1];
    if (!token) continue;
    const tokenOffset = m[0].indexOf(token);
    const start = m.index + tokenOffset;
    const end = start + token.length;
    if (occupied.some(([s, e]) => start < e && end > s)) continue;
    const lineNum = m[2] ? Number(m[2]) : undefined;
    const colNum = m[3] ? Number(m[3]) : undefined;
    const filePath = token.replace(/:\d+(?::\d+)?$/, "");
    matches.push({
      kind: "file",
      text: token,
      startCol: start + 1,
      endCol: end,
      filePath,
      line: Number.isFinite(lineNum) ? lineNum : undefined,
      col: Number.isFinite(colNum) ? colNum : undefined,
    });
  }

  matches.sort((a, b) => a.startCol - b.startCol);
  return matches;
}

// ponytail: passive OSC 7 CWD tracking without injecting custom shell RC hooks
const OSC7_RE = /\x1b\]7;file:\/\/[^/\x07\x1b]*(\/[^\x07\x1b]*)(?:\x07|\x1b\\)/g;

export function parseOsc7Cwd(chunk: string): string | null {
  OSC7_RE.lastIndex = 0;
  let lastPath: string | null = null;
  let m: RegExpExecArray | null;
  while ((m = OSC7_RE.exec(chunk)) !== null) {
    const rawPath = m[1];
    if (!rawPath) continue;
    try {
      lastPath = decodeURIComponent(rawPath);
    } catch {
      lastPath = rawPath;
    }
  }
  return lastPath;
}

// ponytail: ~20-line in-place buffer search avoiding @xterm/addon-search dependency
export function findMatchesInLines(lines: string[], query: string): TerminalFindMatch[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [];
  const results: TerminalFindMatch[] = [];
  for (let row = 0; row < lines.length; row++) {
    const hay = (lines[row] ?? "").toLowerCase();
    let from = 0;
    while (from <= hay.length - needle.length) {
      const idx = hay.indexOf(needle, from);
      if (idx === -1) break;
      results.push({ row, col: idx, length: needle.length });
      from = idx + Math.max(1, needle.length);
    }
  }
  return results;
}

export function formatDurationSeconds(ms: number): string {
  const totalSec = Math.max(1, Math.round(ms / 1000));
  if (totalSec < 60) return `${totalSec}d`;
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return secs > 0 ? `${mins}m ${secs}d` : `${mins}m`;
}

export function getXtermTheme(studioTheme: string) {
  const base = {
    foreground: "#ededed",
    cursorAccent: "#0f0f10",
    selectionBackground: "rgba(148, 163, 184, 0.28)",
    black: "#1e293b",
    red: "#f87171",
    green: "#34d399",
    yellow: "#fbbf24",
    blue: "#60a5fa",
    magenta: "#c084fc",
    cyan: "#22d3ee",
    white: "#e2e8f0",
    brightBlack: "#64748b",
    brightRed: "#fca5a5",
    brightGreen: "#6ee7b7",
    brightYellow: "#fde68a",
    brightBlue: "#93c5fd",
    brightMagenta: "#d8b4fe",
    brightCyan: "#67e8f9",
    brightWhite: "#f8fafc",
  };

  switch (studioTheme) {
    case "matrix-emerald":
      return { ...base, background: "#0d1210", cursorAccent: "#0d1210", cursor: "#4cc38a" };
    case "synthwave-violet":
      return { ...base, background: "#101016", cursorAccent: "#101016", cursor: "#a89ee0" };
    case "amber-forge":
      return { ...base, background: "#12100e", cursorAccent: "#12100e", cursor: "#d49b54" };
    default:
      return { ...base, background: "#0f0f10", cursorAccent: "#0f0f10", cursor: "#ededed" };
  }
}

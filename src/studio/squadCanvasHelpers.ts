// ponytail: pure Canvas helpers (CSP injection, Anti-AI-Slop regex audit, mode badge) with 0 external dependencies.

export type CanvasViewport = "desktop" | "tablet" | "mobile";

export type SlopRuleId =
  | "emoji-label"
  | "cliche-copy"
  | "off-theme-glow"
  | "decorative-motion"
  | "placeholder-copy";

export interface SlopWarning {
  rule: SlopRuleId;
  label: string;
  snippet: string;
}

export interface CanvasModeBadge {
  label: string;
  title: string;
  isMcp: boolean;
  isFigcraft?: boolean;
}

export const CANVAS_VIEWPORTS: Record<
  CanvasViewport,
  { label: string; width: string; readout: string }
> = {
  desktop: { label: "Desktop", width: "100%", readout: "100%" },
  tablet: { label: "Tablet", width: "768px", readout: "768px" },
  mobile: { label: "Mobile", width: "390px", readout: "390px" },
};

export const CANVAS_CSP_CONTENT =
  "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:; font-src data:;";

const CANVAS_CSP_META = `<meta http-equiv="Content-Security-Policy" content="${CANVAS_CSP_CONTENT}">`;

/**
 * Strips HTML comments, `<base>`, and existing CSP tags, then injects a strict
 * Content-Security-Policy so `02_design_preview.html` cannot bypass CSP via comments
 * or load external scripts/styles.
 */
export function prepareSandboxedCanvasHtml(rawHtml: string): string {
  const cleaned = rawHtml
    .replace(/<!--[\s\S]*?-->/g, "")
    .replace(/<base\b[^>]*>/gi, "")
    .replace(/<meta\b[^>]*http-equiv\s*=\s*["']?content-security-policy["']?[^>]*>/gi, "")
    .trim();

  if (!cleaned) {
    return `<!DOCTYPE html><html><head>${CANVAS_CSP_META}</head><body></body></html>`;
  }

  if (/<head\b[^>]*>/i.test(cleaned)) {
    return cleaned.replace(/<head\b[^>]*>/i, (match) => `${match}\n${CANVAS_CSP_META}`);
  }
  if (/<html\b[^>]*>/i.test(cleaned)) {
    return cleaned.replace(
      /<html\b[^>]*>/i,
      (match) => `${match}\n<head>${CANVAS_CSP_META}</head>`
    );
  }
  return `<!DOCTYPE html><html><head>${CANVAS_CSP_META}</head><body>${cleaned}</body></html>`;
}

function stripStylesScriptsAndTags(html: string): string {
  return html
    .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, " ")
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function compactSnippet(raw: string, maxLen = 64): string {
  const s = raw.replace(/\s+/g, " ").trim();
  return s.length <= maxLen ? s : `${s.slice(0, maxLen - 1)}…`;
}

/**
 * Lightweight static Anti-AI-Slop audit covering the 5 advisory PRD AC-7 indicators.
 * ponytail: pemeriksaan Anti-AI-Slop menggunakan pure TypeScript regex pada sumber HTML tanpa AST/HTML parser pihak ketiga.
 */
export function analyzeAntiSlop(html: string, activeTheme?: string): SlopWarning[] {
  if (!html || !html.trim()) return [];
  const warnings: SlopWarning[] = [];
  const seen = new Set<SlopRuleId>();

  const pushOnce = (rule: SlopRuleId, label: string, snippet: string) => {
    if (seen.has(rule) || warnings.length >= 10) return;
    seen.add(rule);
    warnings.push({ rule, label, snippet: compactSnippet(snippet) });
  };

  // 1. emoji-label: decorative emoji inside button, link, tab, or nav text
  const interactiveRe =
    /<(button|a|nav)\b[^>]*>([\s\S]*?)<\/\1>|<[a-z0-9-]+\b[^>]*role\s*=\s*["']tab["'][^>]*>([\s\S]*?)<\/[a-z0-9-]+>/gi;
  let m: RegExpExecArray | null;
  while ((m = interactiveRe.exec(html)) !== null) {
    const innerText = (m[2] ?? m[3] ?? "").replace(/<[^>]+>/g, " ").trim();
    if (/\p{Extended_Pictographic}/u.test(innerText)) {
      pushOnce("emoji-label", "Emoji dekoratif pada tombol/navigasi/tab", innerText);
      break;
    }
  }

  const visibleText = stripStylesScriptsAndTags(html);

  // 2. cliche-copy: "New ✨", "AI Powered", "Magic", "Supercharged", etc.
  const clicheMatch = visibleText.match(
    /(?:new\s*✨|\b(?:ai[\s-]*powered|supercharged|magic|next-gen|unlock the power)\b)/iu
  );
  if (clicheMatch) {
    pushOnce("cliche-copy", "Badge atau copy klise generik AI", clicheMatch[0]);
  }

  // 3. off-theme-glow: generic purple-neon gradient/glow (exempt when activeTheme is synthwave-violet)
  if (activeTheme !== "synthwave-violet") {
    const glowMatch = html.match(
      /(?:(?:from|via|to)-(?:purple|fuchsia|violet)-\d{3}|#(?:a855f7|c026d3|9333ea|d946ef)\b|box-shadow\s*:[^;{}]*rgba\(\s*(?:168|139|192|217)\s*,)/i
    );
    if (glowMatch) {
      pushOnce("off-theme-glow", "Gradien atau glow ungu-neon di luar tema aktif", glowMatch[0]);
    }
  }

  // 4. decorative-motion: animate-pulse / animate-bounce outside loading/skeleton elements
  const motionTagRe = /<[^>]*\b(animate-pulse|animate-bounce)\b[^>]*>/gi;
  while ((m = motionTagRe.exec(html)) !== null) {
    const tag = m[0];
    if (!/\b(skeleton|loading|loader)\b/i.test(tag)) {
      pushOnce(
        "decorative-motion",
        "Animasi pulse/bounce dekoratif di luar loading skeleton",
        m[1] ?? tag
      );
      break;
    }
  }

  // 5. placeholder-copy: Lorem ipsum / Sample text / Card Title 1
  const placeholderMatch = visibleText.match(
    /\b(?:lorem ipsum|dolor sit amet|sample text|card title\s*\d+|placeholder text)\b/i
  );
  if (placeholderMatch) {
    pushOnce("placeholder-copy", "Teks placeholder generik (Lorem ipsum / sample)", placeholderMatch[0]);
  }

  return warnings;
}

export function formatCanvasModeBadge(
  execMode?: string | null,
  effectiveProvider?: string,
  fallbackReason?: string | null
): CanvasModeBadge {
  const mode = (execMode ?? "").trim().toLowerCase();
  if (mode === "figcraft:cli") {
    return {
      label: "FigCraft · CLI",
      title: "Artefak desain lokal (.figcraft & ekspor visual deterministik) dihasilkan via figcraft-cli.",
      isMcp: true,
      isFigcraft: true,
    };
  }
  if (mode === "figcraft:mcp") {
    return {
      label: "FigCraft · MCP",
      title: "Artefak desain lokal (.figcraft) dihasilkan melalui FigCraft MCP.",
      isMcp: true,
      isFigcraft: true,
    };
  }
  if (mode.startsWith("mcp:")) {
    const prov = mode.slice(4) || effectiveProvider || "agent";
    return {
      label: `MCP · ${prov}`,
      title: `Dijalankan dengan dukungan Design MCP pada provider ${prov}.`,
      isMcp: true,
    };
  }
  if (mode === "local_canvas_fallback") {
    const reasonSuffix = fallbackReason?.trim() ? ` Alasan: ${fallbackReason.trim()}` : "";
    return {
      label: "Local Canvas",
      title: `Berjalan tanpa Design MCP / FigCraft (fallback otomatis).${reasonSuffix} Menggunakan token workspace & skill unslop.`,
      isMcp: false,
    };
  }
  const provNote = effectiveProvider ? ` (${effectiveProvider})` : "";
  return {
    label: "Local Canvas",
    title: `Berjalan tanpa Design MCP${provNote}. Menggunakan token workspace & skill unslop.`,
    isMcp: false,
  };
}

export const FIGCRAFT_PREVIEW_CSP =
  "default-src 'none'; style-src 'unsafe-inline'; img-src data:;";

const VALID_PNG_DATA_URI_RE = /^data:image\/png;base64,[A-Za-z0-9+/=\s]+$/;

/**
 * Wraps an exported FigCraft SVG or PNG data URI in a strictly sandboxed HTML document
 * (no scripts, no external network/fonts) suitable for `<iframe sandbox="">`.
 */
export function prepareSandboxedFigcraftDoc(content: string, mime?: string | null): string {
  const cspMeta = `<meta http-equiv="Content-Security-Policy" content="${FIGCRAFT_PREVIEW_CSP}">`;
  const style =
    "<style>*{box-sizing:border-box;margin:0;padding:0}html,body{width:100%;height:100%;background:#020617;color:#94a3b8;font-family:sans-serif;font-size:12px;display:flex;align-items:center;justify-content:center;overflow:auto;padding:12px}svg,img{max-width:100%;height:auto;display:block;border-radius:6px}</style>";
  const isPng = (mime ?? "").toLowerCase() === "image/png" || content.startsWith("data:image/png");
  if (isPng) {
    const trimmed = content.trim();
    if (!VALID_PNG_DATA_URI_RE.test(trimmed)) {
      return `<!DOCTYPE html><html><head>${cspMeta}${style}</head><body><p>Pratinjau PNG tidak valid.</p></body></html>`;
    }
    return `<!DOCTYPE html><html><head>${cspMeta}${style}</head><body><img src="${trimmed}" alt="Pratinjau render FigCraft" /></body></html>`;
  }
  const cleanedSvg = content
    .replace(/<!--[\s\S]*?-->/g, "")
    .replace(/<base\b[^>]*>/gi, "")
    .replace(/<meta\b[^>]*http-equiv\s*=\s*["']?content-security-policy["']?[^>]*>/gi, "")
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, "")
    .replace(/\son[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)/gi, "");
  return `<!DOCTYPE html><html><head>${cspMeta}${style}</head><body>${cleanedSvg}</body></html>`;
}

export interface LoopbackUrlValidation {
  valid: boolean;
  url?: string;
  error?: string;
}

/**
 * Strictly validates an optional FigCraft Live Loopback URL.
 * Only allows `http://127.0.0.1:<port>` or `http://localhost:<port>` with no userinfo.
 */
export function validateFigcraftLoopbackUrl(
  raw: string,
  currentOrigin?: string
): LoopbackUrlValidation {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { valid: true, url: "" };
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return {
      valid: false,
      error: "URL tidak valid. Gunakan format http://127.0.0.1:<port> atau http://localhost:<port>.",
    };
  }
  if (parsed.protocol !== "http:") {
    return {
      valid: false,
      error: "Hanya protokol http:// loopback lokal yang diizinkan.",
    };
  }
  if (parsed.username || parsed.password) {
    return {
      valid: false,
      error: "URL loopback tidak boleh mengandung kredensial (user@).",
    };
  }
  const host = parsed.hostname.toLowerCase();
  if (host !== "127.0.0.1" && host !== "localhost") {
    return {
      valid: false,
      error: "Hanya host loopback 127.0.0.1 atau localhost yang diizinkan.",
    };
  }
  const portNum = Number(parsed.port);
  if (!parsed.port || !Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
    return {
      valid: false,
      error: "Port eksplisit (1–65535) wajib dicantumkan pada URL loopback.",
    };
  }
  if (currentOrigin && parsed.origin === currentOrigin) {
    return {
      valid: false,
      error: "URL loopback tidak boleh menunjuk ke origin Darkdev Studio sendiri.",
    };
  }
  return { valid: true, url: parsed.toString() };
}

export interface FigcraftLiveStatusBadge {
  label: string;
  tone: "ok" | "neutral" | "warn" | "err";
}

export function formatFigcraftLiveStatus(
  status: string,
  updatedAtMs?: number
): FigcraftLiveStatusBadge {
  const normalized = (status || "").trim().toLowerCase();
  const timeSuffix =
    updatedAtMs && updatedAtMs > 0
      ? ` · ${new Date(updatedAtMs).toLocaleTimeString([], {
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
        })}`
      : "";
  switch (normalized) {
    case "ready":
    case "active":
      return { label: `Live Sync: Aktif${timeSuffix}`, tone: "ok" };
    case "exporting":
      return { label: "Live Sync: Mengekspor...", tone: "warn" };
    case "error":
      return { label: "Live Sync: Gagal ekspor", tone: "err" };
    case "paused":
      return { label: "Live Sync: Jeda", tone: "neutral" };
    default:
      return { label: "Live Sync: Offline", tone: "neutral" };
  }
}

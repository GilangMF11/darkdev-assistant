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
  effectiveProvider?: string
): CanvasModeBadge {
  const mode = (execMode ?? "").trim().toLowerCase();
  if (mode.startsWith("mcp:")) {
    const prov = mode.slice(4) || effectiveProvider || "agent";
    return {
      label: `MCP · ${prov}`,
      title: `Dijalankan dengan dukungan Design MCP pada provider ${prov}.`,
      isMcp: true,
    };
  }
  if (mode === "local_canvas_fallback") {
    return {
      label: "Local Canvas",
      title:
        "Berjalan tanpa Design MCP (server MCP tidak terkonfigurasi atau tidak terjangkau). Menggunakan token workspace & skill unslop.",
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

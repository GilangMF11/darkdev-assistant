/**
 * Lightweight zero-dependency syntax highlighter for Darkdev Studio editor.
 * Preserves exact character widths and line breaks so it aligns 1:1 with a transparent textarea overlay.
 */

export function detectLanguage(filePath: string | null): string {
  if (!filePath) return "Plain Text";
  const ext = filePath.split(".").pop()?.toLowerCase() ?? "";
  const map: Record<string, string> = {
    rs: "Rust",
    ts: "TypeScript",
    tsx: "TSX",
    js: "JavaScript",
    jsx: "JSX",
    mjs: "JavaScript",
    cjs: "JavaScript",
    json: "JSON",
    html: "HTML",
    htm: "HTML",
    css: "CSS",
    md: "Markdown",
    toml: "TOML",
    yaml: "YAML",
    yml: "YAML",
    sh: "Shell",
    zsh: "Shell",
    bash: "Shell",
    py: "Python",
    go: "Go",
  };
  return map[ext] ?? "Plain Text";
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

const KEYWORDS_BY_LANG: Record<string, Set<string>> = {
  Rust: new Set([
    "fn", "pub", "let", "mut", "const", "static", "struct", "enum", "impl", "trait",
    "use", "mod", "crate", "super", "self", "Self", "match", "if", "else", "for",
    "while", "loop", "in", "break", "continue", "return", "async", "await", "move",
    "ref", "type", "where", "as", "unsafe", "extern", "true", "false", "Some", "None",
    "Ok", "Err",
  ]),
  TypeScript: new Set([
    "import", "export", "from", "default", "const", "let", "var", "function", "async",
    "await", "return", "if", "else", "for", "while", "switch", "case", "break",
    "continue", "try", "catch", "finally", "throw", "new", "class", "extends",
    "implements", "interface", "type", "enum", "public", "private", "protected",
    "readonly", "typeof", "keyof", "in", "of", "as", "void", "null", "undefined",
    "true", "false",
  ]),
  Python: new Set([
    "def", "class", "import", "from", "as", "return", "if", "elif", "else", "for",
    "while", "in", "not", "and", "or", "is", "try", "except", "finally", "raise",
    "with", "yield", "async", "await", "lambda", "pass", "break", "continue",
    "True", "False", "None",
  ]),
  Shell: new Set([
    "if", "then", "else", "elif", "fi", "for", "do", "done", "while", "case", "esac",
    "function", "return", "export", "local", "echo", "exit", "set", "true", "false",
  ]),
};

function getKeywords(lang: string): Set<string> | null {
  if (lang === "TSX" || lang === "JavaScript" || lang === "JSX") {
    return KEYWORDS_BY_LANG.TypeScript ?? null;
  }
  return KEYWORDS_BY_LANG[lang] ?? null;
}

export function highlightCode(source: string, filePath: string | null): string {
  const lang = detectLanguage(filePath);
  const safe = source.endsWith("\n") ? `${source} ` : source;

  if (lang === "JSON") {
    return highlightJson(safe);
  }
  if (lang === "Markdown") {
    return highlightMarkdown(safe);
  }
  if (lang === "HTML") {
    return highlightHtml(safe);
  }

  const keywords = getKeywords(lang);
  const usesHashComment = lang === "Python" || lang === "Shell" || lang === "TOML" || lang === "YAML";

  // Single-pass tokenizer so replacements never corrupt already-inserted HTML tags
  const tokenRegex = usesHashComment
    ? /(#[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/g
    : /(\/\/[^\n]*|\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?\b|\b[A-Za-z_][A-Za-z0-9_]*\b)/g;

  let out = "";
  let lastIndex = 0;

  for (const match of safe.matchAll(tokenRegex)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) {
      out += escapeHtml(safe.slice(lastIndex, idx));
    }
    const tok = match[0];
    const escaped = escapeHtml(tok);

    if (tok.startsWith("//") || tok.startsWith("/*") || (usesHashComment && tok.startsWith("#"))) {
      out += `<span class="text-slate-500 italic">${escaped}</span>`;
    } else if (tok.startsWith('"') || tok.startsWith("'") || tok.startsWith("`")) {
      out += `<span class="text-emerald-300">${escaped}</span>`;
    } else if (/^\d/.test(tok)) {
      out += `<span class="text-amber-300">${escaped}</span>`;
    } else if (keywords?.has(tok)) {
      out += `<span class="text-fuchsia-400 font-medium">${escaped}</span>`;
    } else if (/^[A-Z][A-Za-z0-9_]*$/.test(tok)) {
      out += `<span class="text-cyan-300">${escaped}</span>`;
    } else {
      out += escaped;
    }

    lastIndex = idx + tok.length;
  }

  if (lastIndex < safe.length) {
    out += escapeHtml(safe.slice(lastIndex));
  }

  return out;
}

function highlightJson(source: string): string {
  const tokenRegex = /("(?:\\.|[^"\\])*"(?=\s*:)|"(?:\\.|[^"\\])*"|\b(?:true|false|null)\b|-?\b\d+(?:\.\d+)?\b)/g;
  let out = "";
  let lastIndex = 0;

  for (const match of source.matchAll(tokenRegex)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) out += escapeHtml(source.slice(lastIndex, idx));
    const tok = match[0];
    const escaped = escapeHtml(tok);
    const after = source.slice(idx + tok.length);

    if (tok.startsWith('"') && /^\s*:/.test(after)) {
      out += `<span class="text-cyan-300">${escaped}</span>`;
    } else if (tok.startsWith('"')) {
      out += `<span class="text-emerald-300">${escaped}</span>`;
    } else if (tok === "true" || tok === "false" || tok === "null") {
      out += `<span class="text-fuchsia-400">${escaped}</span>`;
    } else {
      out += `<span class="text-amber-300">${escaped}</span>`;
    }
    lastIndex = idx + tok.length;
  }
  if (lastIndex < source.length) out += escapeHtml(source.slice(lastIndex));
  return out;
}

function highlightMarkdown(source: string): string {
  return source
    .split("\n")
    .map((line) => {
      const escaped = escapeHtml(line);
      if (/^#{1,6}\s/.test(line)) {
        return `<span class="text-cyan-300 font-semibold">${escaped}</span>`;
      }
      if (/^\s*[-*+]\s/.test(line)) {
        return `<span class="text-amber-300">${escaped.slice(0, escaped.indexOf(" "))}</span>${escaped.slice(escaped.indexOf(" "))}`;
      }
      if (line.trim().startsWith("```")) {
        return `<span class="text-fuchsia-400">${escaped}</span>`;
      }
      return escaped;
    })
    .join("\n");
}

function highlightHtml(source: string): string {
  const tokenRegex = /(<!--[\s\S]*?-->|<\/?[A-Za-z][A-Za-z0-9-]*|"(?:\\.|[^"\\])*")/g;
  let out = "";
  let lastIndex = 0;

  for (const match of source.matchAll(tokenRegex)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) out += escapeHtml(source.slice(lastIndex, idx));
    const tok = match[0];
    const escaped = escapeHtml(tok);

    if (tok.startsWith("<!--")) {
      out += `<span class="text-slate-500 italic">${escaped}</span>`;
    } else if (tok.startsWith("<")) {
      out += `<span class="text-cyan-300">${escaped}</span>`;
    } else {
      out += `<span class="text-emerald-300">${escaped}</span>`;
    }
    lastIndex = idx + tok.length;
  }
  if (lastIndex < source.length) out += escapeHtml(source.slice(lastIndex));
  return out;
}

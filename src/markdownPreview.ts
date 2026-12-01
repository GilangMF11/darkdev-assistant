/**
 * Lightweight, XSS-safe Markdown-to-HTML renderer for Darkdev Studio live preview.
 */

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function renderInline(raw: string): string {
  let s = escapeHtml(raw);
  // Inline code
  s = s.replace(
    /`([^`]+)`/g,
    '<code class="rounded bg-slate-800 px-1 py-0.5 font-mono text-[11px] text-cyan-300">$1</code>'
  );
  // Bold
  s = s.replace(/\*\*([^*]+)\*\*/g, '<strong class="font-semibold text-white">$1</strong>');
  // Italic
  s = s.replace(/\*([^*]+)\*/g, '<em class="italic text-slate-200">$1</em>');
  // Links (http/https only)
  s = s.replace(
    /\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g,
    '<a href="$2" target="_blank" rel="noreferrer" class="text-cyan-300 underline hover:text-cyan-200">$1</a>'
  );
  return s;
}

export function renderMarkdownToHtml(markdown: string): string {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const out: string[] = [];
  let inCodeBlock = false;
  let codeLines: string[] = [];
  let listType: "ul" | "ol" | null = null;

  const closeList = () => {
    if (listType === "ul") {
      out.push("</ul>");
      listType = null;
    } else if (listType === "ol") {
      out.push("</ol>");
      listType = null;
    }
  };

  for (const line of lines) {
    if (line.trim().startsWith("```")) {
      closeList();
      if (inCodeBlock) {
        out.push(
          `<pre class="my-2 overflow-x-auto rounded-lg border border-slate-800 bg-slate-900 p-2.5 font-mono text-[11px] text-emerald-200"><code>${escapeHtml(codeLines.join("\n"))}</code></pre>`
        );
        codeLines = [];
        inCodeBlock = false;
      } else {
        inCodeBlock = true;
      }
      continue;
    }

    if (inCodeBlock) {
      codeLines.push(line);
      continue;
    }

    const trimmed = line.trim();
    if (!trimmed) {
      closeList();
      continue;
    }

    if (/^---+$/.test(trimmed) || /^\*\*\*+$/.test(trimmed)) {
      closeList();
      out.push('<hr class="my-3 border-slate-800" />');
      continue;
    }

    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      closeList();
      const level = headingMatch[1]?.length ?? 1;
      const text = renderInline(headingMatch[2] ?? "");
      const cls =
        level === 1
          ? "mt-3 mb-2 border-b border-slate-800 pb-1 text-base font-bold text-cyan-200"
          : level === 2
            ? "mt-3 mb-1.5 text-sm font-bold text-cyan-300"
            : level === 3
              ? "mt-2.5 mb-1 text-xs font-semibold text-fuchsia-300"
              : "mt-2 mb-1 text-xs font-semibold text-slate-200";
      out.push(`<h${level} class="${cls}">${text}</h${level}>`);
      continue;
    }

    if (trimmed.startsWith("> ")) {
      closeList();
      out.push(
        `<blockquote class="my-2 border-l-2 border-cyan-500/60 bg-slate-900/60 px-3 py-1.5 text-slate-300">${renderInline(trimmed.slice(2))}</blockquote>`
      );
      continue;
    }

    const ulMatch = line.match(/^\s*[-*+]\s+(.+)$/);
    if (ulMatch) {
      if (listType !== "ul") {
        closeList();
        out.push('<ul class="my-1.5 list-disc space-y-1 pl-5 text-slate-200">');
        listType = "ul";
      }
      out.push(`<li>${renderInline(ulMatch[1] ?? "")}</li>`);
      continue;
    }

    const olMatch = line.match(/^\s*\d+\.\s+(.+)$/);
    if (olMatch) {
      if (listType !== "ol") {
        closeList();
        out.push('<ol class="my-1.5 list-decimal space-y-1 pl-5 text-slate-200">');
        listType = "ol";
      }
      out.push(`<li>${renderInline(olMatch[1] ?? "")}</li>`);
      continue;
    }

    closeList();
    out.push(`<p class="my-1.5 leading-relaxed text-slate-200">${renderInline(trimmed)}</p>`);
  }

  closeList();
  if (inCodeBlock && codeLines.length > 0) {
    out.push(
      `<pre class="my-2 overflow-x-auto rounded-lg border border-slate-800 bg-slate-900 p-2.5 font-mono text-[11px] text-emerald-200"><code>${escapeHtml(codeLines.join("\n"))}</code></pre>`
    );
  }

  return out.join("\n");
}

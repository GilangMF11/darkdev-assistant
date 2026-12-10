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

// ponytail: parser tabel GFM minimal in-place (tanpa library markdown eksternal)
function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|") && !trimmed.endsWith("\\|")) trimmed = trimmed.slice(0, -1);
  const cells: string[] = [];
  let cur = "";
  let inCode = false;
  for (let i = 0; i < trimmed.length; i++) {
    const ch = trimmed[i];
    if (ch === "\\" && trimmed[i + 1] === "|") {
      cur += "|";
      i++;
    } else if (ch === "`") {
      inCode = !inCode;
      cur += ch;
    } else if (ch === "|" && !inCode) {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  cells.push(cur.trim());
  return cells;
}

function parseTableAlignments(line: string): string[] | null {
  if (!line.includes("|")) return null;
  const cells = splitTableRow(line);
  if (cells.length === 0 || !cells.every((c) => /^:?-+:?$/.test(c))) return null;
  return cells.map((c) =>
    c.startsWith(":") && c.endsWith(":")
      ? "text-center"
      : c.endsWith(":")
        ? "text-right"
        : "text-left"
  );
}

function renderCodeBlock(code: string, lang: string): string {
  const safeLang = escapeHtml(lang.trim());
  const safeCode = escapeHtml(code);
  return `<div class="chat-code-block my-2 overflow-hidden rounded-lg border border-slate-800 bg-slate-950/90"><div class="flex items-center justify-between border-b border-slate-800/80 bg-slate-900/80 px-2.5 py-1"><span class="font-mono text-[10px] text-slate-400">${safeLang || "kode"}</span><button type="button" data-copy-code="1" aria-label="Salin potongan kode" title="Salin potongan kode" class="btn-neutral rounded px-1.5 py-0.5 text-[10px]">Salin Kode</button></div><pre class="overflow-x-auto p-2.5 font-mono text-[11px] leading-5 text-emerald-200"><code>${safeCode}</code></pre></div>`;
}

export function renderMarkdownToHtml(markdown: string): string {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const out: string[] = [];
  let inCodeBlock = false;
  let codeLang = "";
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

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const trimmedFence = line.trim();
    if (trimmedFence.startsWith("```")) {
      closeList();
      if (inCodeBlock) {
        out.push(renderCodeBlock(codeLines.join("\n"), codeLang));
        codeLines = [];
        codeLang = "";
        inCodeBlock = false;
      } else {
        codeLang = trimmedFence.slice(3).trim().split(/\s+/)[0] ?? "";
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

    // GFM pipe table: header row diikuti separator row
    if (trimmed.includes("|") && i + 1 < lines.length) {
      const aligns = parseTableAlignments(lines[i + 1] ?? "");
      if (aligns) {
        const headers = splitTableRow(trimmed);
        if (headers.length === aligns.length) {
          closeList();
          const thead = headers
            .map(
              (h, idx) =>
                `<th class="border-b border-slate-800 px-3 py-2 font-semibold ${aligns[idx] ?? "text-left"}">${renderInline(h)}</th>`
            )
            .join("");
          const bodyRows: string[] = [];
          i += 2;
          while (i < lines.length) {
            const rowLine = (lines[i] ?? "").trim();
            if (
              !rowLine ||
              rowLine.startsWith("```") ||
              /^(#{1,6}\s|>\s|---+$|\*\*\*+$)/.test(rowLine) ||
              !rowLine.includes("|")
            ) {
              i--;
              break;
            }
            const cells = splitTableRow(rowLine);
            const tds = aligns
              .map(
                (align, idx) =>
                  `<td class="px-3 py-1.5 align-top ${align}">${renderInline(cells[idx] ?? "")}</td>`
              )
              .join("");
            bodyRows.push(`<tr class="hover:bg-slate-900/40">${tds}</tr>`);
            i++;
          }
          out.push(
            `<div class="my-2 overflow-x-auto rounded-lg border border-slate-800"><table class="w-full border-collapse text-[11px] text-slate-200"><thead class="bg-slate-900/90 text-slate-100"><tr>${thead}</tr></thead><tbody class="divide-y divide-slate-800/80">${bodyRows.join("")}</tbody></table></div>`
          );
          continue;
        }
      }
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
    out.push(renderCodeBlock(codeLines.join("\n"), codeLang));
  }

  return out.join("\n");
}

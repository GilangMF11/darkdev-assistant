import test from "node:test";
import assert from "node:assert/strict";
import { renderMarkdownToHtml } from "../src/markdownPreview.ts";

test("renders GFM pipe table with alignments, inline formatting, escaped pipes, and XSS safety", () => {
  const md = [
    "| Kolom | Tengah | Kanan |",
    "| :--- | :---: | ---: |",
    "| **Bold** & `code` | `a \\| b` | <script>alert(1)</script> |",
    "| Baris 2 | ok | 42 |",
    "",
    "Paragraf sesudah tabel",
  ].join("\n");

  const html = renderMarkdownToHtml(md);
  assert.match(html, /<table\b/);
  assert.match(html, /<th[^>]*text-left[^>]*>Kolom<\/th>/);
  assert.match(html, /<th[^>]*text-center[^>]*>Tengah<\/th>/);
  assert.match(html, /<th[^>]*text-right[^>]*>Kanan<\/th>/);
  assert.match(html, /<strong[^>]*>Bold<\/strong>/);
  assert.match(html, /<code[^>]*>a \| b<\/code>/);
  assert.ok(!html.includes("<script>"), "raw script tag must be escaped");
  assert.ok(html.includes("&lt;script&gt;alert(1)&lt;/script&gt;"));
  assert.match(html, /<p[^>]*>Paragraf sesudah tabel<\/p>/);
});

test("keeps non-table pipe lines as paragraphs and stops table before plain paragraph", () => {
  const md = [
    "Ini | bukan | tabel",
    "",
    "A | B",
    "--- | ---",
    "1 | 2",
    "Teks biasa langsung dibawah tabel",
  ].join("\n");

  const html = renderMarkdownToHtml(md);
  assert.match(html, /<p[^>]*>Ini \| bukan \| tabel<\/p>/);
  assert.match(html, /<td[^>]*>1<\/td><td[^>]*>2<\/td>/);
  assert.match(html, /<p[^>]*>Teks biasa langsung dibawah tabel<\/p>/);
});

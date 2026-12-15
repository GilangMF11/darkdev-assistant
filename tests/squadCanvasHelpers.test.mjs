import test from "node:test";
import assert from "node:assert/strict";
import {
  CANVAS_CSP_CONTENT,
  CANVAS_VIEWPORTS,
  analyzeAntiSlop,
  formatCanvasModeBadge,
  prepareSandboxedCanvasHtml,
} from "../src/studio/squadCanvasHelpers.ts";

test("prepareSandboxedCanvasHtml injects strict CSP and strips base/existing CSP tags", () => {
  const raw = `<!DOCTYPE html>
<html>
  <head>
    <base href="https://evil.example/">
    <meta http-equiv="Content-Security-Policy" content="default-src *">
    <title>Preview</title>
  </head>
  <body><main>Hello</main></body>
</html>`;
  const out = prepareSandboxedCanvasHtml(raw);
  assert.ok(out.includes(`content="${CANVAS_CSP_CONTENT}"`));
  assert.ok(!/<base\b/i.test(out));
  assert.ok(!out.includes("default-src *"));
  assert.ok(out.includes("<title>Preview</title>"));

  const fragment = prepareSandboxedCanvasHtml("<div>Fragment only</div>");
  assert.ok(fragment.startsWith("<!DOCTYPE html><html><head><meta http-equiv=\"Content-Security-Policy\""));
  assert.ok(fragment.includes("<div>Fragment only</div>"));

  // Regression AC-6: HTML comments containing <head> must not swallow injected CSP meta tag
  const commentBypass = `<!-- Prototype with inline <head> styles -->
<!DOCTYPE html>
<html>
  <head><title>Real Head</title></head>
  <body><p>Safe</p></body>
</html>`;
  const secured = prepareSandboxedCanvasHtml(commentBypass);
  assert.ok(!secured.includes("<!--"));
  assert.ok(secured.includes(`<head>\n<meta http-equiv="Content-Security-Policy" content="${CANVAS_CSP_CONTENT}"><title>Real Head</title></head>`));
});

test("analyzeAntiSlop detects all 5 AC-7 AI slop indicators", () => {
  const sloppyHtml = `<!DOCTYPE html>
<html>
  <head>
    <style>.card { box-shadow: 0 0 24px rgba(168, 85, 247, 0.5); }</style>
  </head>
  <body>
    <nav><button class="animate-pulse">🚀 Launch</button></nav>
    <span class="badge">New ✨ AI Powered</span>
    <p>Lorem ipsum dolor sit amet</p>
  </body>
</html>`;
  const warnings = analyzeAntiSlop(sloppyHtml, "cyber-cyan");
  const rules = new Set(warnings.map((w) => w.rule));
  assert.ok(rules.has("emoji-label"));
  assert.ok(rules.has("cliche-copy"));
  assert.ok(rules.has("off-theme-glow"));
  assert.ok(rules.has("decorative-motion"));
  assert.ok(rules.has("placeholder-copy"));
  assert.equal(warnings.length, 5);
});

test("analyzeAntiSlop passes clean design and exempts purple on synthwave-violet theme and loading skeletons", () => {
  const cleanHtml = `<!DOCTYPE html>
<html>
  <head>
    <style>:root { --studio-primary: #a855f7; } .hero { background: #020617; }</style>
  </head>
  <body>
    <nav><button>Simpan Pengaturan</button></nav>
    <div class="skeleton animate-pulse">Memuat data...</div>
    <p>Ringkasan status deployment produksi.</p>
  </body>
</html>`;
  assert.deepEqual(analyzeAntiSlop(cleanHtml, "synthwave-violet"), []);
});

test("formatCanvasModeBadge formats MCP and Local Canvas fallback badges accurately", () => {
  assert.deepEqual(formatCanvasModeBadge("mcp:antigravity", "antigravity"), {
    label: "MCP · antigravity",
    title: "Dijalankan dengan dukungan Design MCP pada provider antigravity.",
    isMcp: true,
  });
  const fallback = formatCanvasModeBadge("local_canvas_fallback", "antigravity");
  assert.equal(fallback.label, "Local Canvas");
  assert.equal(fallback.isMcp, false);
  assert.ok(fallback.title.includes("tanpa Design MCP"));

  const local = formatCanvasModeBadge("local_canvas", "gemini");
  assert.equal(local.label, "Local Canvas");
  assert.equal(local.isMcp, false);
  assert.equal(CANVAS_VIEWPORTS.tablet.width, "768px");
  assert.equal(CANVAS_VIEWPORTS.mobile.width, "390px");
});

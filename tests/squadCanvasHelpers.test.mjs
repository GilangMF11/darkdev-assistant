import test from "node:test";
import assert from "node:assert/strict";
import {
  CANVAS_CSP_CONTENT,
  CANVAS_VIEWPORTS,
  FIGCRAFT_PREVIEW_CSP,
  analyzeAntiSlop,
  formatCanvasModeBadge,
  formatFigcraftLiveStatus,
  prepareSandboxedCanvasHtml,
  prepareSandboxedFigcraftDoc,
  validateFigcraftLoopbackUrl,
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

  const fcCli = formatCanvasModeBadge("figcraft:cli", "antigravity");
  assert.equal(fcCli.label, "FigCraft · CLI");
  assert.equal(fcCli.isFigcraft, true);

  const fcMcp = formatCanvasModeBadge("figcraft:mcp", "antigravity");
  assert.equal(fcMcp.label, "FigCraft · MCP");
  assert.equal(fcMcp.isFigcraft, true);

  const fcFallback = formatCanvasModeBadge("local_canvas_fallback", "antigravity", "timeout 60s");
  assert.equal(fcFallback.label, "Local Canvas");
  assert.ok(fcFallback.title.includes("timeout 60s"));
});

test("prepareSandboxedFigcraftDoc wraps SVG and PNG with strict no-script CSP", () => {
  const svgDoc = prepareSandboxedFigcraftDoc(
    '<base href="https://evil.test"><meta http-equiv="Content-Security-Policy" content="default-src *"><svg onload="alert(1)"><script>evil()</script><rect width="10" height="10"/></svg>',
    "image/svg+xml"
  );
  assert.ok(svgDoc.includes(`content="${FIGCRAFT_PREVIEW_CSP}"`));
  assert.ok(!/<base\b/i.test(svgDoc));
  assert.ok(!svgDoc.includes("default-src *"));
  assert.ok(!svgDoc.includes("<script>"));
  assert.ok(!svgDoc.includes("onload="));
  assert.ok(svgDoc.includes("<rect"));

  const pngDoc = prepareSandboxedFigcraftDoc("data:image/png;base64,iVBORw0KGgo=", "image/png");
  assert.ok(pngDoc.includes(`content="${FIGCRAFT_PREVIEW_CSP}"`));
  assert.ok(pngDoc.includes('<img src="data:image/png;base64,iVBORw0KGgo="'));

  const badPngDoc = prepareSandboxedFigcraftDoc('data:image/png;base64," onerror="alert(1)', "image/png");
  assert.ok(!badPngDoc.includes("<img"));
  assert.ok(badPngDoc.includes("tidak valid"));
});

test("validateFigcraftLoopbackUrl allows loopback http with port and rejects unsafe/public URLs", () => {
  assert.equal(validateFigcraftLoopbackUrl("").valid, true);
  assert.equal(validateFigcraftLoopbackUrl("http://127.0.0.1:4173/preview").valid, true);
  assert.equal(validateFigcraftLoopbackUrl("http://localhost:3000").valid, true);

  assert.equal(validateFigcraftLoopbackUrl("https://127.0.0.1:4173").valid, false);
  assert.equal(validateFigcraftLoopbackUrl("http://127.0.0.1").valid, false);
  assert.equal(validateFigcraftLoopbackUrl("http://example.com:8080").valid, false);
  assert.equal(validateFigcraftLoopbackUrl("http://user@127.0.0.1:4173").valid, false);
  assert.equal(validateFigcraftLoopbackUrl("file:///etc/passwd").valid, false);
  assert.equal(validateFigcraftLoopbackUrl("javascript:alert(1)").valid, false);
  assert.equal(
    validateFigcraftLoopbackUrl("http://localhost:1420/studio.html", "http://localhost:1420").valid,
    false
  );
});

test("formatFigcraftLiveStatus maps live sync states to expected Indonesian badges and tones", () => {
  const ready = formatFigcraftLiveStatus("ready", 1700000000000);
  assert.equal(ready.tone, "ok");
  assert.match(ready.label, /^Live Sync: Aktif/);

  assert.deepEqual(formatFigcraftLiveStatus("exporting"), {
    label: "Live Sync: Mengekspor...",
    tone: "warn",
  });
  assert.deepEqual(formatFigcraftLiveStatus("error"), {
    label: "Live Sync: Gagal ekspor",
    tone: "err",
  });
  assert.deepEqual(formatFigcraftLiveStatus("paused"), {
    label: "Live Sync: Jeda",
    tone: "neutral",
  });
  assert.deepEqual(formatFigcraftLiveStatus("stopped"), {
    label: "Live Sync: Offline",
    tone: "neutral",
  });
});

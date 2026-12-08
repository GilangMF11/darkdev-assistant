import test from "node:test";
import assert from "node:assert/strict";
import {
  detectDangerousCommand,
  extractTerminalLinks,
  findMatchesInLines,
  formatDurationSeconds,
  getXtermTheme,
  hasTerminalErrorIndicator,
  parseOsc7Cwd,
  redactSensitiveOutput,
  resolveWorkspaceRelativePath,
} from "../src/studio/terminalHelpers.ts";

test("detectDangerousCommand flags destructive commands and allows safe commands", () => {
  assert.equal(detectDangerousCommand("rm -rf /").dangerous, true);
  assert.equal(detectDangerousCommand("rm -fr ~/projects").dangerous, true);
  assert.equal(detectDangerousCommand("git reset --hard HEAD~1").dangerous, true);
  assert.equal(detectDangerousCommand("git push origin main --force").dangerous, true);
  assert.equal(detectDangerousCommand("git push -f origin dev").dangerous, true);
  assert.equal(detectDangerousCommand("mkfs.ext4 /dev/sda1").dangerous, true);
  assert.equal(detectDangerousCommand("dd if=/dev/zero of=/dev/disk0").dangerous, true);
  assert.equal(detectDangerousCommand("DROP TABLE users;").dangerous, true);

  assert.equal(detectDangerousCommand("rm -rf ./dist").dangerous, false);
  assert.equal(detectDangerousCommand("git status").dangerous, false);
  assert.equal(detectDangerousCommand("npm run build").dangerous, false);
});

test("redactSensitiveOutput strips ANSI and redacts API keys, Bearer tokens, and env secrets", () => {
  const input =
    "\x1b[31mError\x1b[0m: Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.secret\n" +
    "GEMINI_API_KEY=AIzaSyDummyKeyValue123456789012345\n" +
    "token=sk-1234567890abcdef1234\n" +
    "ghp_1234567890abcdef1234567890abcdef";
  const redacted = redactSensitiveOutput(input);
  assert.ok(!redacted.includes("\x1b["));
  assert.ok(!redacted.includes("eyJhbGciOiJIUzI1NiJ9"));
  assert.ok(!redacted.includes("AIzaSyDummyKeyValue"));
  assert.ok(!redacted.includes("sk-1234567890"));
  assert.ok(!redacted.includes("ghp_1234567890"));
  assert.ok(redacted.includes("[REDACTED]"));
});

test("extractTerminalLinks parses file:line:col paths and URLs without overlap", () => {
  const line =
    "error at src/studio/terminal.ts:42:10 and https://example.com/docs/guide.html, also src-tauri/src/lib.rs:120";
  const links = extractTerminalLinks(line);
  assert.equal(links.length, 3);
  assert.equal(links[0].kind, "file");
  assert.equal(links[0].filePath, "src/studio/terminal.ts");
  assert.equal(links[0].line, 42);
  assert.equal(links[0].col, 10);

  assert.equal(links[1].kind, "url");
  assert.equal(links[1].text, "https://example.com/docs/guide.html");

  assert.equal(links[2].kind, "file");
  assert.equal(links[2].filePath, "src-tauri/src/lib.rs");
  assert.equal(links[2].line, 120);
  assert.equal(links[2].col, undefined);
});

test("parseOsc7Cwd extracts latest percent-decoded path from OSC 7 sequences", () => {
  const chunk =
    "\x1b]7;file://MacBook/Users/dev/project%20one\x07hello\x1b]7;file://MacBook/Users/dev/darkdev-assistant\x1b\\";
  assert.equal(parseOsc7Cwd(chunk), "/Users/dev/darkdev-assistant");
  assert.equal(parseOsc7Cwd("plain output"), null);
});

test("findMatchesInLines, formatDurationSeconds, and getXtermTheme work cleanly", () => {
  const matches = findMatchesInLines(["Hello world", "WORLD cup", "nope"], "world");
  assert.deepEqual(matches, [
    { row: 0, col: 6, length: 5 },
    { row: 1, col: 0, length: 5 },
  ]);
  assert.equal(formatDurationSeconds(14_200), "14d");
  assert.equal(formatDurationSeconds(72_000), "1m 12d");
  assert.equal(getXtermTheme("cyber-cyan").background, "#020617");
  assert.equal(getXtermTheme("matrix-emerald").background, "#02120c");
  assert.equal(getXtermTheme("synthwave-violet").background, "#0e051a");
  assert.equal(getXtermTheme("amber-forge").background, "#140d04");
});

test("hasTerminalErrorIndicator detects ANSI-colored Cargo/TS/Node/Python errors", () => {
  assert.equal(
    hasTerminalErrorIndicator("\x1b[1;31merror\x1b[0m[E0308]: mismatched types"),
    true
  );
  assert.equal(hasTerminalErrorIndicator("\x1b[31mnpm ERR!\x1b[0m code 1"), true);
  assert.equal(hasTerminalErrorIndicator("Traceback (most recent call last):"), true);
  assert.equal(hasTerminalErrorIndicator("all 91 tests passed"), false);
});

test("resolveWorkspaceRelativePath resolves paths relative to subdirectory tab cwd", () => {
  assert.equal(
    resolveWorkspaceRelativePath("src/terminal.rs", "/Users/dev/app", "/Users/dev/app/src-tauri"),
    "src-tauri/src/terminal.rs"
  );
  assert.equal(
    resolveWorkspaceRelativePath(
      "../src/studio/terminal.ts",
      "/Users/dev/app",
      "/Users/dev/app/src-tauri"
    ),
    "src/studio/terminal.ts"
  );
  assert.equal(
    resolveWorkspaceRelativePath("./src/types.ts", "/Users/dev/app", "/Users/dev/app"),
    "src/types.ts"
  );
  assert.equal(
    resolveWorkspaceRelativePath("/Users/dev/app/src/studio.ts", "/Users/dev/app", "/Users/dev/app/src-tauri"),
    "src/studio.ts"
  );
});

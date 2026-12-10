import test from "node:test";
import assert from "node:assert/strict";
import {
  formatIssuesAsMarkdown,
  parseAskMention,
  parseDecisionsHistory,
} from "../src/studio/squadChatHelpers.ts";

test("parseAskMention routes explicit @role prefixes and aliases cleanly", () => {
  assert.deepEqual(parseAskMention("@reviewer cek validasi auth", "pm"), {
    role: "reviewer",
    question: "cek validasi auth",
    mentioned: true,
  });
  assert.deepEqual(parseAskMention("@dev perbaiki bug input", "pm"), {
    role: "engineer",
    question: "perbaiki bug input",
    mentioned: true,
  });
  assert.deepEqual(parseAskMention("@DESIGN rapikan toolbar", "engineer"), {
    role: "ui_ux",
    question: "rapikan toolbar",
    mentioned: true,
  });
  assert.deepEqual(parseAskMention("@qa", "pm"), {
    role: "qa",
    question: "",
    mentioned: true,
  });
});

test("parseAskMention ignores mentions in the middle of a sentence", () => {
  assert.deepEqual(parseAskMention("tolong cek hasil @reviewer tadi", "architect"), {
    role: "architect",
    question: "tolong cek hasil @reviewer tadi",
    mentioned: false,
  });
});

test("parseDecisionsHistory hydrates multi-entry decisions.md including handoff notes", () => {
  const md = [
    "# Decisions Log — Fitur Senior Squad",
    "",
    "## [2026-12-07T08:00:00Z] @reviewer",
    "**Pertanyaan:** apakah auth sudah aman?",
    "",
    "**Jawaban:**",
    "Belum, ada celah validasi.",
    "",
    "HANDOFF: @engineer",
    "",
    "---",
    "",
    "> **Auto-Handoff:** @reviewer → @engineer (Loop 1/3, ISS-1)",
    "",
    "## [2026-12-07T08:05:00Z] @qa",
    "**Pertanyaan:** apakah test lulus?",
    "",
    "**Jawaban:**",
    "Semua 85 test lulus.",
    "",
    "---",
    "",
  ].join("\n");

  const entries = parseDecisionsHistory(md);
  assert.equal(entries.length, 2);
  assert.equal(entries[0].role, "reviewer");
  assert.equal(entries[0].question, "apakah auth sudah aman?");
  assert.match(entries[0].answer, /celah validasi/);
  assert.equal(entries[0].handoffNote, "@reviewer → @engineer (Loop 1/3, ISS-1)");
  assert.equal(entries[1].role, "qa");
  assert.equal(entries[1].question, "apakah test lulus?");
  assert.equal(entries[1].answer, "Semua 85 test lulus.");
  assert.equal(entries[1].handoffNote, undefined);
});

test("parseDecisionsHistory handles Windows CRLF line endings cleanly", () => {
  const crlfMd =
    "## [2026-12-07T09:00:00Z] @reviewer\r\n**Pertanyaan:** cek crlf\r\n\r\n**Jawaban:**\r\nAman di Windows.\r\n\r\n---\r\n";
  const entries = parseDecisionsHistory(crlfMd);
  assert.equal(entries.length, 1);
  assert.equal(entries[0].role, "reviewer");
  assert.equal(entries[0].question, "cek crlf");
  assert.equal(entries[0].answer, "Aman di Windows.");
});

test("parseDecisionsHistory hydrates Handoff Maju and Loop Revisi notes", () => {
  const md = [
    "## [2026-12-08T08:00:00Z] @pm",
    "**Pertanyaan:** lanjutkan ke arsitek",
    "",
    "**Jawaban:**",
    "PRD selesai.",
    "",
    "---",
    "",
    "> **Handoff Maju:** @pm → @architect",
    "",
    "## [2026-12-08T08:10:00Z] @qa",
    "**Pertanyaan:** cek regresi",
    "",
    "**Jawaban:**",
    "Ada bug status.",
    "",
    "---",
    "",
    "> **Loop Revisi:** @qa → @engineer (Loop 2/5, ISS-2)",
    "",
  ].join("\n");

  const entries = parseDecisionsHistory(md);
  assert.equal(entries.length, 2);
  assert.equal(entries[0].handoffNote, "@pm → @architect");
  assert.equal(entries[1].handoffNote, "@qa → @engineer (Loop 2/5, ISS-2)");
});

test("formatIssuesAsMarkdown formats issues into unified markdown document", () => {
  assert.equal(formatIssuesAsMarkdown("Auth", []), "");
  const md = formatIssuesAsMarkdown("Auth", [
    {
      id: "ISS-1",
      reporterRole: "reviewer",
      severity: "high",
      title: "Validasi token kurang ketat",
      detail: "- Cek `expiry`\n- Tolak **empty token**",
      status: "open",
      createdAt: "2026-12-09T09:00:00Z",
    },
    {
      id: "ISS-2",
      reporterRole: "qa",
      severity: "medium",
      title: "Edge case logout",
      detail: "Sudah diperbaiki di commit terbaru.",
      status: "resolved",
      createdAt: "2026-12-09T09:05:00Z",
    },
  ]);
  assert.match(md, /^# Issues Log — Auth/m);
  assert.match(md, /1 terbuka · 1 selesai/);
  assert.match(md, /## ISS-1 · Validasi token kurang ketat/);
  assert.match(md, /\*\*Reporter:\*\* `@reviewer`/);
  assert.match(md, /- Cek `expiry`/);
  assert.match(md, /## ISS-2 · Edge case logout/);
});

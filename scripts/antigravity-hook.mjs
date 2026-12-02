#!/usr/bin/env node
/**
 * Antigravity lifecycle hook bridge -> Darkdev local server (127.0.0.1:49152).
 *
 * Commands:
 *   idle|working|talking|sleep   change pet state
 *   activity <text>              show granular agent activity
 *   attention <reason> [tool]    alert the user that the agent needs attention
 *   result success|error [text]  report an agent task result
 *   say <text>                   speak/show a message
 *   notify <message>             show a notification
 *   tool                         PreToolUse: derive activity from stdin and allow the tool
 *   tool-done                    PostToolUse: report tool errors
 *   stop                         Stop: report session success/failure from stdin
 *
 * Every command prints valid JSON because Antigravity reads hook output from stdout.
 */

const PORT = process.env.DARKDEV_PORT || "49152";
const BASE_URL = `http://127.0.0.1:${PORT}`;

const args = process.argv.slice(2);
const command = args[0] || "idle";

function emit(payload) {
  process.stdout.write(`${JSON.stringify(payload)}\n`);
}

async function post(path, body) {
  try {
    await fetch(`${BASE_URL}${path}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(1500),
    });
  } catch {
    // Darkdev may not be running; hooks must never block the agent.
  }
}

async function readStdinJson() {
  if (process.stdin.isTTY) return {};

  const chunks = [];
  // Never let a hook hang if the runner keeps stdin open. Proceed with whatever
  // arrived after a short grace period so Stop can always restore the pet to idle.
  const timer = setTimeout(() => {
    try {
      process.stdin.destroy();
    } catch {
      // ignore: we only need to release the stream
    }
  }, 800);

  try {
    for await (const chunk of process.stdin) {
      chunks.push(chunk);
    }
  } catch {
    // stdin was destroyed by the timeout; use the partial payload
  } finally {
    clearTimeout(timer);
  }

  const raw = Buffer.concat(chunks).toString("utf8").trim();
  if (!raw) return {};

  try {
    return JSON.parse(raw);
  } catch {
    return {};
  }
}

function truncate(value, max) {
  const text = String(value ?? "").replace(/\s+/g, " ").trim();
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

function basename(value) {
  const parts = String(value || "")
    .split(/[\\/]/)
    .filter(Boolean);
  return parts[parts.length - 1] || "";
}

function describeTool(toolCall = {}) {
  const name = toolCall.name || "tool";
  const callArgs = toolCall.args || {};

  switch (name) {
    case "run_command":
      return `Menjalankan: ${truncate(callArgs.CommandLine, 80)}`;
    case "write_to_file":
      return `Menulis ${basename(callArgs.TargetFile) || "file"}`;
    case "replace_file_content":
    case "multi_replace_file_content":
      return `Mengedit ${basename(callArgs.TargetFile) || "file"}`;
    case "view_file":
      return `Membaca ${basename(callArgs.AbsolutePath) || "file"}`;
    case "list_dir":
      return `Menjelajah ${basename(callArgs.DirectoryPath) || "folder"}`;
    case "find_by_name":
      return `Mencari file ${truncate(callArgs.Pattern, 40)}`;
    case "grep_search":
      return `Mencari "${truncate(callArgs.Query, 40)}"`;
    case "search_web":
      return `Mencari web "${truncate(callArgs.query, 40)}"`;
    case "read_url_content":
      return "Membaca URL";
    case "invoke_subagent":
      return "Menjalankan subagent";
    default:
      return `Menjalankan ${name}`;
  }
}

function normalizeError(value) {
  if (value == null || value === false || value === "" || value === 0) return "";
  if (typeof value === "object") {
    for (const key of ["message", "error", "code"]) {
      if (typeof value[key] === "string" && value[key].trim()) {
        return value[key].trim();
      }
    }
    const vals = Array.isArray(value) ? value : Object.values(value);
    const hasMeaningfulValue = vals.some(
      (v) =>
        v != null &&
        v !== false &&
        v !== 0 &&
        (typeof v !== "string" || v.trim().length > 0),
    );
    if (!hasMeaningfulValue) {
      return "";
    }
    try {
      return JSON.stringify(value);
    } catch {
      return String(value).trim();
    }
  }
  return String(value).trim();
}

function formatStopResult(payload = {}) {
  const data = payload && typeof payload === "object" ? payload : {};
  const error = truncate(normalizeError(data.error), 160);
  if (error) {
    return { status: "error", summary: `Sesi gagal: ${error}` };
  }

  const rawReasonCandidate = [
    data.terminationReason,
    data.termination_reason,
    data.stopReason,
    data.stop_reason,
  ].find((v) => typeof v === "string" && v.trim().length > 0);
  const rawReason = rawReasonCandidate ? rawReasonCandidate.trim() : "model_stop";
  const key = rawReason.toLowerCase().replace(/[\s-]+/g, "_");

  const normalReasons = new Set([
    "",
    "model_stop",
    "no_tool_call",
    "not_to_call",
    "no_tool_calls",
    "end_turn",
    "stop",
    "completed",
    "complete",
    "success",
    "done",
    "finish",
    "finished",
  ]);

  if (normalReasons.has(key)) {
    const rawSummary = [data.summary, data.finalMessage, data.message]
      .map((v) => {
        if (typeof v === "string") return v;
        if (v && typeof v === "object") {
          if (typeof v.text === "string") return v.text;
          if (typeof v.message === "string") return v.message;
        }
        return "";
      })
      .find((s) => s.trim().length > 0);
    const customSummary = truncate(rawSummary || "", 160);
    return {
      status: "success",
      summary: customSummary || "Meow! Tugas selesai. Semua langkah berhasil!",
    };
  }

  if (key.includes("cancel") || key.includes("abort") || key.includes("interrupt")) {
    return { status: "success", summary: "Tugas dihentikan atas permintaanmu." };
  }
  if (key.includes("max_turn") || key.includes("max_iter") || key.includes("turn_limit")) {
    return {
      status: "error",
      summary: "Sesi berhenti: batas langkah maksimum tercapai. Lanjutkan dengan instruksi berikutnya ya.",
    };
  }
  if (key.includes("max_token") || key.includes("token_limit")) {
    return {
      status: "error",
      summary: "Sesi berhenti: batas panjang jawaban (token) tercapai.",
    };
  }
  if (key.includes("timeout") || key.includes("timed_out")) {
    return {
      status: "error",
      summary: "Sesi berhenti karena waktu eksekusi habis (timeout).",
    };
  }
  if (
    key.includes("safety") ||
    key.includes("filter") ||
    key.includes("blocked") ||
    key.includes("refusal")
  ) {
    return {
      status: "error",
      summary: "Sesi dihentikan oleh filter keamanan/kebijakan model.",
    };
  }
  if (key.includes("quota") || key.includes("rate_limit") || key.includes("429")) {
    return {
      status: "error",
      summary: "Sesi terhenti: batas kuota atau rate limit tercapai.",
    };
  }
  if (key.includes("denied") || key.includes("forbidden") || key.includes("unauthorized")) {
    return {
      status: "error",
      summary: "Sesi terhenti karena izin akses ditolak.",
    };
  }
  if (key.includes("error") || key.includes("fail")) {
    return {
      status: "error",
      summary: "Sesi terhenti karena terjadi error. Cek detail log di Antigravity ya.",
    };
  }

  const readable = rawReason.replace(/[_-]+/g, " ").toLowerCase();
  return {
    status: "error",
    summary: `Sesi berhenti (${truncate(readable, 60)}).`,
  };
}

async function main() {
  switch (command) {
    case "idle":
    case "working":
    case "talking":
    case "sleep":
      await post("/event/state", { state: command, reason: "antigravity-hook" });
      emit({});
      break;

    case "activity": {
      const activity = truncate(args.slice(1).join(" "), 120);
      await post("/event/activity", { activity, state: "working" });
      emit({});
      break;
    }

    case "attention": {
      const reason = truncate(args.slice(1).join(" "), 140) || "Agent butuh perhatian.";
      await post("/event/attention", { reason });
      emit({});
      break;
    }

    case "result": {
      const status = args[1] === "error" ? "error" : "success";
      const summary = truncate(args.slice(2).join(" "), 180);
      await post("/event/result", { status, summary });
      emit({});
      break;
    }

    case "say": {
      const text = truncate(args.slice(1).join(" "), 300) || "Halo dari Antigravity!";
      await post("/event/speak", { text, voice: true });
      emit({});
      break;
    }

    case "notify": {
      const message = truncate(args.slice(1).join(" "), 300) || "Notifikasi Antigravity";
      await post("/event/notify", { message });
      emit({});
      break;
    }

    case "tool": {
      const payload = await readStdinJson();
      await post("/event/activity", {
        activity: describeTool(payload.toolCall),
        state: "working",
      });
      emit({ decision: "allow" });
      break;
    }

    case "tool-done": {
      const payload = await readStdinJson();
      const error = truncate(normalizeError(payload.error), 160);
      if (error) {
        await post("/event/result", {
          status: "error",
          summary: `Tool ${payload.toolCall?.name || "agent"} gagal: ${error}`,
        });
      }
      emit({});
      break;
    }

    case "stop": {
      const payload = await readStdinJson();
      const { status, summary } = formatStopResult(payload);
      await post("/event/result", { status, summary });

      // A finished session always returns the pet to idle; the result bubble
      // stays visible on the frontend for its own duration.
      await post("/event/state", { state: "idle", reason: "antigravity-stop" });
      emit({});
      break;
    }

    default:
      process.stderr.write(
        "Usage: antigravity-hook.sh {idle|working|talking|sleep|activity <text>|attention <reason>|result success|error [text]|say <text>|notify <message>|tool|tool-done|stop}\n",
      );
      emit({});
      process.exitCode = 1;
  }
}

main().catch(() => {
  // Hooks must always emit valid JSON so Antigravity never blocks.
  emit({ decision: "allow" });
});

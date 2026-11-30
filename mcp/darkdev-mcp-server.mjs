#!/usr/bin/env node
/**
 * Darkdev Assistant — Lightweight Zero-Dependency MCP (Model Context Protocol) Server
 * Communicates over stdio (JSON-RPC 2.0) and bridges tool calls to Darkdev's local HTTP server.
 */

import readline from "node:readline";

const DARKDEV_PORT = process.env.DARKDEV_PORT || "49152";
const BASE_URL = `http://127.0.0.1:${DARKDEV_PORT}`;

const TOOLS = [
  {
    name: "darkdev_set_state",
    description:
      "Ubah ekspresi/state desktop pet Darkdev (idle, working, talking, sleep).",
    inputSchema: {
      type: "object",
      properties: {
        state: {
          type: "string",
          enum: ["idle", "working", "talking", "sleep"],
          description: "State target Darkdev.",
        },
        reason: {
          type: "string",
          description: "Alasan opsional perubahan state.",
        },
      },
      required: ["state"],
    },
  },
  {
    name: "darkdev_say",
    description:
      "Tampilkan pesan singkat pada speech bubble di atas kepala Darkdev (opsional dengan suara).",
    inputSchema: {
      type: "object",
      properties: {
        text: {
          type: "string",
          description: "Teks pesan yang diucapkan Darkdev.",
        },
        with_voice: {
          type: "boolean",
          description: "Aktifkan mode bicara/TTS jika tersedia.",
          default: false,
        },
        duration_ms: {
          type: "number",
          description: "Durasi tampilan bubble dalam milidetik (opsional).",
        },
      },
      required: ["text"],
    },
  },
  {
    name: "darkdev_notify",
    description:
      "Tampilkan notifikasi singkat di atas kepala Darkdev tanpa mengubah state permanen.",
    inputSchema: {
      type: "object",
      properties: {
        message: {
          type: "string",
          description: "Isi pesan notifikasi.",
        },
        duration_ms: {
          type: "number",
          description: "Durasi tampilan notifikasi dalam milidetik (opsional).",
        },
      },
      required: ["message"],
    },
  },
  {
    name: "darkdev_activity",
    description:
      "Tampilkan aktivitas agent yang sedang berjalan (misal 'Mengedit main.ts') pada indikator aktivitas Darkdev.",
    inputSchema: {
      type: "object",
      properties: {
        activity: {
          type: "string",
          description: "Deskripsi singkat aktivitas agent.",
        },
        state: {
          type: "string",
          enum: ["idle", "working", "talking", "sleep"],
          description: "State opsional (default: working).",
        },
      },
      required: ["activity"],
    },
  },
  {
    name: "darkdev_attention",
    description:
      "Minta perhatian pengguna, misalnya saat agent menunggu persetujuan atau menemui tool berisiko.",
    inputSchema: {
      type: "object",
      properties: {
        reason: {
          type: "string",
          description: "Alasan Darkdev perlu perhatian pengguna.",
        },
        tool: {
          type: "string",
          description: "Nama tool terkait (opsional).",
        },
      },
      required: ["reason"],
    },
  },
  {
    name: "darkdev_agent_result",
    description:
      "Laporkan hasil akhir tugas agent (success/error) agar Darkdev bereaksi dengan suara dan bubble.",
    inputSchema: {
      type: "object",
      properties: {
        status: {
          type: "string",
          enum: ["success", "error"],
          description: "Status hasil tugas.",
        },
        summary: {
          type: "string",
          description: "Ringkasan singkat hasil (opsional).",
        },
      },
      required: ["status"],
    },
  },
];

function send(msg) {
  process.stdout.write(`${JSON.stringify(msg)}\n`);
}

async function postDarkdev(path, body) {
  const res = await fetch(`${BASE_URL}${path}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} dari Darkdev server`);
  }
  return res.json();
}

async function handleToolCall(name, args = {}) {
  switch (name) {
    case "darkdev_set_state": {
      const data = await postDarkdev("/event/state", {
        state: args.state,
        reason: args.reason || "mcp",
      });
      return `State Darkdev diubah ke "${data.state}".`;
    }
    case "darkdev_say": {
      await postDarkdev("/event/speak", {
        text: String(args.text || ""),
        voice: Boolean(args.with_voice),
        duration_ms: args.duration_ms,
      });
      return `Darkdev menampilkan pesan: "${args.text}".`;
    }
    case "darkdev_notify": {
      await postDarkdev("/event/notify", {
        message: String(args.message || ""),
        duration_ms: args.duration_ms,
      });
      return `Notifikasi dikirim ke Darkdev.`;
    }
    case "darkdev_activity": {
      const data = await postDarkdev("/event/activity", {
        activity: String(args.activity || ""),
        state: args.state,
      });
      return `Aktivitas Darkdev: "${String(args.activity || "")}" (state: ${data.state}).`;
    }
    case "darkdev_attention": {
      await postDarkdev("/event/attention", {
        reason: String(args.reason || ""),
        tool: args.tool,
      });
      return `Permintaan perhatian dikirim ke Darkdev.`;
    }
    case "darkdev_agent_result": {
      const status = args.status === "error" ? "error" : "success";
      await postDarkdev("/event/result", {
        status,
        summary: args.summary,
      });
      return `Hasil tugas (${status}) dikirim ke Darkdev.`;
    }
    default:
      throw new Error(`Tool tidak dikenal: ${name}`);
  }
}

const rl = readline.createInterface({
  input: process.stdin,
  crlfDelay: Infinity,
});

rl.on("line", async (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;

  let req;
  try {
    req = JSON.parse(trimmed);
  } catch {
    return;
  }

  const { id, method, params } = req;

  // Notifications without id do not expect a response
  if (id === undefined || id === null) {
    return;
  }

  try {
    if (method === "initialize") {
      send({
        jsonrpc: "2.0",
        id,
        result: {
          protocolVersion: "2024-11-05",
          capabilities: { tools: {} },
          serverInfo: {
            name: "darkdev-assistant-mcp",
            version: "0.1.0",
          },
        },
      });
      return;
    }

    if (method === "tools/list") {
      send({
        jsonrpc: "2.0",
        id,
        result: { tools: TOOLS },
      });
      return;
    }

    if (method === "tools/call") {
      const text = await handleToolCall(params?.name, params?.arguments);
      send({
        jsonrpc: "2.0",
        id,
        result: {
          content: [{ type: "text", text }],
        },
      });
      return;
    }

    send({
      jsonrpc: "2.0",
      id,
      error: { code: -32601, message: `Method not found: ${method}` },
    });
  } catch (err) {
    send({
      jsonrpc: "2.0",
      id,
      result: {
        isError: true,
        content: [
          {
            type: "text",
            text: `Gagal menghubungi Darkdev Assistant di ${BASE_URL}: ${err.message}`,
          },
        ],
      },
    });
  }
});

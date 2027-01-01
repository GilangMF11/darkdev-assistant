import { invoke } from "@tauri-apps/api/core";
import { DbConnection, DbQueryResult } from "../types";
import { openPromptModal } from "./modals";
import { escapeHtml, showToast, triggerChatPromptImmediately } from "./state";

let connections: DbConnection[] = [];
let activeConnectionId = "";
let activeTables: string[] = [];
let tableFilter = "";

function getActiveConnection(): DbConnection | null {
  return connections.find((c) => c.id === activeConnectionId) ?? null;
}

function renderConnectionSelect(): void {
  const sel = document.getElementById("db-connection-select") as HTMLSelectElement | null;
  const delBtn = document.getElementById("db-delete-conn-btn") as HTMLButtonElement | null;
  const active = getActiveConnection();
  if (sel) {
    if (connections.length === 0) {
      sel.innerHTML = `<option value="">No database connections</option>`;
    } else {
      sel.innerHTML = connections
        .map(
          (c) =>
            `<option value="${escapeHtml(c.id)}"${c.id === activeConnectionId ? " selected" : ""}>[${escapeHtml(c.engine.toUpperCase())}] ${escapeHtml(c.name)}</option>`
        )
        .join("");
    }
  }
  if (delBtn) {
    delBtn.classList.toggle("hidden", !active || active.source !== "workspace");
  }
}

function renderTableList(): void {
  const listEl = document.getElementById("db-table-list");
  const titleEl = document.getElementById("db-schema-heading");
  const active = getActiveConnection();
  if (titleEl) {
    titleEl.textContent = active?.engine === "redis" ? "Keys" : "Tables";
  }
  if (!listEl) return;

  if (!active) {
    listEl.innerHTML = `<div class="px-2 py-4 text-[11px] text-[#85858b]">Add a SQLite, PostgreSQL, MySQL, or Redis connection to browse tables and run queries.</div>`;
    return;
  }

  const q = tableFilter.toLowerCase();
  const visible = activeTables.filter((t) => !q || t.toLowerCase().includes(q));
  if (visible.length === 0) {
    listEl.innerHTML = `<div class="px-2 py-4 text-[11px] text-[#85858b]">No ${active.engine === "redis" ? "keys" : "tables"} found.</div>`;
    return;
  }

  listEl.innerHTML = "";
  for (const name of visible) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className =
      "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left font-mono text-[11px] text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
    btn.title = `Query ${name}`;
    btn.innerHTML = `<svg class="h-3.5 w-3.5 shrink-0 text-[#85858b]" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/><path d="M9 21V9"/></svg><span class="truncate">${escapeHtml(name)}</span>`;
    btn.addEventListener("click", () => {
      const editor = document.getElementById("db-query-input") as HTMLTextAreaElement | null;
      const sql =
        active.engine === "redis" ? `GET ${name}` : `SELECT * FROM ${name} LIMIT 50;`;
      if (editor) editor.value = sql;
      void executeActiveQuery();
    });
    listEl.appendChild(btn);
  }
}

function renderQueryResult(result: DbQueryResult | null, errorMsg?: string): void {
  const metaEl = document.getElementById("db-result-meta");
  const host = document.getElementById("db-result-host");
  if (!host) return;

  if (errorMsg) {
    if (metaEl) metaEl.textContent = "Error";
    host.innerHTML = `<div class="p-3 font-mono text-[11px] text-[#f2a2a5] whitespace-pre-wrap">${escapeHtml(errorMsg)}</div>`;
    return;
  }

  if (!result) {
    if (metaEl) metaEl.textContent = "Ready";
    host.innerHTML = `<div class="p-4 text-xs text-[#85858b]">Run a SQL or Redis query above (Cmd/Ctrl+Enter) or click a table on the left.</div>`;
    return;
  }

  if (metaEl) {
    metaEl.textContent = `${result.rowCount} ${result.rowCount === 1 ? "row" : "rows"} · ${result.elapsedMs} ms`;
  }

  if (result.columns.length === 0) {
    host.innerHTML = `<div class="p-3 font-mono text-[11px] text-[#4cc38a]">${escapeHtml(result.rawOutput)}</div>`;
    return;
  }

  const headCells = result.columns
    .map(
      (col) =>
        `<th class="sticky top-0 border-b border-r border-white/[0.08] bg-[#141415] px-2.5 py-1.5 text-left font-mono text-[11px] font-medium text-[#ededed]">${escapeHtml(col)}</th>`
    )
    .join("");

  const bodyRows = result.rows
    .map((row) => {
      const cells = row
        .map(
          (val) =>
            `<td class="max-w-[320px] truncate border-b border-r border-white/[0.06] px-2.5 py-1 font-mono text-[11px] tabular-nums text-[#a1a1a6]" title="${escapeHtml(val)}">${escapeHtml(val)}</td>`
        )
        .join("");
      return `<tr class="transition-colors duration-150 hover:bg-[#19191b]">${cells}</tr>`;
    })
    .join("");

  host.innerHTML = `
    <table class="w-full border-collapse">
      <thead><tr>${headCells}</tr></thead>
      <tbody>${bodyRows}</tbody>
    </table>
  `;
}

async function refreshActiveTables(): Promise<void> {
  const active = getActiveConnection();
  if (!active) {
    activeTables = [];
    renderTableList();
    return;
  }
  try {
    activeTables = await invoke<string[]>("db_list_tables", { connection: active });
  } catch (err) {
    activeTables = [];
    renderQueryResult(null, String(err));
  }
  renderTableList();
}

async function executeActiveQuery(): Promise<void> {
  const active = getActiveConnection();
  const input = document.getElementById("db-query-input") as HTMLTextAreaElement | null;
  const runBtn = document.getElementById("db-run-btn") as HTMLButtonElement | null;
  if (!active) {
    showToast("Select or add a database connection first.", true);
    return;
  }
  const query = (input?.value || "").trim();
  if (!query) {
    showToast("Enter a query first.", true);
    return;
  }
  if (runBtn) {
    runBtn.disabled = true;
    runBtn.textContent = "Running...";
  }
  try {
    const res = await invoke<DbQueryResult>("db_run_query", {
      connection: active,
      query,
    });
    renderQueryResult(res);
  } catch (err) {
    renderQueryResult(null, String(err));
  } finally {
    if (runBtn) {
      runBtn.disabled = false;
      runBtn.textContent = "Run Query";
    }
  }
}

export async function loadDatabaseConnections(): Promise<void> {
  try {
    connections = await invoke<DbConnection[]>("db_list_connections");
    if (!connections.some((c) => c.id === activeConnectionId)) {
      activeConnectionId = connections[0]?.id ?? "";
    }
  } catch {
    connections = [];
    activeConnectionId = "";
  }
  renderConnectionSelect();
  renderQueryResult(null);
  await refreshActiveTables();
}

export function setupDatabaseEvents(): void {
  document.getElementById("db-connection-select")?.addEventListener("change", (event) => {
    activeConnectionId = (event.target as HTMLSelectElement).value || "";
    renderConnectionSelect();
    renderQueryResult(null);
    void refreshActiveTables();
  });

  document.getElementById("db-refresh-tables-btn")?.addEventListener("click", () => {
    void refreshActiveTables();
  });

  document.getElementById("db-table-filter")?.addEventListener("input", (event) => {
    tableFilter = ((event.target as HTMLInputElement).value || "").trim();
    renderTableList();
  });

  document.getElementById("db-add-conn-btn")?.addEventListener("click", () => {
    document.getElementById("db-conn-form-wrap")?.classList.toggle("hidden");
    (document.getElementById("db-conn-name") as HTMLInputElement | null)?.focus();
  });

  document.getElementById("db-conn-cancel-btn")?.addEventListener("click", () => {
    document.getElementById("db-conn-form-wrap")?.classList.add("hidden");
  });

  document.getElementById("db-conn-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const name = ((document.getElementById("db-conn-name") as HTMLInputElement | null)?.value || "").trim();
    const engine = (document.getElementById("db-conn-engine") as HTMLSelectElement | null)?.value || "sqlite";
    const target = ((document.getElementById("db-conn-target") as HTMLInputElement | null)?.value || "").trim();
    try {
      connections = await invoke<DbConnection[]>("db_save_connection", {
        input: { id: null, name, engine, target },
      });
      activeConnectionId = connections[0]?.id ?? "";
      (document.getElementById("db-conn-name") as HTMLInputElement | null)!.value = "";
      (document.getElementById("db-conn-target") as HTMLInputElement | null)!.value = "";
      document.getElementById("db-conn-form-wrap")?.classList.add("hidden");
      renderConnectionSelect();
      await refreshActiveTables();
      showToast(`Saved ${engine.toUpperCase()} connection "${name}".`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("db-delete-conn-btn")?.addEventListener("click", async () => {
    const active = getActiveConnection();
    if (!active || active.source !== "workspace") return;
    try {
      connections = await invoke<DbConnection[]>("db_delete_connection", { id: active.id });
      activeConnectionId = connections[0]?.id ?? "";
      renderConnectionSelect();
      await refreshActiveTables();
      showToast(`Removed connection "${active.name}".`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("db-run-btn")?.addEventListener("click", () => {
    void executeActiveQuery();
  });

  document.getElementById("db-query-input")?.addEventListener("keydown", (event) => {
    if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      void executeActiveQuery();
    }
  });

  document.getElementById("db-ai-explain-btn")?.addEventListener("click", () => {
    const active = getActiveConnection();
    const query = ((document.getElementById("db-query-input") as HTMLTextAreaElement | null)?.value || "").trim();
    if (!query) {
      showToast("Enter a query to explain.", true);
      return;
    }
    const schemaHint = activeTables.length > 0 ? `\nAvailable tables/keys: ${activeTables.slice(0, 30).join(", ")}` : "";
    triggerChatPromptImmediately(
      `Explain this ${active?.engine.toUpperCase() || "SQL"} query clearly, check for performance pitfalls or missing indexes, and suggest improvements:\n\n\`\`\`sql\n${query}\n\`\`\`${schemaHint}`
    );
  });

  document.getElementById("db-ai-generate-btn")?.addEventListener("click", async () => {
    const active = getActiveConnection();
    const ask = await openPromptModal(
      "Generate Query with AI",
      `Describe the ${active?.engine.toUpperCase() || "SQL"} query you need:`,
      "Top 10 users by order count in the last 30 days",
      "Generate"
    );
    if (!ask || !ask.trim()) return;
    const schemaHint = activeTables.length > 0 ? `\nTables/keys in ${active?.name}: ${activeTables.slice(0, 40).join(", ")}` : "";
    triggerChatPromptImmediately(
      `Write a clean, safe ${active?.engine.toUpperCase() || "SQL"} query for the following request:\n${ask.trim()}${schemaHint}`
    );
  });
}

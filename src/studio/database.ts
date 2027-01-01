import { invoke } from "@tauri-apps/api/core";
import { renderMarkdownToHtml } from "../markdownPreview";
import { DbConnection, DbQueryResult } from "../types";
import { STUDIO_ICONS } from "./icons";
import { openConfirmModal, openPromptModal } from "./modals";
import { escapeHtml, showToast, studioState } from "./state";

let connections: DbConnection[] = [];
let activeConnectionId = "";
let activeTables: string[] = [];
let tableFilter = "";
let editingConnectionId: string | null = null;
let lastGeneratedSql = "";

const tablesByConnection = new Map<string, string[]>();
const tablesLoading = new Set<string>();
const expandedConnections = new Set<string>();
const databaseOverrides = new Map<string, string>();
const serverDatabasesByConnection = new Map<string, string[]>();

const ENGINE_DEFAULT_PORT: Record<string, string> = {
  postgres: "5432",
  mysql: "3306",
  redis: "6379",
};

function getActiveConnection(): DbConnection | null {
  return connections.find((c) => c.id === activeConnectionId) ?? null;
}

function effectiveConnection(conn: DbConnection): DbConnection {
  const override = databaseOverrides.get(conn.id);
  if (!override) return conn;
  return { ...conn, database: override };
}

function currentDatabaseFor(conn: DbConnection): string {
  const override = databaseOverrides.get(conn.id);
  if (override !== undefined) return override;
  if (conn.database) return conn.database;
  if (conn.target) {
    const legacy = parseLegacyUrl(conn.target);
    if (legacy?.database) return legacy.database;
  }
  return "";
}

function renderConnectionSelect(): void {
  const sel = document.getElementById("db-connection-select") as HTMLSelectElement | null;
  const delBtn = document.getElementById("db-delete-conn-btn") as HTMLButtonElement | null;
  const editBtn = document.getElementById("db-edit-conn-btn") as HTMLButtonElement | null;
  const active = getActiveConnection();
  if (sel) {
    if (connections.length === 0) {
      sel.innerHTML = `<option value="">No database connections</option>`;
    } else {
      sel.innerHTML = connections
        .map((c) => {
          const db = c.engine === "sqlite" ? "" : currentDatabaseFor(c);
          const label = db ? `[${c.engine.toUpperCase()}] ${c.name} · ${db}` : `[${c.engine.toUpperCase()}] ${c.name}`;
          return `<option value="${escapeHtml(c.id)}"${c.id === activeConnectionId ? " selected" : ""}>${escapeHtml(label)}</option>`;
        })
        .join("");
    }
  }
  if (delBtn) delBtn.disabled = !active;
  if (editBtn) editBtn.disabled = !active;
}

function engineBadge(engine: string): string {
  const label =
    engine === "postgres"
      ? "PG"
      : engine === "mysql"
        ? "MySQL"
        : engine === "redis"
          ? "Redis"
          : "SQLite";
  return `<span class="shrink-0 rounded bg-[#0f0f10] px-1 py-0.5 font-mono text-[9px] uppercase text-[#85858b]">${escapeHtml(label)}</span>`;
}

function openTable(conn: DbConnection, tableName: string): void {
  if (conn.id !== activeConnectionId) {
    activeConnectionId = conn.id;
    closeConnectionForm();
    renderConnectionSelect();
    void loadServerDatabases(conn);
  }
  activeTables = tablesByConnection.get(conn.id) ?? [];
  expandedConnections.add(conn.id);
  const editor = document.getElementById("db-query-input") as HTMLTextAreaElement | null;
  const sql =
    conn.engine === "redis" ? `GET ${tableName}` : `SELECT * FROM ${tableName} LIMIT 50;`;
  if (editor) editor.value = sql;
  renderDatabaseTree();
  void executeActiveQuery();
}

function renderDatabaseTree(): void {
  const treeEl = document.getElementById("db-database-tree");
  const countEl = document.getElementById("db-connection-count");
  if (countEl) countEl.textContent = String(connections.length);
  if (!treeEl) return;

  if (connections.length === 0) {
    treeEl.innerHTML = `<div class="px-2 py-4 text-[11px] text-[#85858b]">No databases yet. Add a connection or put a SQLite file in the workspace to auto-discover it.</div>`;
    return;
  }

  const q = tableFilter.trim().toLowerCase();
  treeEl.innerHTML = "";
  let shown = 0;

  for (const conn of connections) {
    const tables = tablesByConnection.get(conn.id) ?? [];
    const dbName = currentDatabaseFor(conn);
    const connText = `${conn.name} ${conn.engine} ${dbName} ${conn.target || ""}`.toLowerCase();
    const nameMatches = !q || connText.includes(q);
    const visibleTables = nameMatches ? tables : tables.filter((t) => t.toLowerCase().includes(q));
    if (q && !nameMatches && visibleTables.length === 0) continue;
    shown++;

    const expanded = expandedConnections.has(conn.id) || (q.length > 0 && nameMatches);
    const isActive = conn.id === activeConnectionId;
    if (expanded && !tablesByConnection.has(conn.id) && !tablesLoading.has(conn.id)) {
      void loadTablesFor(conn);
    }

    const block = document.createElement("div");
    block.className = "mb-1";

    const header = document.createElement("button");
    header.type = "button";
    header.title = `${conn.engine.toUpperCase()} — ${conn.source === "discovered" ? "Auto-discovered SQLite" : dbName || conn.host || conn.name}`;
    header.className = `flex w-full items-center gap-1.5 rounded-md px-1.5 py-1.5 text-left transition-colors duration-150 ${
      isActive
        ? "bg-[#232325] text-[#ededed]"
        : "text-[#a1a1a6] hover:bg-[#232325] hover:text-[#ededed]"
    }`;

    const chevron = expanded ? STUDIO_ICONS.chevronDown : STUDIO_ICONS.chevronRight;
    const tablesBadge = tablesByConnection.has(conn.id)
      ? `<span class="ml-auto shrink-0 font-mono text-[10px] tabular-nums text-[#85858b]">${tables.length}</span>`
      : tablesLoading.has(conn.id)
        ? `<span class="ml-auto shrink-0 font-mono text-[10px] text-[#85858b]">…</span>`
        : "";
    header.innerHTML = `${chevron}${engineBadge(conn.engine)}<span class="min-w-0 flex-1 truncate text-[11px] ${isActive ? "font-medium text-[#ededed]" : ""}">${escapeHtml(conn.name)}</span>${tablesBadge}`;

    header.addEventListener("click", () => {
      if (activeConnectionId === conn.id) {
        if (expandedConnections.has(conn.id)) {
          expandedConnections.delete(conn.id);
          renderDatabaseTree();
        } else {
          expandedConnections.add(conn.id);
          void loadTablesFor(conn, true);
        }
      } else {
        void selectConnection(conn.id, true);
      }
    });
    block.appendChild(header);

    if (expanded) {
      if (tablesLoading.has(conn.id) && !tablesByConnection.has(conn.id)) {
        const loading = document.createElement("div");
        loading.className = "px-4 py-1.5 font-mono text-[10px] text-[#85858b]";
        loading.textContent = "Loading tables...";
        block.appendChild(loading);
      } else if (visibleTables.length === 0) {
        const empty = document.createElement("div");
        empty.className = "px-4 py-1.5 font-mono text-[10px] text-[#85858b]";
        empty.textContent = tablesByConnection.has(conn.id) ? "No tables found." : "Expand to load tables.";
        block.appendChild(empty);
      } else {
        for (const tableName of visibleTables) {
          const tableBtn = document.createElement("button");
          tableBtn.type = "button";
          tableBtn.title = `Query ${tableName} in ${conn.name}`;
          tableBtn.className =
            "flex w-full items-center gap-2 rounded-md py-1.5 pl-4 pr-2 text-left font-mono text-[11px] text-[#a1a1a6] transition-colors duration-150 hover:bg-[#232325] hover:text-[#ededed]";
          tableBtn.innerHTML = `<span class="flex h-3.5 w-3.5 shrink-0 items-center justify-center text-[#85858b]">${STUDIO_ICONS.file}</span><span class="truncate">${escapeHtml(tableName)}</span>`;
          tableBtn.addEventListener("click", () => openTable(conn, tableName));
          block.appendChild(tableBtn);
        }
      }
    }

    treeEl.appendChild(block);
  }

  if (shown === 0) {
    treeEl.innerHTML = `<div class="px-2 py-4 text-[11px] text-[#85858b]">No databases or tables match your filter.</div>`;
  }
}

function renderServerDatabaseSelect(conn: DbConnection | null): void {
  const wrap = document.getElementById("db-server-db-wrap");
  const select = document.getElementById("db-server-db-select") as HTMLSelectElement | null;
  if (!wrap || !select) return;

  const engine = conn?.engine || "sqlite";
  if (!conn || engine === "sqlite") {
    wrap.classList.add("hidden");
    wrap.classList.remove("flex");
    select.innerHTML = "";
    return;
  }

  const current = currentDatabaseFor(conn);
  const list = serverDatabasesByConnection.get(conn.id) ?? [];
  const options = [...list];
  if (current && !options.includes(current)) options.unshift(current);

  if (!current && options.length === 0) {
    wrap.classList.add("hidden");
    wrap.classList.remove("flex");
    select.innerHTML = "";
    return;
  }

  const defaultOption = current
    ? ""
    : `<option value="">(default)</option>`;
  select.innerHTML =
    defaultOption +
    options
      .map(
        (db) =>
          `<option value="${escapeHtml(db)}"${db === current ? " selected" : ""}>${escapeHtml(db)}</option>`
      )
      .join("");
  select.value = current;
  wrap.classList.remove("hidden");
  wrap.classList.add("flex");
}

async function loadServerDatabases(conn: DbConnection, force = false): Promise<void> {
  if (!conn || conn.engine === "sqlite") {
    if (conn?.id === activeConnectionId) renderServerDatabaseSelect(conn);
    return;
  }
  if (!force && serverDatabasesByConnection.has(conn.id)) {
    if (conn.id === activeConnectionId) renderServerDatabaseSelect(conn);
    return;
  }
  try {
    let dbs = await invoke<string[]>("db_list_databases", {
      connection: effectiveConnection(conn),
    });
    dbs = dbs.filter((d) => d.trim().length > 0);
    if (conn.engine === "redis" && dbs.length === 0) {
      dbs = Array.from({ length: 16 }, (_, i) => String(i));
    }
    serverDatabasesByConnection.set(conn.id, dbs);
  } catch {
    serverDatabasesByConnection.set(conn.id, []);
  }
  if (conn.id === activeConnectionId) renderServerDatabaseSelect(conn);
}

async function loadTablesFor(conn: DbConnection, force = false): Promise<string[]> {
  if (!force && tablesByConnection.has(conn.id)) {
    const cached = tablesByConnection.get(conn.id) ?? [];
    if (conn.id === activeConnectionId) activeTables = cached;
    return cached;
  }
  tablesLoading.add(conn.id);
  renderDatabaseTree();
  let tables: string[] = [];
  try {
    tables = await invoke<string[]>("db_list_tables", {
      connection: effectiveConnection(conn),
    });
    tablesByConnection.set(conn.id, tables);
  } catch (err) {
    tablesByConnection.set(conn.id, []);
    if (conn.id === activeConnectionId) renderQueryResult(null, String(err));
  } finally {
    tablesLoading.delete(conn.id);
  }
  if (conn.id === activeConnectionId) activeTables = tables;
  renderDatabaseTree();
  return tables;
}

async function selectConnection(id: string, expand = true): Promise<void> {
  activeConnectionId = id;
  closeConnectionForm();
  const conn = getActiveConnection();
  renderConnectionSelect();
  renderQueryResult(null);
  if (!conn) {
    renderServerDatabaseSelect(null);
    renderDatabaseTree();
    return;
  }
  if (expand) expandedConnections.add(conn.id);
  renderDatabaseTree();
  await loadTablesFor(conn);
  await loadServerDatabases(conn);
}

function ensureTablesLoadedForFilter(): void {
  if (!tableFilter.trim()) return;
  for (const conn of connections) {
    if (!tablesByConnection.has(conn.id) && !tablesLoading.has(conn.id)) {
      void loadTablesFor(conn);
    }
  }
}

async function refreshAllDatabases(): Promise<void> {
  tablesByConnection.clear();
  serverDatabasesByConnection.clear();
  renderDatabaseTree();
  const active = getActiveConnection();
  if (!active) {
    activeTables = [];
    renderServerDatabaseSelect(null);
    renderQueryResult(null);
    return;
  }
  expandedConnections.add(active.id);
  await loadTablesFor(active, true);
  await loadServerDatabases(active, true);
  const others = connections.filter(
    (c) => c.id !== active.id && expandedConnections.has(c.id)
  );
  await Promise.all(others.map((c) => loadTablesFor(c, true)));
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

async function refreshActiveTables(force = true): Promise<void> {
  const active = getActiveConnection();
  if (!active) {
    activeTables = [];
    renderServerDatabaseSelect(null);
    renderDatabaseTree();
    return;
  }
  expandedConnections.add(active.id);
  await loadTablesFor(active, force);
  await loadServerDatabases(active, force);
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
      connection: effectiveConnection(active),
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
  const validIds = new Set(connections.map((c) => c.id));
  tablesByConnection.clear();
  serverDatabasesByConnection.clear();
  for (const id of Array.from(databaseOverrides.keys())) {
    if (!validIds.has(id)) databaseOverrides.delete(id);
  }
  for (const id of Array.from(expandedConnections)) {
    if (!validIds.has(id)) expandedConnections.delete(id);
  }
  renderConnectionSelect();
  renderQueryResult(null);
  const active = getActiveConnection();
  if (active) {
    expandedConnections.add(active.id);
    await loadTablesFor(active);
    await loadServerDatabases(active);
  } else {
    activeTables = [];
    renderServerDatabaseSelect(null);
    renderDatabaseTree();
  }
}

function setFieldValue(id: string, value: string): void {
  const el = document.getElementById(id) as HTMLInputElement | HTMLSelectElement | null;
  if (el) el.value = value;
}

function getFieldValue(id: string): string {
  const el = document.getElementById(id) as HTMLInputElement | HTMLSelectElement | null;
  return (el?.value || "").trim();
}

interface DbFormValues {
  name: string;
  engine: string;
  target: string;
  host: string;
  port: number | null;
  database: string;
  username: string;
  password: string;
}

function parseLegacyUrl(target: string): {
  host: string;
  port: string;
  database: string;
  username: string;
  password: string;
} | null {
  if (!target.includes("://")) return null;
  try {
    const url = new URL(target);
    return {
      host: url.hostname,
      port: url.port,
      database: url.pathname.replace(/^\/+/, ""),
      username: decodeURIComponent(url.username || ""),
      password: decodeURIComponent(url.password || ""),
    };
  } catch {
    return null;
  }
}

function syncEngineFields(): void {
  const engine = getFieldValue("db-conn-engine") || "sqlite";
  const isSqlite = engine === "sqlite";
  document.getElementById("db-conn-sqlite-fields")?.classList.toggle("hidden", !isSqlite);
  document.getElementById("db-conn-server-fields")?.classList.toggle("hidden", isSqlite);

  const dbLabel = document.getElementById("db-conn-database-label");
  const dbInput = document.getElementById("db-conn-database") as HTMLInputElement | null;
  const portInput = document.getElementById("db-conn-port") as HTMLInputElement | null;
  const usernameField = document.getElementById("db-conn-username-field");

  if (engine === "redis") {
    if (dbLabel) dbLabel.textContent = "DB index";
    if (dbInput) dbInput.placeholder = "0 (optional)";
    usernameField?.classList.add("hidden");
  } else {
    if (dbLabel) dbLabel.textContent = "Database";
    if (dbInput) dbInput.placeholder = engine === "postgres" ? "postgres" : "app_db";
    usernameField?.classList.remove("hidden");
  }
  if (!isSqlite && portInput) {
    const def = ENGINE_DEFAULT_PORT[engine] || "";
    portInput.placeholder = def;
    if (def && !portInput.value.trim()) portInput.value = def;
  }
}

function openConnectionForm(mode: "add" | "edit", conn?: DbConnection | null): void {
  const wrap = document.getElementById("db-conn-form-wrap");
  const heading = document.getElementById("db-conn-form-heading");
  const saveBtn = document.getElementById("db-conn-save-btn");
  if (!wrap) return;

  if (mode === "edit" && conn) {
    editingConnectionId = conn.id;
    if (heading) heading.textContent = "Edit Connection";
    if (saveBtn) saveBtn.textContent = "Update Connection";
    const engine = conn.engine || "sqlite";
    setFieldValue("db-conn-name", conn.name);
    setFieldValue("db-conn-engine", engine);
    if (engine === "sqlite") {
      setFieldValue("db-conn-target", conn.target || "");
      setFieldValue("db-conn-host", "");
      setFieldValue("db-conn-port", "");
      setFieldValue("db-conn-database", "");
      setFieldValue("db-conn-username", "");
      setFieldValue("db-conn-password", "");
    } else {
      const legacy = !conn.host && conn.target ? parseLegacyUrl(conn.target) : null;
      setFieldValue("db-conn-host", conn.host || legacy?.host || (engine === "redis" ? "127.0.0.1" : "localhost"));
      const port = conn.port ?? (legacy?.port ? Number(legacy.port) : null);
      setFieldValue("db-conn-port", String(port ?? ENGINE_DEFAULT_PORT[engine] ?? ""));
      setFieldValue("db-conn-database", conn.database || legacy?.database || "");
      setFieldValue("db-conn-username", conn.username || legacy?.username || "");
      setFieldValue("db-conn-password", conn.password || legacy?.password || "");
    }
  } else {
    editingConnectionId = null;
    if (heading) heading.textContent = "Add Connection";
    if (saveBtn) saveBtn.textContent = "Save Connection";
    setFieldValue("db-conn-name", "");
    setFieldValue("db-conn-engine", "sqlite");
    setFieldValue("db-conn-target", "");
    setFieldValue("db-conn-host", "");
    setFieldValue("db-conn-port", "");
    setFieldValue("db-conn-database", "");
    setFieldValue("db-conn-username", "");
    setFieldValue("db-conn-password", "");
  }

  syncEngineFields();
  wrap.classList.remove("hidden");
  (document.getElementById("db-conn-name") as HTMLInputElement | null)?.focus();
}

function closeConnectionForm(): void {
  editingConnectionId = null;
  document.getElementById("db-conn-form-wrap")?.classList.add("hidden");
}

function collectFormValues(): DbFormValues | null {
  const name = getFieldValue("db-conn-name");
  const engine = getFieldValue("db-conn-engine") || "sqlite";
  if (!name) {
    showToast("Connection label is required.", true);
    return null;
  }
  if (engine === "sqlite") {
    const target = getFieldValue("db-conn-target");
    if (!target) {
      showToast("Enter the SQLite database file path.", true);
      return null;
    }
    return { name, engine, target, host: "", port: null, database: "", username: "", password: "" };
  }
  const host = getFieldValue("db-conn-host");
  if (!host) {
    showToast("Host is required for server connections.", true);
    return null;
  }
  const portRaw = getFieldValue("db-conn-port");
  let port: number | null = null;
  if (portRaw) {
    const parsed = Number(portRaw);
    if (!Number.isInteger(parsed) || parsed < 1 || parsed > 65535) {
      showToast("Port must be a whole number between 1 and 65535.", true);
      return null;
    }
    port = parsed;
  }
  const passwordEl = document.getElementById("db-conn-password") as HTMLInputElement | null;
  return {
    name,
    engine,
    target: "",
    host,
    port,
    database: getFieldValue("db-conn-database"),
    username: engine === "redis" ? "" : getFieldValue("db-conn-username"),
    password: passwordEl?.value ?? "",
  };
}

function activeProviderValue(): string | null {
  const select = document.getElementById("llm-provider-select") as HTMLSelectElement | null;
  const value = select?.value?.trim();
  return value || studioState.aiConfig?.llmProvider || null;
}

function extractSqlFromAi(raw: string): string {
  const fenced = raw.match(/```(?:sql|redis)?\s*([\s\S]*?)```/i);
  if (fenced && fenced[1]) return fenced[1].trim();
  return raw.trim();
}

async function askDatabaseAi(title: string, prompt: string): Promise<string> {
  const panel = document.getElementById("db-ai-panel");
  const titleEl = document.getElementById("db-ai-title");
  const output = document.getElementById("db-ai-output");
  const explainBtn = document.getElementById("db-ai-explain-btn") as HTMLButtonElement | null;
  const genBtn = document.getElementById("db-ai-generate-btn") as HTMLButtonElement | null;
  const insertBtn = document.getElementById("db-ai-insert-btn");
  if (!panel || !output) return "";
  if (titleEl) titleEl.textContent = title;
  if (insertBtn) insertBtn.classList.add("hidden");
  output.innerHTML = `<div class="font-mono text-[11px] text-[#85858b]">Thinking...</div>`;
  panel.classList.remove("hidden");
  if (explainBtn) explainBtn.disabled = true;
  if (genBtn) genBtn.disabled = true;
  try {
    const reply = await invoke<string>("studio_ai_chat", {
      prompt,
      includeWorkspaceContext: true,
      activeFilePath: null,
      provider: activeProviderValue(),
    });
    const text = reply || "(Empty response)";
    output.innerHTML = renderMarkdownToHtml(text);
    return text;
  } catch (err) {
    output.innerHTML = `<div class="font-mono text-[11px] text-[#f2a2a5]">${escapeHtml(String(err))}</div>`;
    return "";
  } finally {
    if (explainBtn) explainBtn.disabled = false;
    if (genBtn) genBtn.disabled = false;
  }
}

export function setupDatabaseEvents(): void {
  document.getElementById("db-connection-select")?.addEventListener("change", (event) => {
    const id = (event.target as HTMLSelectElement).value || "";
    void selectConnection(id, true);
  });

  document.getElementById("db-server-db-select")?.addEventListener("change", (event) => {
    const active = getActiveConnection();
    if (!active) return;
    const value = (event.target as HTMLSelectElement).value;
    if (value) databaseOverrides.set(active.id, value);
    else databaseOverrides.delete(active.id);
    activeTables = [];
    renderConnectionSelect();
    renderQueryResult(null);
    void refreshActiveTables(true);
  });

  document.getElementById("db-refresh-tables-btn")?.addEventListener("click", () => {
    void refreshAllDatabases();
  });

  document.getElementById("db-table-filter")?.addEventListener("input", (event) => {
    tableFilter = ((event.target as HTMLInputElement).value || "").trim();
    renderDatabaseTree();
    if (tableFilter.trim()) ensureTablesLoadedForFilter();
  });

  document.getElementById("db-add-conn-btn")?.addEventListener("click", () => {
    openConnectionForm("add");
  });

  document.getElementById("db-edit-conn-btn")?.addEventListener("click", () => {
    const active = getActiveConnection();
    if (!active) {
      showToast("Select a connection first.", true);
      return;
    }
    openConnectionForm("edit", active);
  });

  document.getElementById("db-conn-cancel-btn")?.addEventListener("click", () => {
    closeConnectionForm();
  });

  document.getElementById("db-conn-engine")?.addEventListener("change", () => {
    const engine = getFieldValue("db-conn-engine") || "sqlite";
    if (engine !== "sqlite") {
      const def = ENGINE_DEFAULT_PORT[engine] || "";
      setFieldValue("db-conn-port", def);
      setFieldValue("db-conn-host", engine === "redis" ? "127.0.0.1" : "localhost");
    }
    syncEngineFields();
  });

  document.getElementById("db-test-conn-btn")?.addEventListener("click", async () => {
    const values = collectFormValues();
    if (!values) return;
    const btn = document.getElementById("db-test-conn-btn") as HTMLButtonElement | null;
    const connection: DbConnection = {
      id: editingConnectionId ?? "draft",
      source: "workspace",
      ...values,
    };
    if (btn) {
      btn.disabled = true;
      btn.textContent = "Testing...";
    }
    try {
      const msg = await invoke<string>("db_test_connection", { connection });
      showToast(msg);
    } catch (err) {
      showToast(String(err), true);
    } finally {
      if (btn) {
        btn.disabled = false;
        btn.textContent = "Test Connection";
      }
    }
  });

  document.getElementById("db-conn-form")?.addEventListener("submit", async (event) => {
    event.preventDefault();
    const values = collectFormValues();
    if (!values) return;
    const previousId = editingConnectionId;
    try {
      connections = await invoke<DbConnection[]>("db_save_connection", {
        input: { id: previousId, ...values },
      });
      activeConnectionId =
        (previousId && connections.some((c) => c.id === previousId) && previousId) ||
        connections[0]?.id ||
        "";
      if (previousId) {
        tablesByConnection.delete(previousId);
        serverDatabasesByConnection.delete(previousId);
        databaseOverrides.delete(previousId);
      }
      closeConnectionForm();
      renderConnectionSelect();
      await refreshAllDatabases();
      showToast(`Saved ${values.engine.toUpperCase()} connection "${values.name}".`);
    } catch (err) {
      showToast(String(err), true);
    }
  });

  document.getElementById("db-delete-conn-btn")?.addEventListener("click", async () => {
    const active = getActiveConnection();
    if (!active) return;
    const desc =
      active.source === "discovered"
        ? `Remove the auto-discovered SQLite entry "${active.name}" from the list? The database file itself will not be deleted.`
        : `Delete the saved connection "${active.name}"? This does not delete your database.`;
    const confirmed = await openConfirmModal("Delete Connection", desc, "Delete");
    if (!confirmed) return;
    try {
      connections = await invoke<DbConnection[]>("db_delete_connection", { id: active.id });
      if (editingConnectionId === active.id) closeConnectionForm();
      tablesByConnection.delete(active.id);
      serverDatabasesByConnection.delete(active.id);
      databaseOverrides.delete(active.id);
      expandedConnections.delete(active.id);
      activeConnectionId = connections[0]?.id ?? "";
      renderConnectionSelect();
      await refreshAllDatabases();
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
    const prompt = `Explain this ${active?.engine.toUpperCase() || "SQL"} query clearly, check for performance pitfalls or missing indexes, and suggest improvements. Answer in concise markdown:\n\n\`\`\`sql\n${query}\n\`\`\`${schemaHint}`;
    void askDatabaseAi("Query Explanation", prompt);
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
    const prompt = `Write a clean, safe ${active?.engine.toUpperCase() || "SQL"} query for the following request. Put the final query in a single fenced sql code block:\n${ask.trim()}${schemaHint}`;
    const reply = await askDatabaseAi(active?.engine === "redis" ? "Generated Command" : "Generated SQL", prompt);
    const sql = extractSqlFromAi(reply);
    if (!sql) return;
    lastGeneratedSql = sql;
    const input = document.getElementById("db-query-input") as HTMLTextAreaElement | null;
    if (input) {
      input.value = sql;
      input.focus();
    }
    const insertBtn = document.getElementById("db-ai-insert-btn");
    if (insertBtn) insertBtn.classList.remove("hidden");
    showToast("Generated query inserted into the editor.");
  });

  document.getElementById("db-ai-insert-btn")?.addEventListener("click", () => {
    if (!lastGeneratedSql) return;
    const input = document.getElementById("db-query-input") as HTMLTextAreaElement | null;
    if (!input) return;
    input.value = lastGeneratedSql;
    input.focus();
  });

  document.getElementById("db-ai-close-btn")?.addEventListener("click", () => {
    document.getElementById("db-ai-panel")?.classList.add("hidden");
  });
}

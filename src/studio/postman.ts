import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  EVENT_POSTMAN_UPDATED,
  type PostmanCollection,
  type PostmanEnvironment,
  type PostmanFolderNode,
  type PostmanKeyValue,
  type PostmanRequestItem,
  type PostmanWorkspaceData,
} from "../types";
import { openReadOnlyBufferInEditor } from "./editor";
import {
  type HttpMethodFilter,
  collectCollectionRequestIds,
  collectFolderRequestIds,
  computeTriState,
  filterPostmanCollections,
  filterPostmanEnvironments,
  formatPostmanAuthSummary,
  formatPostmanBatchContext,
  formatPostmanCollectionContext,
  formatPostmanCurl,
  formatPostmanEnvironmentContext,
  formatPostmanRequestContext,
  methodBadgeClass,
  resolveTemplateVariables,
} from "./postmanHelpers";
import { escapeHtml, showToast, switchTab } from "./state";

let currentData: PostmanWorkspaceData | null = null;
let activeSubTab: "collections" | "environments" = "collections";
let selectedRequestId: string | null = null;
let selectedCollectionPath: string | null = null;
let selectedEnvRelPath: string | null = null;
let activeEnvRelPath = "";
let activeMethodFilter: HttpMethodFilter = "ALL";
let resolveMode: "resolved" | "raw" = "resolved";
let searchQuery = "";
let loadSeq = 0;
let lastWorkspaceRoot = "";
const selectedBatchIds = new Set<string>();
const collapsedNodes = new Set<string>();
let includeEnvInBatch = false;
let postmanWatchActive = false;
let postmanEventListenerAttached = false;

function getActiveEnvironment(): PostmanEnvironment | null {
  if (!currentData || !activeEnvRelPath) return null;
  return currentData.environments.find((e) => e.sourceRelPath === activeEnvRelPath) ?? null;
}

function updateAutoSyncChip(active: boolean, updatedAtMs?: number): void {
  const chip = document.getElementById("postman-autosync-chip");
  if (!chip) return;
  chip.classList.toggle("hidden", !active);
  if (active && updatedAtMs && updatedAtMs > 0) {
    const t = new Date(updatedAtMs).toLocaleTimeString([], {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
    chip.textContent = `Auto-Sync · ${t}`;
  } else if (active) {
    chip.textContent = "Auto-Sync";
  }
}

export async function startPostmanWatch(): Promise<void> {
  if (!currentData || (currentData.status !== "ready" && currentData.status !== "empty")) {
    updateAutoSyncChip(false);
    return;
  }
  try {
    await invoke("postman_watch_start");
    postmanWatchActive = true;
    updateAutoSyncChip(true, currentData.scannedAtMs);
  } catch {
    postmanWatchActive = false;
    updateAutoSyncChip(false);
  }
}

export async function stopPostmanWatch(): Promise<void> {
  if (!postmanWatchActive) {
    updateAutoSyncChip(false);
    return;
  }
  postmanWatchActive = false;
  updateAutoSyncChip(false);
  try {
    await invoke("postman_watch_stop");
  } catch {
    // Ignore stop errors during teardown
  }
}

function announce(message: string): void {
  const el = document.getElementById("postman-live-region");
  if (el) el.textContent = message;
}

function setUnlinkConfirmVisible(visible: boolean, restoreFocus = false): void {
  const unlinkBtn = document.getElementById("postman-unlink-btn");
  const confirmBar = document.getElementById("postman-unlink-confirm-bar");
  unlinkBtn?.classList.toggle("hidden", visible);
  if (confirmBar) {
    confirmBar.classList.toggle("hidden", !visible);
    confirmBar.classList.toggle("flex", visible);
  }
  if (visible) {
    document.getElementById("postman-unlink-confirm-btn")?.focus();
  } else if (restoreFocus) {
    unlinkBtn?.focus();
  }
}

function setLoadingView(loading: boolean): void {
  const loadingEl = document.getElementById("postman-state-loading");
  if (!loadingEl) return;
  loadingEl.classList.toggle("hidden", !loading);
  loadingEl.classList.toggle("grid", loading);
  if (loading) {
    for (const id of [
      "postman-state-unlinked",
      "postman-state-missing",
      "postman-state-empty",
      "postman-state-ready",
    ]) {
      const el = document.getElementById(id);
      if (el) {
        el.classList.add("hidden");
        el.classList.remove("flex");
      }
    }
  }
}

function findRequestById(collections: PostmanCollection[], id: string | null): PostmanRequestItem | null {
  if (!id) return null;
  const searchFolder = (folder: PostmanFolderNode): PostmanRequestItem | null => {
    for (const req of folder.requests) {
      if (req.id === id) return req;
    }
    for (const sub of folder.folders) {
      const found = searchFolder(sub);
      if (found) return found;
    }
    return null;
  };
  for (const col of collections) {
    for (const req of col.requests) {
      if (req.id === id) return req;
    }
    for (const folder of col.folders) {
      const found = searchFolder(folder);
      if (found) return found;
    }
  }
  return null;
}

function firstRequestId(collections: PostmanCollection[]): string | null {
  const firstInFolder = (folder: PostmanFolderNode): string | null => {
    const first = folder.requests[0];
    if (first) return first.id;
    for (const sub of folder.folders) {
      const found = firstInFolder(sub);
      if (found) return found;
    }
    return null;
  };
  for (const col of collections) {
    const first = col.requests[0];
    if (first) return first.id;
    for (const folder of col.folders) {
      const found = firstInFolder(folder);
      if (found) return found;
    }
  }
  return null;
}

function renderKeyValueTable(
  rows: PostmanKeyValue[],
  emptyLabel: string,
  activeEnv?: PostmanEnvironment | null
): string {
  if (rows.length === 0) {
    return `<p class="text-[11px] text-slate-500">${escapeHtml(emptyLabel)}</p>`;
  }
  const body = rows
    .map((row) => {
      const rowOpacity = row.disabled ? "opacity-50 line-through" : "";
      const displayValue = row.redacted
        ? "[REDACTED]"
        : resolveMode === "resolved"
          ? resolveTemplateVariables(row.value, activeEnv)
          : row.value;
      const valCell = row.redacted
        ? `<span class="inline-block rounded border border-amber-500/30 bg-amber-500/10 px-1.5 py-0.5 font-mono text-[10px] text-amber-300">[REDACTED]</span>`
        : `<span class="break-all font-mono text-[11px] text-slate-200">${escapeHtml(displayValue)}</span>`;
      return `
        <tr class="border-t border-white/[0.06] ${rowOpacity}">
          <td class="w-1/3 py-1.5 pr-3 align-top font-mono text-[11px] text-slate-300">${escapeHtml(row.key)}</td>
          <td class="py-1.5 align-top">${valCell}</td>
        </tr>
      `;
    })
    .join("");
  return `
    <div class="overflow-x-auto rounded border border-white/10 bg-[#0b1120]">
      <table class="w-full border-collapse px-2 text-left">
        <thead>
          <tr class="text-[10px] font-medium text-slate-400">
            <th class="px-2.5 py-1.5">Key</th>
            <th class="px-2.5 py-1.5">Value</th>
          </tr>
        </thead>
        <tbody class="[&_td]:px-2.5">${body}</tbody>
      </table>
    </div>
  `;
}

function renderRequestRow(req: PostmanRequestItem): string {
  const selected = req.id === selectedRequestId;
  const checked = selectedBatchIds.has(req.id);
  const activeCls = selected
    ? "bg-white/10 text-slate-100 border-[var(--studio-primary-border)]"
    : "border-transparent text-slate-300 hover:bg-white/[0.05] hover:text-slate-100";
  return `
    <div class="flex items-center gap-1.5 rounded border px-1.5 py-1 ${activeCls}">
      <input
        type="checkbox"
        data-postman-check-req="${escapeHtml(req.id)}"
        ${checked ? "checked" : ""}
        aria-label="Pilih endpoint ${escapeHtml(req.name)}"
        class="h-3.5 w-3.5 shrink-0 cursor-pointer accent-cyan-400"
      />
      <button
        type="button"
        data-postman-req-id="${escapeHtml(req.id)}"
        class="flex min-w-0 flex-1 items-center gap-2 text-left text-[11px]"
      >
        <span class="w-11 shrink-0 rounded border px-1 py-0.5 text-center font-mono text-[9px] font-semibold ${methodBadgeClass(req.method)}">
          ${escapeHtml(req.method)}
        </span>
        <span class="min-w-0 flex-1 truncate">${escapeHtml(req.name)}</span>
      </button>
    </div>
  `;
}

function renderFolderNode(
  node: PostmanFolderNode,
  colSourcePath: string,
  trail: string
): string {
  const nodeKey = `folder::${colSourcePath}::${trail}/${node.name}`;
  const isOpen = !collapsedNodes.has(nodeKey);
  const ids = collectFolderRequestIds(node);
  const tri = computeTriState(ids, selectedBatchIds);
  const children = [
    ...node.folders.map((sub) => renderFolderNode(sub, colSourcePath, `${trail}/${node.name}`)),
    ...node.requests.map(renderRequestRow),
  ].join("");
  return `
    <details ${isOpen ? "open" : ""} data-postman-node-key="${escapeHtml(nodeKey)}" class="ml-2 border-l border-white/10 pl-2">
      <summary class="flex cursor-pointer select-none items-center gap-1.5 py-1 text-[11px] font-medium text-slate-300 hover:text-slate-100">
        <input
          type="checkbox"
          data-postman-check-folder="${escapeHtml(nodeKey)}"
          data-postman-tri="${tri}"
          ${tri === "all" ? "checked" : ""}
          aria-label="Pilih semua endpoint di folder ${escapeHtml(node.name)}"
          class="h-3.5 w-3.5 shrink-0 cursor-pointer accent-cyan-400"
        />
        <span class="truncate">${escapeHtml(node.name)}</span>
      </summary>
      <div class="space-y-0.5 pt-0.5">${children}</div>
    </details>
  `;
}

function renderActiveEnvDropdown(): void {
  const selectEl = document.getElementById("postman-active-env-select") as HTMLSelectElement | null;
  if (!selectEl || !currentData) return;
  const envs = currentData.environments;
  if (activeEnvRelPath && !envs.some((e) => e.sourceRelPath === activeEnvRelPath)) {
    activeEnvRelPath = "";
  }
  const opts = [
    `<option value="">Tanpa Environment</option>`,
    ...envs.map(
      (e) =>
        `<option value="${escapeHtml(e.sourceRelPath)}" ${
          e.sourceRelPath === activeEnvRelPath ? "selected" : ""
        }>${escapeHtml(e.name)} (${e.values.length})</option>`
    ),
  ];
  selectEl.innerHTML = opts.join("");
  selectEl.value = activeEnvRelPath;
}

function renderMethodFilterBar(): void {
  const bar = document.getElementById("postman-method-filter-bar");
  if (!bar) return;
  bar.classList.toggle("hidden", activeSubTab !== "collections");
  bar.querySelectorAll<HTMLButtonElement>(".postman-method-btn").forEach((btn) => {
    const active = (btn.dataset.method ?? "ALL") === activeMethodFilter;
    btn.setAttribute("aria-pressed", String(active));
    btn.classList.toggle("border-[var(--studio-primary-border)]", active);
    btn.classList.toggle("bg-white/10", active);
    btn.classList.toggle("text-slate-100", active);
    btn.classList.toggle("border-white/10", !active);
    btn.classList.toggle("bg-slate-950", !active);
    btn.classList.toggle("text-slate-400", !active);
  });
}

function renderBatchBar(): void {
  const bar = document.getElementById("postman-batch-bar");
  const countEl = document.getElementById("postman-batch-count");
  const envCb = document.getElementById("postman-batch-include-env") as HTMLInputElement | null;
  if (!bar || !countEl) return;
  const count = selectedBatchIds.size;
  const visible = activeSubTab === "collections" && count > 0;
  bar.classList.toggle("hidden", !visible);
  if (visible) {
    countEl.textContent = `${count} endpoint dipilih`;
    if (envCb) {
      envCb.checked = includeEnvInBatch;
      envCb.disabled = !activeEnvRelPath;
    }
  }
}

function syncIndeterminateCheckboxes(container: HTMLElement): void {
  container.querySelectorAll<HTMLInputElement>("input[data-postman-tri]").forEach((cb) => {
    cb.indeterminate = cb.dataset.postmanTri === "some";
  });
}

function renderTree(): void {
  const treeEl = document.getElementById("postman-tree-list");
  if (!treeEl || !currentData) return;

  const colTab = document.getElementById("postman-tab-collections");
  const envTab = document.getElementById("postman-tab-environments");
  colTab?.setAttribute("aria-selected", String(activeSubTab === "collections"));
  envTab?.setAttribute("aria-selected", String(activeSubTab === "environments"));
  colTab?.classList.toggle("bg-white/10", activeSubTab === "collections");
  colTab?.classList.toggle("text-slate-100", activeSubTab === "collections");
  colTab?.classList.toggle("text-slate-400", activeSubTab !== "collections");
  envTab?.classList.toggle("bg-white/10", activeSubTab === "environments");
  envTab?.classList.toggle("text-slate-100", activeSubTab === "environments");
  envTab?.classList.toggle("text-slate-400", activeSubTab !== "environments");

  renderMethodFilterBar();
  renderBatchBar();

  if (activeSubTab === "collections") {
    const filtered = filterPostmanCollections(
      currentData.collections,
      searchQuery,
      activeMethodFilter
    );
    if (filtered.length === 0) {
      treeEl.innerHTML = `<p class="p-2 text-[11px] text-slate-500">${
        searchQuery || activeMethodFilter !== "ALL"
          ? "Tidak ada endpoint yang cocok dengan filter."
          : "Tidak ada koleksi Postman."
      }</p>`;
      return;
    }

    treeEl.innerHTML = filtered
      .map((col) => {
        const colKey = `col::${col.sourceRelPath}`;
        const isOpen = !collapsedNodes.has(colKey);
        const colIds = collectCollectionRequestIds(col);
        const tri = computeTriState(colIds, selectedBatchIds);
        const itemsHtml = [
          ...col.folders.map((f) => renderFolderNode(f, col.sourceRelPath, "")),
          ...col.requests.map(renderRequestRow),
        ].join("");
        const isColSelected = !selectedRequestId && selectedCollectionPath === col.sourceRelPath;
        const colBtnCls = isColSelected
          ? "border-[var(--studio-primary-border)] bg-white/10 text-slate-100"
          : "border-white/10 bg-slate-900 text-slate-400 hover:text-slate-100";
        return `
          <details ${isOpen ? "open" : ""} data-postman-node-key="${escapeHtml(colKey)}" class="mb-2">
            <summary class="flex cursor-pointer select-none items-center justify-between gap-2 rounded px-1.5 py-1 text-[11px] font-semibold text-slate-200 hover:bg-white/[0.04]">
              <span class="flex min-w-0 flex-1 items-center gap-1.5">
                <input
                  type="checkbox"
                  data-postman-check-col="${escapeHtml(col.sourceRelPath)}"
                  data-postman-tri="${tri}"
                  ${tri === "all" ? "checked" : ""}
                  aria-label="Pilih semua endpoint di koleksi ${escapeHtml(col.name)}"
                  class="h-3.5 w-3.5 shrink-0 cursor-pointer accent-cyan-400"
                />
                <span class="truncate">${escapeHtml(col.name)}</span>
              </span>
              <button
                type="button"
                data-postman-col-path="${escapeHtml(col.sourceRelPath)}"
                title="Pilih ringkasan koleksi untuk dilampirkan ke AI"
                class="shrink-0 rounded border px-1.5 py-0.5 font-mono text-[10px] font-normal ${colBtnCls}"
              >
                ${col.requestCount} ep
              </button>
            </summary>
            <div class="mt-1 space-y-0.5">${itemsHtml || '<p class="px-2 py-1 text-[11px] text-slate-500">Koleksi kosong.</p>'}</div>
          </details>
        `;
      })
      .join("");
    syncIndeterminateCheckboxes(treeEl);
  } else {
    const filtered = filterPostmanEnvironments(currentData.environments, searchQuery);
    if (filtered.length === 0) {
      treeEl.innerHTML = `<p class="p-2 text-[11px] text-slate-500">${
        searchQuery ? "Tidak ada environment yang cocok dengan filter." : "Tidak ada file environment Postman."
      }</p>`;
      return;
    }

    treeEl.innerHTML = filtered
      .map((env) => {
        const selected = env.sourceRelPath === selectedEnvRelPath;
        const activeCls = selected
          ? "bg-white/10 text-slate-100 border-[var(--studio-primary-border)]"
          : "border-transparent text-slate-300 hover:bg-white/[0.05] hover:text-slate-100";
        return `
          <button
            type="button"
            data-postman-env-path="${escapeHtml(env.sourceRelPath)}"
            class="mb-1 flex w-full items-center justify-between gap-2 rounded border px-2.5 py-1.5 text-left text-[11px] ${activeCls}"
          >
            <span class="truncate font-medium">${escapeHtml(env.name)}</span>
            <span class="shrink-0 font-mono text-[10px] text-slate-500">${env.values.length} var</span>
          </button>
        `;
      })
      .join("");
  }
}

function renderInspector(): void {
  const bodyEl = document.getElementById("postman-inspector-body");
  const footerEl = document.getElementById("postman-inspector-footer");
  const footerMeta = document.getElementById("postman-footer-meta");
  if (!bodyEl || !footerEl || !currentData) return;

  if (activeSubTab === "collections") {
    const req = findRequestById(currentData.collections, selectedRequestId);
    if (!req) {
      const col = currentData.collections.find((c) => c.sourceRelPath === selectedCollectionPath) ?? null;
      if (col) {
        const summaryLines: string[] = [];
        const pushReq = (r: PostmanRequestItem, prefix: string): void => {
          summaryLines.push(
            `<li class="flex items-center gap-2 border-t border-white/[0.06] px-2.5 py-1.5 text-[11px]">
              <span class="w-11 shrink-0 rounded border px-1 py-0.5 text-center font-mono text-[9px] font-semibold ${methodBadgeClass(r.method)}">${escapeHtml(r.method)}</span>
              <span class="min-w-0 flex-1 truncate font-mono text-slate-200">${escapeHtml(r.url || "(URL kosong)")}</span>
              <span class="shrink-0 text-slate-400">${escapeHtml(prefix ? `${prefix} / ${r.name}` : r.name)}</span>
            </li>`
          );
        };
        const walk = (f: PostmanFolderNode, trail: string): void => {
          const next = trail ? `${trail} / ${f.name}` : f.name;
          for (const r of f.requests) pushReq(r, next);
          for (const sub of f.folders) walk(sub, next);
        };
        for (const r of col.requests) pushReq(r, "");
        for (const f of col.folders) walk(f, "");

        bodyEl.innerHTML = `
          <div class="space-y-4">
            <div class="space-y-1">
              <h3 class="text-sm font-semibold text-slate-100">${escapeHtml(col.name)}</h3>
              <p class="font-mono text-[11px] text-slate-400">${escapeHtml(col.sourceRelPath)} • ${col.requestCount} endpoint (siap dilampirkan ke AI dengan redaksi otomatis)</p>
            </div>
            <ul class="overflow-hidden rounded border border-white/10 bg-[#0b1120]">
              ${summaryLines.join("") || '<li class="p-3 text-[11px] text-slate-500">Koleksi belum memiliki endpoint.</li>'}
            </ul>
          </div>
        `;
        if (footerMeta) footerMeta.textContent = col.sourceRelPath;
        footerEl.classList.remove("hidden");
        footerEl.classList.add("flex");
        return;
      }

      bodyEl.innerHTML = `<p class="text-xs text-slate-400">Pilih endpoint atau koleksi di panel kiri untuk melihat detail.</p>`;
      footerEl.classList.add("hidden");
      footerEl.classList.remove("flex");
      return;
    }

    const activeEnv = getActiveEnvironment();
    const displayUrl =
      resolveMode === "resolved"
        ? resolveTemplateVariables(req.url || "", activeEnv)
        : req.url || "";

    let bodySection = `<p class="text-[11px] text-slate-500">Tidak ada payload body.</p>`;
    if (req.body.mode !== "none") {
      const langBadge = req.body.language
        ? `<span class="ml-1.5 rounded bg-white/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-slate-300">${escapeHtml(req.body.language)}</span>`
        : "";
      if (req.body.raw !== undefined && req.body.raw !== null) {
        const displayRaw =
          resolveMode === "resolved"
            ? resolveTemplateVariables(req.body.raw, activeEnv)
            : req.body.raw;
        bodySection = `
          <div class="space-y-1.5">
            <div class="text-[11px] text-slate-400">Mode: <span class="font-mono text-slate-200">${escapeHtml(req.body.mode)}</span>${langBadge}</div>
            <pre class="max-h-72 overflow-auto rounded border border-white/10 bg-[#0b1120] p-3 font-mono text-[11px] leading-5 text-slate-200">${escapeHtml(displayRaw)}</pre>
          </div>
        `;
      } else if (req.body.fields.length > 0) {
        bodySection = `
          <div class="space-y-1.5">
            <div class="text-[11px] text-slate-400">Mode: <span class="font-mono text-slate-200">${escapeHtml(req.body.mode)}</span></div>
            ${renderKeyValueTable(req.body.fields, "Tidak ada field body.", activeEnv)}
          </div>
        `;
      } else {
        bodySection = `<p class="text-[11px] text-slate-500">Mode body: ${escapeHtml(req.body.mode)} (kosong).</p>`;
      }
    }

    const resolveToggleHtml = activeEnv
      ? `<div class="inline-flex items-center rounded border border-white/10 bg-slate-900 p-0.5 text-[10px]">
          <button type="button" data-postman-resolve-mode="resolved" class="rounded px-1.5 py-0.5 ${
            resolveMode === "resolved" ? "bg-white/10 text-slate-100" : "text-slate-400 hover:text-slate-200"
          }">Resolved</button>
          <button type="button" data-postman-resolve-mode="raw" class="rounded px-1.5 py-0.5 ${
            resolveMode === "raw" ? "bg-white/10 text-slate-100" : "text-slate-400 hover:text-slate-200"
          }">Raw</button>
        </div>`
      : "";

    const descriptionHtml = req.description
      ? `<p class="rounded border border-white/[0.06] bg-[#0b1120]/70 px-2.5 py-2 text-[11px] leading-relaxed text-slate-300">${escapeHtml(req.description)}</p>`
      : "";

    const authHtml =
      req.auth && req.auth.authType !== "noauth"
        ? `<div class="flex items-center gap-2 text-[11px]">
            <span class="font-medium text-slate-400">Auth:</span>
            <span class="rounded border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 font-mono text-[10px] text-amber-200">${escapeHtml(formatPostmanAuthSummary(req.auth))}</span>
            ${req.auth.inherited ? '<span class="text-[10px] text-slate-500">(inherited)</span>' : ""}
          </div>`
        : "";

    const pathVarsHtml =
      req.pathVariables && req.pathVariables.length > 0
        ? `<div class="space-y-1.5">
            <h4 class="text-xs font-medium text-slate-200">Path Variables (${req.pathVariables.length})</h4>
            ${renderKeyValueTable(req.pathVariables, "Tidak ada path variable.", activeEnv)}
          </div>`
        : "";

    bodyEl.innerHTML = `
      <div class="space-y-4">
        <div class="space-y-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="text-sm font-semibold text-slate-100">${escapeHtml(req.name)}</h3>
            <div class="flex flex-wrap items-center gap-1.5">
              ${resolveToggleHtml}
              <button type="button" data-postman-copy-curl class="btn-neutral h-6 rounded px-2 text-[10px]">Salin cURL</button>
              <button type="button" data-postman-copy-md class="btn-neutral h-6 rounded px-2 text-[10px]">Salin MD</button>
            </div>
          </div>
          <div class="flex items-center gap-2 rounded border border-white/10 bg-[#0b1120] px-2.5 py-2">
            <span class="shrink-0 rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold ${methodBadgeClass(req.method)}">
              ${escapeHtml(req.method)}
            </span>
            <code class="min-w-0 flex-1 break-all font-mono text-[11px] text-slate-100">${escapeHtml(displayUrl || "(URL kosong)")}</code>
          </div>
          ${descriptionHtml}
          ${authHtml}
        </div>
        ${pathVarsHtml}
        <div class="space-y-1.5">
          <h4 class="text-xs font-medium text-slate-200">Query Params (${req.queryParams.length})</h4>
          ${renderKeyValueTable(req.queryParams, "Tidak ada query parameter.", activeEnv)}
        </div>
        <div class="space-y-1.5">
          <h4 class="text-xs font-medium text-slate-200">Headers (${req.headers.length})</h4>
          ${renderKeyValueTable(req.headers, "Tidak ada header.", activeEnv)}
        </div>
        <div class="space-y-1.5">
          <h4 class="text-xs font-medium text-slate-200">Body</h4>
          ${bodySection}
        </div>
      </div>
    `;

    if (footerMeta) footerMeta.textContent = req.sourceRelPath;
    footerEl.classList.remove("hidden");
    footerEl.classList.add("flex");
  } else {
    const env = currentData.environments.find((e) => e.sourceRelPath === selectedEnvRelPath) ?? null;
    if (!env) {
      bodyEl.innerHTML = `<p class="text-xs text-slate-400">Pilih environment di panel kiri untuk melihat daftar variabel.</p>`;
      footerEl.classList.add("hidden");
      footerEl.classList.remove("flex");
      return;
    }

    const kvRows: PostmanKeyValue[] = env.values.map((v) => ({
      key: v.key,
      value: v.value,
      disabled: !v.enabled,
      redacted: v.redacted,
    }));

    bodyEl.innerHTML = `
      <div class="space-y-4">
        <div class="space-y-1">
          <h3 class="text-sm font-semibold text-slate-100">${escapeHtml(env.name)}</h3>
          <p class="font-mono text-[11px] text-slate-400">${escapeHtml(env.sourceRelPath)} • ${env.values.length} variabel (nilai sensitif disamarkan otomatis)</p>
        </div>
        ${renderKeyValueTable(kvRows, "Environment belum memiliki variabel.")}
      </div>
    `;

    if (footerMeta) footerMeta.textContent = env.sourceRelPath;
    footerEl.classList.remove("hidden");
    footerEl.classList.add("flex");
  }
}

function renderIssuesStrip(data: PostmanWorkspaceData): void {
  const strip = document.getElementById("postman-issues-strip");
  const summary = document.getElementById("postman-issues-summary");
  const list = document.getElementById("postman-issues-list");
  if (!strip || !summary || !list) return;

  if (data.issues.length === 0) {
    strip.classList.add("hidden");
    list.classList.add("hidden");
    return;
  }

  strip.classList.remove("hidden");
  summary.textContent = `${data.issues.length} file Postman dilewati karena error parsing atau melebihi batas 5 MB.`;
  list.innerHTML = data.issues
    .map((issue) => {
      const openBtn = issue.canOpenInEditor
        ? `<button type="button" data-postman-issue-open="${escapeHtml(issue.sourceRelPath)}" class="shrink-0 rounded border border-amber-400/40 bg-amber-500/10 px-2 py-0.5 text-[10px] text-amber-200 hover:bg-amber-500/20">Buka JSON</button>`
        : "";
      return `
        <li class="flex items-center justify-between gap-2 rounded border border-amber-500/20 bg-slate-950/60 px-2 py-1">
          <div class="min-w-0 flex-1">
            <span class="font-mono text-[11px] text-amber-100">${escapeHtml(issue.sourceRelPath)}</span>
            <span class="ml-2 text-[11px] text-amber-300/90">${escapeHtml(issue.reason)}</span>
          </div>
          ${openBtn}
        </li>
      `;
    })
    .join("");
}

function renderPostmanPanel(data: PostmanWorkspaceData): void {
  currentData = data;
  setLoadingView(false);
  setUnlinkConfirmVisible(false);

  if (lastWorkspaceRoot !== data.workspaceRoot) {
    lastWorkspaceRoot = data.workspaceRoot;
    selectedRequestId = null;
    selectedCollectionPath = null;
    selectedEnvRelPath = null;
    activeEnvRelPath = "";
    activeMethodFilter = "ALL";
    selectedBatchIds.clear();
    collapsedNodes.clear();
    searchQuery = "";
    const searchInput = document.getElementById("postman-search-input") as HTMLInputElement | null;
    if (searchInput) searchInput.value = "";
  }

  const badge = document.getElementById("postman-status-badge");
  const folderPathEl = document.getElementById("postman-folder-path");
  const headerActions = document.getElementById("postman-header-actions");

  const statusMeta: Record<PostmanWorkspaceData["status"], { label: string; cls: string }> = {
    unlinked: {
      label: "Belum terhubung",
      cls: "border-slate-700 bg-slate-900 text-slate-300",
    },
    missing: {
      label: "Folder tidak ditemukan",
      cls: "border-rose-500/40 bg-rose-500/10 text-rose-300",
    },
    empty: {
      label: "Folder kosong",
      cls: "border-amber-500/40 bg-amber-500/10 text-amber-300",
    },
    ready: {
      label: "Tersinkron",
      cls: "border-emerald-500/40 bg-emerald-500/10 text-emerald-300",
    },
  };

  if (badge) {
    const meta = statusMeta[data.status];
    badge.textContent = meta.label;
    badge.className = `shrink-0 rounded border px-2 py-0.5 text-[10px] font-medium ${meta.cls}`;
  }
  if (folderPathEl) {
    folderPathEl.textContent = data.linkedFolder ?? "";
    folderPathEl.title = data.linkedFolder ?? "";
  }
  if (headerActions) {
    const showActions = data.status !== "unlinked";
    headerActions.classList.toggle("hidden", !showActions);
    headerActions.classList.toggle("flex", showActions);
  }

  renderIssuesStrip(data);

  const states: Record<PostmanWorkspaceData["status"], string> = {
    unlinked: "postman-state-unlinked",
    missing: "postman-state-missing",
    empty: "postman-state-empty",
    ready: "postman-state-ready",
  };

  for (const [st, id] of Object.entries(states)) {
    const el = document.getElementById(id);
    if (!el) continue;
    const active = st === data.status;
    el.classList.toggle("hidden", !active);
    el.classList.toggle("flex", active);
  }

  if (data.status === "missing") {
    const detail = document.getElementById("postman-missing-detail");
    if (detail) {
      detail.textContent =
        data.errorMessage ??
        "Folder Postman yang terhubung tidak ditemukan. Pilih ulang folder atau putuskan tautan.";
    }
    announce("Folder Postman tidak ditemukan.");
    return;
  }

  if (data.status === "ready") {
    const colCountEl = document.getElementById("postman-count-collections");
    const envCountEl = document.getElementById("postman-count-environments");
    if (colCountEl) colCountEl.textContent = String(data.collections.length);
    if (envCountEl) envCountEl.textContent = String(data.environments.length);

    if (activeSubTab === "collections" && data.collections.length === 0 && data.environments.length > 0) {
      activeSubTab = "environments";
    } else if (activeSubTab === "environments" && data.environments.length === 0 && data.collections.length > 0) {
      activeSubTab = "collections";
    }

    // Prune stale batch IDs that no longer exist after refresh
    const validIds = new Set<string>();
    for (const col of data.collections) {
      for (const id of collectCollectionRequestIds(col)) validIds.add(id);
    }
    for (const id of [...selectedBatchIds]) {
      if (!validIds.has(id)) selectedBatchIds.delete(id);
    }

    // AC-5 #1: Preserve selectedCollectionPath on refresh when selectedRequestId is null
    const hasValidCollection = Boolean(
      selectedCollectionPath &&
        data.collections.some((c) => c.sourceRelPath === selectedCollectionPath)
    );
    if (selectedRequestId) {
      if (!findRequestById(data.collections, selectedRequestId)) {
        selectedRequestId = firstRequestId(data.collections);
      }
    } else if (!hasValidCollection) {
      selectedCollectionPath = null;
      selectedRequestId = firstRequestId(data.collections);
    }

    if (!data.environments.some((e) => e.sourceRelPath === selectedEnvRelPath)) {
      selectedEnvRelPath = data.environments[0]?.sourceRelPath ?? null;
    }

    renderActiveEnvDropdown();
    renderTree();
    renderInspector();
    if (postmanWatchActive) {
      updateAutoSyncChip(true, data.scannedAtMs);
    }
    announce(
      `Postman siap: ${data.collections.length} koleksi dan ${data.environments.length} environment.`
    );
  } else if (data.status === "empty") {
    selectedBatchIds.clear();
    if (postmanWatchActive) {
      updateAutoSyncChip(true, data.scannedAtMs);
    }
    announce("Folder Postman terhubung tetapi belum ada file koleksi atau environment valid.");
  } else {
    selectedBatchIds.clear();
    void stopPostmanWatch();
    announce("Folder Postman belum terhubung.");
  }
}

async function openSourceJsonReadOnly(sourceRelPath: string): Promise<void> {
  try {
    const content = await invoke<string>("postman_read_source_file", { sourceRelPath });
    openReadOnlyBufferInEditor(`postman://${sourceRelPath}`, content);
    showToast(`Dibuka (read-only): ${sourceRelPath}`);
  } catch (err) {
    showToast(String(err), true);
  }
}

function getSelectedAiContext(): { text: string; label: string } | null {
  if (!currentData) return null;
  const activeEnv = getActiveEnvironment();
  if (activeSubTab === "collections") {
    const req = findRequestById(currentData.collections, selectedRequestId);
    if (req) {
      return {
        text: formatPostmanRequestContext(req, resolveMode === "resolved" ? activeEnv : null),
        label: `${req.method} ${req.name}`,
      };
    }
    const col = currentData.collections.find((c) => c.sourceRelPath === selectedCollectionPath) ?? null;
    if (col) {
      return {
        text: formatPostmanCollectionContext(col),
        label: `Koleksi ${col.name}`,
      };
    }
    return null;
  }
  const env = currentData.environments.find((e) => e.sourceRelPath === selectedEnvRelPath) ?? null;
  if (!env) return null;
  return {
    text: formatPostmanEnvironmentContext(env),
    label: `Environment ${env.name}`,
  };
}

function getBatchAiContext(): { text: string; count: number } | null {
  if (!currentData || selectedBatchIds.size === 0) return null;
  const requests: PostmanRequestItem[] = [];
  const collectFromFolder = (folder: PostmanFolderNode): void => {
    for (const req of folder.requests) {
      if (selectedBatchIds.has(req.id)) requests.push(req);
    }
    for (const sub of folder.folders) collectFromFolder(sub);
  };
  for (const col of currentData.collections) {
    for (const req of col.requests) {
      if (selectedBatchIds.has(req.id)) requests.push(req);
    }
    for (const folder of col.folders) collectFromFolder(folder);
  }
  if (requests.length === 0) return null;
  const activeEnv = getActiveEnvironment();
  return {
    text: formatPostmanBatchContext(requests, activeEnv, includeEnvInBatch),
    count: requests.length,
  };
}

function attachTextToChat(text: string, label: string): void {
  switchTab("chat");
  const chatInput = document.getElementById("chat-input") as HTMLTextAreaElement | null;
  if (chatInput) {
    appendToInput(chatInput, text);
    showToast(`Konteks Postman (${label}) dilampirkan ke AI Chat.`);
  } else {
    showToast("Input AI Chat tidak tersedia.", true);
  }
}

function attachTextToSquad(text: string, label: string): void {
  switchTab("squad");
  const newBrief = document.getElementById("squad-new-brief") as HTMLTextAreaElement | null;
  const newPanel = document.getElementById("squad-create-form") ?? newBrief?.closest("form");
  const askInput = document.getElementById("squad-ask-input") as
    | HTMLTextAreaElement
    | HTMLInputElement
    | null;

  let attached = false;
  if (newBrief && newPanel && !newPanel.classList.contains("hidden")) {
    appendToInput(newBrief, text);
    attached = true;
  } else if (askInput) {
    appendToInput(askInput, text);
    attached = true;
  }
  if (attached) {
    showToast(`Konteks Postman (${label}) dilampirkan ke Senior Squad.`);
  } else {
    showToast("Input Senior Squad tidak tersedia.", true);
  }
}

async function copyTextToClipboard(text: string, successMsg: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    showToast(successMsg);
  } catch {
    showToast("Gagal menyalin ke clipboard.", true);
  }
}

function appendToInput(el: HTMLTextAreaElement | HTMLInputElement, block: string): void {
  const existing = el.value.trim();
  el.value = existing ? `${existing}\n\n${block}` : block;
  el.dispatchEvent(new Event("input", { bubbles: true }));
  el.focus();
}

export async function loadPostmanData(): Promise<void> {
  const seq = ++loadSeq;
  setLoadingView(true);
  try {
    const data = await invoke<PostmanWorkspaceData>("postman_get_workspace_data");
    if (seq !== loadSeq) return;
    renderPostmanPanel(data);
  } catch (err) {
    if (seq !== loadSeq) return;
    setLoadingView(false);
    showToast(String(err), true);
  }
}

async function handlePickAndLink(): Promise<void> {
  try {
    const result = await invoke<PostmanWorkspaceData | null>("postman_pick_and_link_folder");
    if (!result) return;
    loadSeq++;
    renderPostmanPanel(result);
    void startPostmanWatch();
    showToast("Folder Postman berhasil dihubungkan.");
  } catch (err) {
    showToast(String(err), true);
  }
}

async function handleUnlink(): Promise<void> {
  try {
    const data = await invoke<PostmanWorkspaceData>("postman_unlink_folder");
    loadSeq++;
    renderPostmanPanel(data);
    showToast("Tautan folder Postman diputuskan.");
  } catch (err) {
    showToast(String(err), true);
  }
}

export function setupPostmanEvents(): void {
  document.getElementById("postman-connect-btn")?.addEventListener("click", () => {
    void handlePickAndLink();
  });
  document.getElementById("postman-change-btn")?.addEventListener("click", () => {
    void handlePickAndLink();
  });
  document.getElementById("postman-missing-change-btn")?.addEventListener("click", () => {
    void handlePickAndLink();
  });
  document.getElementById("postman-empty-change-btn")?.addEventListener("click", () => {
    void handlePickAndLink();
  });

  document.getElementById("postman-refresh-btn")?.addEventListener("click", () => {
    void loadPostmanData();
  });
  document.getElementById("postman-empty-refresh-btn")?.addEventListener("click", () => {
    void loadPostmanData();
  });

  document.getElementById("postman-unlink-btn")?.addEventListener("click", () => {
    setUnlinkConfirmVisible(true);
  });
  document.getElementById("postman-unlink-cancel-btn")?.addEventListener("click", () => {
    setUnlinkConfirmVisible(false, true);
  });
  document.getElementById("postman-unlink-confirm-btn")?.addEventListener("click", () => {
    void handleUnlink();
  });
  document.getElementById("postman-missing-unlink-btn")?.addEventListener("click", () => {
    void handleUnlink();
  });
  document.getElementById("postman-unlink-confirm-bar")?.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      setUnlinkConfirmVisible(false, true);
    }
  });

  document.getElementById("postman-manual-form")?.addEventListener("submit", (event) => {
    event.preventDefault();
    const input = document.getElementById("postman-manual-input") as HTMLInputElement | null;
    const folderPath = input?.value.trim() ?? "";
    if (!folderPath) {
      showToast("Masukkan path folder Postman terlebih dahulu.", true);
      input?.focus();
      return;
    }
    void (async () => {
      try {
        const data = await invoke<PostmanWorkspaceData>("postman_link_folder", { folderPath });
        loadSeq++;
        renderPostmanPanel(data);
        void startPostmanWatch();
        if (input) input.value = "";
        showToast("Folder Postman berhasil dihubungkan.");
      } catch (err) {
        showToast(String(err), true);
      }
    })();
  });

  document.getElementById("postman-issues-toggle-btn")?.addEventListener("click", () => {
    document.getElementById("postman-issues-list")?.classList.toggle("hidden");
  });

  document.getElementById("postman-issues-list")?.addEventListener("click", (event) => {
    const target = event.target as HTMLElement | null;
    const btn = target?.closest<HTMLButtonElement>("[data-postman-issue-open]");
    const relPath = btn?.dataset.postmanIssueOpen;
    if (relPath) {
      void openSourceJsonReadOnly(relPath);
    }
  });

  document.getElementById("postman-tab-collections")?.addEventListener("click", () => {
    activeSubTab = "collections";
    renderTree();
    renderInspector();
  });

  document.getElementById("postman-tab-environments")?.addEventListener("click", () => {
    activeSubTab = "environments";
    renderTree();
    renderInspector();
  });

  document.getElementById("postman-search-input")?.addEventListener("input", (event) => {
    searchQuery = (event.target as HTMLInputElement).value;
    renderTree();
  });

  document.getElementById("postman-active-env-select")?.addEventListener("change", (event) => {
    activeEnvRelPath = (event.target as HTMLSelectElement).value;
    renderBatchBar();
    renderInspector();
  });

  document.getElementById("postman-method-filter-bar")?.addEventListener("click", (event) => {
    const target = event.target as HTMLElement | null;
    const btn = target?.closest<HTMLButtonElement>(".postman-method-btn");
    const method = btn?.dataset.method as HttpMethodFilter | undefined;
    if (!method || method === activeMethodFilter) return;
    activeMethodFilter = method;
    renderTree();
  });

  const treeEl = document.getElementById("postman-tree-list");
  treeEl?.addEventListener(
    "toggle",
    (event) => {
      const target = event.target as HTMLDetailsElement | null;
      const key = target?.dataset.postmanNodeKey;
      if (!key) return;
      if (target.open) {
        collapsedNodes.delete(key);
      } else {
        collapsedNodes.add(key);
      }
    },
    true
  );

  treeEl?.addEventListener("click", (event) => {
    const target = event.target as HTMLElement | null;
    if (target instanceof HTMLInputElement && target.type === "checkbox") {
      event.stopPropagation();
      return;
    }
    const colBtn = target?.closest<HTMLButtonElement>("[data-postman-col-path]");
    if (colBtn?.dataset.postmanColPath) {
      event.preventDefault();
      event.stopPropagation();
      selectedCollectionPath = colBtn.dataset.postmanColPath;
      selectedRequestId = null;
      renderTree();
      renderInspector();
      return;
    }
    const reqBtn = target?.closest<HTMLButtonElement>("[data-postman-req-id]");
    if (reqBtn?.dataset.postmanReqId) {
      selectedRequestId = reqBtn.dataset.postmanReqId;
      selectedCollectionPath = null;
      renderTree();
      renderInspector();
      return;
    }
    const envBtn = target?.closest<HTMLButtonElement>("[data-postman-env-path]");
    if (envBtn?.dataset.postmanEnvPath) {
      selectedEnvRelPath = envBtn.dataset.postmanEnvPath;
      renderTree();
      renderInspector();
    }
  });

  treeEl?.addEventListener("change", (event) => {
    const target = event.target as HTMLInputElement | null;
    if (!target || target.type !== "checkbox" || !currentData) return;

    const reqId = target.dataset.postmanCheckReq;
    if (reqId) {
      if (target.checked) selectedBatchIds.add(reqId);
      else selectedBatchIds.delete(reqId);
      renderTree();
      return;
    }

    const colPath = target.dataset.postmanCheckCol;
    if (colPath) {
      const filtered = filterPostmanCollections(
        currentData.collections,
        searchQuery,
        activeMethodFilter
      );
      const col = filtered.find((c) => c.sourceRelPath === colPath);
      if (!col) return;
      const ids = collectCollectionRequestIds(col);
      for (const id of ids) {
        if (target.checked) selectedBatchIds.add(id);
        else selectedBatchIds.delete(id);
      }
      renderTree();
      return;
    }

    const folderKey = target.dataset.postmanCheckFolder;
    if (folderKey) {
      const filtered = filterPostmanCollections(
        currentData.collections,
        searchQuery,
        activeMethodFilter
      );
      const findFolder = (
        nodes: PostmanFolderNode[],
        colSourcePath: string,
        trail: string
      ): PostmanFolderNode | null => {
        for (const n of nodes) {
          const key = `folder::${colSourcePath}::${trail}/${n.name}`;
          if (key === folderKey) return n;
          const nested = findFolder(n.folders, colSourcePath, `${trail}/${n.name}`);
          if (nested) return nested;
        }
        return null;
      };
      for (const col of filtered) {
        const found = findFolder(col.folders, col.sourceRelPath, "");
        if (found) {
          for (const id of collectFolderRequestIds(found)) {
            if (target.checked) selectedBatchIds.add(id);
            else selectedBatchIds.delete(id);
          }
          renderTree();
          return;
        }
      }
    }
  });

  document.getElementById("postman-inspector-body")?.addEventListener("click", (event) => {
    const target = event.target as HTMLElement | null;
    const modeBtn = target?.closest<HTMLButtonElement>("[data-postman-resolve-mode]");
    if (modeBtn?.dataset.postmanResolveMode) {
      resolveMode = modeBtn.dataset.postmanResolveMode === "raw" ? "raw" : "resolved";
      renderInspector();
      return;
    }
    if (target?.closest("[data-postman-copy-curl]") && currentData) {
      const req = findRequestById(currentData.collections, selectedRequestId);
      if (req) {
        const curl = formatPostmanCurl(req, resolveMode === "resolved" ? getActiveEnvironment() : null);
        void copyTextToClipboard(curl, "Perintah cURL (teredaksi) disalin ke clipboard.");
      }
      return;
    }
    if (target?.closest("[data-postman-copy-md]") && currentData) {
      const req = findRequestById(currentData.collections, selectedRequestId);
      if (req) {
        const md = formatPostmanRequestContext(
          req,
          resolveMode === "resolved" ? getActiveEnvironment() : null
        );
        void copyTextToClipboard(md, "Ringkasan Markdown endpoint disalin ke clipboard.");
      }
    }
  });

  document.getElementById("postman-batch-select-all")?.addEventListener("click", () => {
    if (!currentData) return;
    const filtered = filterPostmanCollections(
      currentData.collections,
      searchQuery,
      activeMethodFilter
    );
    for (const col of filtered) {
      for (const id of collectCollectionRequestIds(col)) {
        selectedBatchIds.add(id);
      }
    }
    renderTree();
  });

  document.getElementById("postman-batch-clear")?.addEventListener("click", () => {
    selectedBatchIds.clear();
    renderTree();
  });

  document.getElementById("postman-batch-include-env")?.addEventListener("change", (event) => {
    includeEnvInBatch = (event.target as HTMLInputElement).checked;
  });

  document.getElementById("postman-batch-copy")?.addEventListener("click", () => {
    const batch = getBatchAiContext();
    if (!batch) return;
    void copyTextToClipboard(
      batch.text,
      `Konteks batch (${batch.count} endpoint) disalin ke clipboard.`
    );
  });

  document.getElementById("postman-batch-chat")?.addEventListener("click", () => {
    const batch = getBatchAiContext();
    if (!batch) return;
    attachTextToChat(batch.text, `${batch.count} endpoint`);
  });

  document.getElementById("postman-batch-squad")?.addEventListener("click", () => {
    const batch = getBatchAiContext();
    if (!batch) return;
    attachTextToSquad(batch.text, `${batch.count} endpoint`);
  });

  document.getElementById("postman-open-json-btn")?.addEventListener("click", () => {
    if (!currentData) return;
    const sourceRelPath =
      activeSubTab === "collections"
        ? (findRequestById(currentData.collections, selectedRequestId)?.sourceRelPath ??
            selectedCollectionPath)
        : currentData.environments.find((e) => e.sourceRelPath === selectedEnvRelPath)?.sourceRelPath;
    if (sourceRelPath) {
      void openSourceJsonReadOnly(sourceRelPath);
    }
  });

  document.getElementById("postman-attach-chat-btn")?.addEventListener("click", () => {
    const ctx = getSelectedAiContext();
    if (!ctx) return;
    attachTextToChat(ctx.text, ctx.label);
  });

  document.getElementById("postman-attach-squad-btn")?.addEventListener("click", () => {
    const ctx = getSelectedAiContext();
    if (!ctx) return;
    attachTextToSquad(ctx.text, ctx.label);
  });

  if (!postmanEventListenerAttached) {
    postmanEventListenerAttached = true;
    void listen<PostmanWorkspaceData>(EVENT_POSTMAN_UPDATED, (event) => {
      const payload = event.payload;
      if (!payload) return;
      if (currentData && payload.workspaceRoot !== currentData.workspaceRoot) return;
      renderPostmanPanel(payload);
      updateAutoSyncChip(true, payload.scannedAtMs);
    });
  }
}

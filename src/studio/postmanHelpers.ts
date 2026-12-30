import type {
  PostmanAuthSummary,
  PostmanCollection,
  PostmanEnvironment,
  PostmanFolderNode,
  PostmanRequestItem,
} from "../types";

export const POSTMAN_AI_CONTEXT_MAX_CHARS = 12_000;
const TRUNCATION_NOTE = "\n... [dipotong pada batas 12.000 karakter]";

export type HttpMethodFilter = "ALL" | "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "OTHER";
const KNOWN_METHODS = new Set(["GET", "POST", "PUT", "PATCH", "DELETE"]);

export function matchesHttpMethodFilter(method: string, filter: HttpMethodFilter): boolean {
  if (filter === "ALL") return true;
  const upper = method.toUpperCase();
  if (filter === "OTHER") return !KNOWN_METHODS.has(upper);
  return upper === filter;
}

export function methodBadgeClass(method: string): string {
  switch (method.toUpperCase()) {
    case "GET":
      return "border-emerald-500/30 bg-emerald-500/10 text-emerald-300";
    case "POST":
      return "border-sky-500/30 bg-sky-500/10 text-sky-300";
    case "PUT":
    case "PATCH":
      return "border-amber-500/30 bg-amber-500/10 text-amber-300";
    case "DELETE":
      return "border-rose-500/30 bg-rose-500/10 text-rose-300";
    default:
      return "border-slate-600/50 bg-slate-800 text-slate-300";
  }
}

function requestMatches(
  req: PostmanRequestItem,
  needle: string,
  methodFilter: HttpMethodFilter = "ALL"
): boolean {
  if (!matchesHttpMethodFilter(req.method, methodFilter)) return false;
  if (!needle) return true;
  return (
    req.name.toLowerCase().includes(needle) ||
    req.method.toLowerCase().includes(needle) ||
    req.url.toLowerCase().includes(needle)
  );
}

function filterFolderNode(
  node: PostmanFolderNode,
  needle: string,
  methodFilter: HttpMethodFilter
): PostmanFolderNode | null {
  const folderNameMatches = Boolean(needle) && node.name.toLowerCase().includes(needle);
  const childNeedle = folderNameMatches ? "" : needle;
  const matchedRequests = node.requests.filter((r) =>
    requestMatches(r, childNeedle, methodFilter)
  );
  const matchedFolders = node.folders
    .map((child) => filterFolderNode(child, childNeedle, methodFilter))
    .filter((child): child is PostmanFolderNode => child !== null);
  if (matchedRequests.length === 0 && matchedFolders.length === 0) {
    return null;
  }
  return {
    name: node.name,
    requests: matchedRequests,
    folders: matchedFolders,
  };
}

function countFolderRequests(node: PostmanFolderNode): number {
  return (
    node.requests.length +
    node.folders.reduce((sum, child) => sum + countFolderRequests(child), 0)
  );
}

export function filterPostmanCollections(
  collections: PostmanCollection[],
  query: string,
  methodFilter: HttpMethodFilter = "ALL"
): PostmanCollection[] {
  const needle = query.trim().toLowerCase();
  if (!needle && methodFilter === "ALL") return collections;

  const out: PostmanCollection[] = [];
  for (const col of collections) {
    const colNameMatches = Boolean(needle) && col.name.toLowerCase().includes(needle);
    const childNeedle = colNameMatches ? "" : needle;
    if (colNameMatches && methodFilter === "ALL") {
      out.push(col);
      continue;
    }
    const requests = col.requests.filter((r) => requestMatches(r, childNeedle, methodFilter));
    const folders = col.folders
      .map((f) => filterFolderNode(f, childNeedle, methodFilter))
      .filter((f): f is PostmanFolderNode => f !== null);
    const requestCount =
      requests.length + folders.reduce((sum, f) => sum + countFolderRequests(f), 0);
    if (requestCount > 0) {
      out.push({
        ...col,
        requestCount,
        requests,
        folders,
      });
    }
  }
  return out;
}

export function collectFolderRequestIds(node: PostmanFolderNode): string[] {
  const ids = node.requests.map((r) => r.id);
  for (const child of node.folders) {
    ids.push(...collectFolderRequestIds(child));
  }
  return ids;
}

export function collectCollectionRequestIds(col: PostmanCollection): string[] {
  const ids = col.requests.map((r) => r.id);
  for (const folder of col.folders) {
    ids.push(...collectFolderRequestIds(folder));
  }
  return ids;
}

export function computeTriState(
  ids: string[],
  selectedSet: ReadonlySet<string>
): "none" | "some" | "all" {
  if (ids.length === 0) return "none";
  let count = 0;
  for (const id of ids) {
    if (selectedSet.has(id)) count += 1;
  }
  if (count === 0) return "none";
  if (count === ids.length) return "all";
  return "some";
}

/**
 * Resolves `{{variable}}` placeholders against the active Postman environment.
 * ponytail: simple regex lookup on enabled env vars; secret/redacted values always stay `[REDACTED]`.
 */
export function resolveTemplateVariables(
  text: string,
  activeEnv?: PostmanEnvironment | null
): string {
  if (!text || !activeEnv) return text;
  const map = new Map<string, string>();
  for (const v of activeEnv.values) {
    if (!v.enabled) continue;
    map.set(v.key, v.redacted ? "[REDACTED]" : v.value);
  }
  if (map.size === 0) return text;
  return text.replace(/\{\{\s*([^{}\s]+)\s*\}\}/g, (match, key: string) => {
    return map.has(key) ? (map.get(key) as string) : match;
  });
}

export function filterPostmanEnvironments(
  environments: PostmanEnvironment[],
  query: string
): PostmanEnvironment[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return environments;
  return environments.filter(
    (env) =>
      env.name.toLowerCase().includes(needle) ||
      env.values.some(
        (v) => v.key.toLowerCase().includes(needle) || v.value.toLowerCase().includes(needle)
      )
  );
}

function capContextLength(text: string): string {
  if (text.length <= POSTMAN_AI_CONTEXT_MAX_CHARS) {
    return text;
  }
  const budget = Math.max(0, POSTMAN_AI_CONTEXT_MAX_CHARS - TRUNCATION_NOTE.length);
  return `${text.slice(0, budget)}${TRUNCATION_NOTE}`;
}

export function formatPostmanAuthSummary(auth: PostmanAuthSummary): string {
  const typeLabel = (auth.authType || "auth").trim();
  const detailParts = (auth.details ?? [])
    .filter((d) => !d.disabled)
    .map((d) => `${d.key}: ${d.redacted ? "[REDACTED]" : d.value}`);
  return detailParts.length > 0 ? `${typeLabel} (${detailParts.join(", ")})` : typeLabel;
}

export function formatPostmanRequestContext(
  req: PostmanRequestItem,
  activeEnv?: PostmanEnvironment | null
): string {
  const resolve = (val: string) => resolveTemplateVariables(val, activeEnv);
  const lines: string[] = [
    `[Postman Request: ${req.name}]`,
    `Source: ${req.sourceRelPath}`,
    `${req.method} ${resolve(req.url) || "(URL kosong)"}`,
  ];

  if (req.description) {
    lines.push(`Description: ${req.description}`);
  }
  if (req.auth && req.auth.authType !== "noauth") {
    const inh = req.auth.inherited ? " (inherited)" : "";
    lines.push(`Auth: ${formatPostmanAuthSummary(req.auth)}${inh}`);
  }
  if (req.pathVariables && req.pathVariables.length > 0) {
    lines.push("Path Variables:");
    for (const p of req.pathVariables) {
      const state = p.disabled ? " (nonaktif)" : "";
      lines.push(`- :${p.key} = ${p.redacted ? "[REDACTED]" : resolve(p.value)}${state}`);
    }
  }
  if (req.queryParams.length > 0) {
    lines.push("Query Params:");
    for (const q of req.queryParams) {
      const state = q.disabled ? " (nonaktif)" : "";
      lines.push(`- ${q.key}: ${q.redacted ? "[REDACTED]" : resolve(q.value)}${state}`);
    }
  }
  if (req.headers.length > 0) {
    lines.push("Headers:");
    for (const h of req.headers) {
      const state = h.disabled ? " (nonaktif)" : "";
      lines.push(`- ${h.key}: ${h.redacted ? "[REDACTED]" : resolve(h.value)}${state}`);
    }
  }
  if (req.body.mode !== "none") {
    const langSuffix = req.body.language ? `/${req.body.language}` : "";
    lines.push(`Body (${req.body.mode}${langSuffix}):`);
    if (req.body.raw !== undefined && req.body.raw !== null) {
      lines.push("```");
      lines.push(resolve(req.body.raw));
      lines.push("```");
    } else if (req.body.fields.length > 0) {
      for (const f of req.body.fields) {
        const state = f.disabled ? " (nonaktif)" : "";
        lines.push(`- ${f.key}: ${f.redacted ? "[REDACTED]" : resolve(f.value)}${state}`);
      }
    }
  }

  return capContextLength(lines.join("\n"));
}

export function formatPostmanBatchContext(
  requests: PostmanRequestItem[],
  activeEnv?: PostmanEnvironment | null,
  includeEnv = false
): string {
  if (requests.length === 0) return "";
  const headerLines = [
    `[Postman Batch Context: ${requests.length} endpoint]`,
    activeEnv ? `Active Environment: ${activeEnv.name}` : "Active Environment: (tidak ada)",
  ];
  const sections: string[] = [headerLines.join("\n")];
  let includedCount = 0;

  for (const req of requests) {
    const block = formatPostmanRequestContext(req, activeEnv);
    const candidate = `${sections.join("\n\n")}\n\n${block}`;
    if (candidate.length > POSTMAN_AI_CONTEXT_MAX_CHARS - 120 && includedCount > 0) {
      const skipped = requests.length - includedCount;
      sections.push(
        `... [${skipped} endpoint lainnya dipotong pada batas 12.000 karakter; total disertakan ${includedCount}/${requests.length}]`
      );
      return capContextLength(sections.join("\n\n"));
    }
    sections.push(block);
    includedCount += 1;
  }

  if (includeEnv && activeEnv) {
    sections.push(formatPostmanEnvironmentContext(activeEnv));
  }

  return capContextLength(sections.join("\n\n"));
}

function shellSingleQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

/**
 * Formats a Postman request as a redacted, shell-safe cURL command.
 * All redacted values remain `[REDACTED]`.
 */
export function formatPostmanCurl(
  req: PostmanRequestItem,
  activeEnv?: PostmanEnvironment | null
): string {
  const resolve = (val: string) => resolveTemplateVariables(val, activeEnv);
  const method = (req.method || "GET").toUpperCase();
  const url = resolve(req.url || "");
  const parts: string[] = [`curl -X ${method} ${shellSingleQuote(url)}`];

  const hasAuthHeader = req.headers.some(
    (h) => !h.disabled && h.key.toLowerCase() === "authorization"
  );
  if (!hasAuthHeader && req.auth && req.auth.authType !== "noauth") {
    if (req.auth.authType === "bearer") {
      parts.push(`-H ${shellSingleQuote("Authorization: Bearer [REDACTED]")}`);
    } else if (req.auth.authType === "basic") {
      parts.push(`-H ${shellSingleQuote("Authorization: Basic [REDACTED]")}`);
    } else if (req.auth.authType === "apikey") {
      parts.push(`-H ${shellSingleQuote("X-API-Key: [REDACTED]")}`);
    }
  }

  for (const h of req.headers) {
    if (h.disabled) continue;
    const val = h.redacted ? "[REDACTED]" : resolve(h.value);
    parts.push(`-H ${shellSingleQuote(`${h.key}: ${val}`)}`);
  }

  if (req.body.mode === "raw" || req.body.mode === "graphql") {
    if (req.body.raw) {
      parts.push(`--data-raw ${shellSingleQuote(resolve(req.body.raw))}`);
    }
  } else if (req.body.mode === "urlencoded") {
    for (const f of req.body.fields) {
      if (f.disabled) continue;
      const val = f.redacted ? "[REDACTED]" : resolve(f.value);
      parts.push(`--data-urlencode ${shellSingleQuote(`${f.key}=${val}`)}`);
    }
  } else if (req.body.mode === "formdata") {
    for (const f of req.body.fields) {
      if (f.disabled) continue;
      const val = f.redacted ? "[REDACTED]" : resolve(f.value);
      parts.push(`-F ${shellSingleQuote(`${f.key}=${val}`)}`);
    }
  }

  return parts.join(" \\\n  ");
}

export function formatPostmanEnvironmentContext(env: PostmanEnvironment): string {
  const lines: string[] = [
    `[Postman Environment: ${env.name}]`,
    `Source: ${env.sourceRelPath}`,
    "Variables:",
  ];
  for (const v of env.values) {
    const state = v.enabled ? "" : " (nonaktif)";
    lines.push(`- ${v.key} = ${v.value}${state}`);
  }
  return capContextLength(lines.join("\n"));
}

export function formatPostmanCollectionContext(col: PostmanCollection): string {
  const lines: string[] = [
    `[Postman Collection: ${col.name}]`,
    `Source: ${col.sourceRelPath}`,
    `Total Endpoints: ${col.requestCount}`,
  ];

  const appendRequest = (req: PostmanRequestItem, folderTrail: string[]): void => {
    const prefix = folderTrail.length > 0 ? `[${folderTrail.join(" / ")}] ` : "";
    lines.push(`- ${prefix}${req.method} ${req.url || "(URL kosong)"} — ${req.name}`);
    if (req.headers.length > 0) {
      const hdrs = req.headers
        .filter((h) => !h.disabled)
        .map((h) => `${h.key}: ${h.value}`)
        .join(", ");
      if (hdrs) lines.push(`  Headers: ${hdrs}`);
    }
    if (req.body.mode !== "none" && req.body.raw) {
      const snippet = req.body.raw.replace(/\s+/g, " ").slice(0, 240);
      lines.push(`  Body (${req.body.mode}): ${snippet}`);
    }
  };

  const walkFolder = (node: PostmanFolderNode, trail: string[]): void => {
    const nextTrail = [...trail, node.name];
    for (const req of node.requests) appendRequest(req, nextTrail);
    for (const sub of node.folders) walkFolder(sub, nextTrail);
  };

  for (const req of col.requests) appendRequest(req, []);
  for (const folder of col.folders) walkFolder(folder, []);

  return capContextLength(lines.join("\n"));
}

import test from "node:test";
import assert from "node:assert/strict";
import {
  POSTMAN_AI_CONTEXT_MAX_CHARS,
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
  resolveTemplateVariables,
} from "../src/studio/postmanHelpers.ts";

const sampleCollections = [
  {
    name: "Orders API",
    sourceRelPath: "orders.postman_collection.json",
    requestCount: 2,
    requests: [
      {
        id: "orders.postman_collection.json::0",
        name: "Health Check",
        method: "GET",
        url: "{{baseUrl}}/health",
        headers: [],
        queryParams: [],
        body: { mode: "none", language: null, raw: null, fields: [] },
        sourceRelPath: "orders.postman_collection.json",
      },
    ],
    folders: [
      {
        name: "Auth",
        folders: [],
        requests: [
          {
            id: "orders.postman_collection.json::1.0",
            name: "Login User",
            method: "POST",
            url: "{{baseUrl}}/auth/login",
            headers: [
              { key: "Authorization", value: "[REDACTED]", disabled: false, redacted: true },
              { key: "Content-Type", value: "application/json", disabled: false, redacted: false },
            ],
            queryParams: [{ key: "mode", value: "fast", disabled: false, redacted: false }],
            body: { mode: "raw", language: "json", raw: '{"email":"dev@example.com"}', fields: [] },
            sourceRelPath: "orders.postman_collection.json",
          },
        ],
      },
    ],
  },
];

const sampleEnvironments = [
  {
    name: "Staging",
    sourceRelPath: "staging.postman_environment.json",
    values: [
      { key: "baseUrl", value: "https://api.staging.local", enabled: true, varType: "default", redacted: false },
      { key: "api_key", value: "[REDACTED]", enabled: true, varType: "secret", redacted: true },
    ],
  },
];

test("filterPostmanCollections matches method, url, and nested folder request", () => {
  const byMethod = filterPostmanCollections(sampleCollections, "post");
  assert.equal(byMethod.length, 1);
  assert.equal(byMethod[0].requestCount, 1);
  assert.equal(byMethod[0].requests.length, 0);
  assert.equal(byMethod[0].folders[0].requests[0].name, "Login User");

  const none = filterPostmanCollections(sampleCollections, "nonexistent-xyz");
  assert.equal(none.length, 0);
});

test("filterPostmanEnvironments matches environment name or variable key", () => {
  assert.equal(filterPostmanEnvironments(sampleEnvironments, "baseUrl").length, 1);
  assert.equal(filterPostmanEnvironments(sampleEnvironments, "production").length, 0);
});

test("formatPostmanRequestContext preserves [REDACTED] and enforces 12k char cap", () => {
  const req = sampleCollections[0].folders[0].requests[0];
  const ctx = formatPostmanRequestContext(req);
  assert.match(ctx, /POST \{\{baseUrl\}\}\/auth\/login/);
  assert.match(ctx, /Authorization: \[REDACTED\]/);

  const hugeReq = {
    ...req,
    body: { mode: "raw", language: "json", raw: "x".repeat(20_000), fields: [] },
  };
  const capped = formatPostmanRequestContext(hugeReq);
  assert.ok(capped.length <= POSTMAN_AI_CONTEXT_MAX_CHARS);
  assert.match(capped, /truncated at the 12,000 character limit/);
});

test("formatPostmanEnvironmentContext formats redacted variables cleanly", () => {
  const ctx = formatPostmanEnvironmentContext(sampleEnvironments[0]);
  assert.match(ctx, /\[Postman Environment: Staging\]/);
  assert.match(ctx, /api_key = \[REDACTED\]/);
});

test("formatPostmanCollectionContext summarizes nested endpoints, preserves [REDACTED], and caps at 12k chars", () => {
  const ctx = formatPostmanCollectionContext(sampleCollections[0]);
  assert.match(ctx, /\[Postman Collection: Orders API\]/);
  assert.match(ctx, /GET \{\{baseUrl\}\}\/health — Health Check/);
  assert.match(ctx, /\[Auth\] POST \{\{baseUrl\}\}\/auth\/login — Login User/);
  assert.match(ctx, /Authorization: \[REDACTED\]/);

  const hugeCol = {
    ...sampleCollections[0],
    requestCount: 150,
    requests: Array.from({ length: 150 }, (_, idx) => ({
      ...sampleCollections[0].requests[0],
      id: `huge::${idx}`,
      name: `Endpoint ${idx} ${"A".repeat(80)}`,
      url: `{{baseUrl}}/v1/items/${idx}/${"segment/".repeat(10)}`,
    })),
  };
  const capped = formatPostmanCollectionContext(hugeCol);
  assert.ok(capped.length <= POSTMAN_AI_CONTEXT_MAX_CHARS);
  assert.match(capped, /truncated at the 12,000 character limit/);
});

test("filterPostmanCollections combines methodFilter (GET/POST/OTHER) with text query", () => {
  const withOther = [
    {
      ...sampleCollections[0],
      requestCount: 3,
      requests: [
        ...sampleCollections[0].requests,
        {
          ...sampleCollections[0].requests[0],
          id: "orders::head",
          name: "Options Probe",
          method: "OPTIONS",
          url: "{{baseUrl}}/probe",
        },
      ],
    },
  ];
  const onlyGet = filterPostmanCollections(withOther, "", "GET");
  assert.equal(onlyGet[0].requestCount, 1);
  assert.equal(onlyGet[0].requests[0].method, "GET");

  const onlyOther = filterPostmanCollections(withOther, "", "OTHER");
  assert.equal(onlyOther[0].requestCount, 1);
  assert.equal(onlyOther[0].requests[0].method, "OPTIONS");

  const combined = filterPostmanCollections(withOther, "login", "GET");
  assert.equal(combined.length, 0);

  const combinedPost = filterPostmanCollections(withOther, "login", "POST");
  assert.equal(combinedPost[0].requestCount, 1);
});

test("collectCollectionRequestIds, collectFolderRequestIds, and computeTriState work accurately", () => {
  const colIds = collectCollectionRequestIds(sampleCollections[0]);
  const folderIds = collectFolderRequestIds(sampleCollections[0].folders[0]);
  assert.deepEqual(colIds, [
    "orders.postman_collection.json::0",
    "orders.postman_collection.json::1.0",
  ]);
  assert.deepEqual(folderIds, ["orders.postman_collection.json::1.0"]);

  assert.equal(computeTriState(colIds, new Set()), "none");
  assert.equal(computeTriState(colIds, new Set([colIds[0]])), "some");
  assert.equal(computeTriState(colIds, new Set(colIds)), "all");
  assert.equal(computeTriState([], new Set(colIds)), "none");
});

test("resolveTemplateVariables resolves enabled non-secret vars and keeps secrets [REDACTED]", () => {
  const env = sampleEnvironments[0];
  assert.equal(
    resolveTemplateVariables("{{baseUrl}}/v1?key={{api_key}}&x={{unknown}}", env),
    "https://api.staging.local/v1?key=[REDACTED]&x={{unknown}}"
  );
  assert.equal(resolveTemplateVariables("{{baseUrl}}/v1", null), "{{baseUrl}}/v1");
});

test("formatPostmanBatchContext includes multiple endpoints, optional env, and enforces 12k cap", () => {
  const reqs = [
    sampleCollections[0].requests[0],
    sampleCollections[0].folders[0].requests[0],
  ];
  const batch = formatPostmanBatchContext(reqs, sampleEnvironments[0], true);
  assert.match(batch, /\[Postman Batch Context: 2 endpoint\]/);
  assert.match(batch, /Active Environment: Staging/);
  assert.match(batch, /GET https:\/\/api\.staging\.local\/health/);
  assert.match(batch, /POST https:\/\/api\.staging\.local\/auth\/login/);
  assert.match(batch, /\[Postman Environment: Staging\]/);
  assert.match(batch, /api_key = \[REDACTED\]/);

  const hugeReqs = Array.from({ length: 40 }, (_, i) => ({
    ...reqs[1],
    id: `batch::${i}`,
    name: `Bulk ${i}`,
    body: { mode: "raw", language: "json", raw: "z".repeat(600), fields: [] },
  }));
  const capped = formatPostmanBatchContext(hugeReqs, sampleEnvironments[0], false);
  assert.ok(capped.length <= POSTMAN_AI_CONTEXT_MAX_CHARS);
  assert.match(capped, /more endpoints truncated at the 12,000 character limit/);
});

test("formatPostmanCurl produces redacted shell-safe cURL with resolved URL and inherited auth", () => {
  const req = {
    ...sampleCollections[0].folders[0].requests[0],
    headers: [
      { key: "Content-Type", value: "application/json", disabled: false, redacted: false },
      { key: "X-Secret", value: "[REDACTED]", disabled: false, redacted: true },
    ],
    auth: {
      authType: "bearer",
      inherited: true,
      details: [{ key: "token", value: "[REDACTED]", disabled: false, redacted: true }],
    },
  };
  assert.equal(formatPostmanAuthSummary(req.auth), "bearer (token: [REDACTED])");
  const md = formatPostmanRequestContext(req, sampleEnvironments[0]);
  assert.match(md, /Auth: bearer \(token: \[REDACTED\]\) \(inherited\)/);

  const curl = formatPostmanCurl(req, sampleEnvironments[0]);
  assert.match(curl, /^curl -X POST 'https:\/\/api\.staging\.local\/auth\/login'/);
  assert.match(curl, /-H 'Authorization: Bearer \[REDACTED\]'/);
  assert.match(curl, /-H 'X-Secret: \[REDACTED\]'/);
  assert.match(curl, /--data-raw '\{"email":"dev@example\.com"\}'/);
});

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { URL } from "node:url";
import { runInNewContext } from "node:vm";

const revision = "a".repeat(40);
let activeRevision = revision;
const code = readFileSync(new URL("./viewer-request.js", import.meta.url), "utf8");
const handler = runInNewContext(
  code.replace('import cf from "cloudfront";', "") + "\nhandler;",
  { cf: { kvs: () => ({ get: async () => activeRevision }) } },
);

test("directory indexes and extensionless license route to the same release", async () => {
  for (const [uri, suffix] of [["/", "/index.html"], ["/docs/", "/docs/index.html"], ["/LICENSE", "/LICENSE"]]) {
    assert.equal((await handler({ request: { uri } })).uri, "/releases/" + revision + suffix);
  }
});

test("redirect adds the slash needed by relative links", async () => {
  const response = await handler({ request: { uri: "/docs" } });
  assert.equal(response.statusCode, 308);
  assert.equal(response.headers.location.value, "/docs/");
  assert.equal((await handler({ request: { uri: "//other.example/docs" } })).statusCode, 400);
});

test("explicit release paths keep the requested revision", async () => {
  const olderRelease = "/releases/" + "b".repeat(40) + "/docs/";
  assert.equal((await handler({ request: { uri: olderRelease } })).uri, olderRelease + "index.html");
});

test("www canonicalizes to the apex and preserves repeated query values", async () => {
  const response = await handler({ request: {
    uri: "/docs/",
    headers: { host: { value: "www.modelworkbench.dev" } },
    querystring: { q: { multiValue: [{ value: "a%20b" }, { value: "%2F+c" }] } },
  } });
  assert.equal(response.statusCode, 308);
  assert.equal(response.headers.location.value, "https://modelworkbench.dev/docs/?q=a%20b&q=%2F+c");
});

test("workbench assets stay pinned after the current release changes", async () => {
  const response = await handler({ request: { uri: "/workbench/" } });
  assert.equal(response.statusCode, 307);
  const url = response.headers.location.value;
  assert.equal(url, "/releases/" + revision + "/workbench/");
  activeRevision = "b".repeat(40);
  try {
    const asset = await handler({ request: { uri: url + "engine.wasm" } });
    assert.equal(asset.uri, "/releases/" + revision + "/workbench/engine.wasm");
  } finally {
    activeRevision = revision;
  }
});

test("Markdown discovery and articles preserve the preview or selected release", async () => {
  for (const file of ["/llms.txt", "/docs/models/rollback/index.md"]) {
    const preview = "/releases/" + "b".repeat(40) + file;
    assert.equal((await handler({request:{uri:file}})).uri, "/releases/" + revision + file);
    assert.equal((await handler({request:{uri:preview}})).uri, preview);
  }
});

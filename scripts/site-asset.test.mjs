import assert from "node:assert/strict";
import {once} from "node:events";
import {createServer} from "node:http";
import {createRequire} from "node:module";
import test from "node:test";
import {getSiteAsset} from "./site-asset.mts";

const require = createRequire(new URL("../crates/web/bridge/package.json",import.meta.url));
const {request} = require("@playwright/test");

test("static site assets retry one connection reset and preserve HTTP failures", async t => {
  const attempts = new Map();
  const server = createServer((incoming,response) => {
    const count = (attempts.get(incoming.url) ?? 0) + 1;
    attempts.set(incoming.url,count);
    if (incoming.url === "/missing.model") {
      response.writeHead(404).end("Not found");
      return;
    }
    if (count === 1 || incoming.url === "/always-reset") {
      incoming.socket.destroy();
      return;
    }
    response.writeHead(200,{"Content-Type":"text/plain"}).end("Original reading.");
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  t.after(() => server.close());
  const context = await request.newContext({baseURL:`http://127.0.0.1:${server.address().port}`});
  t.after(() => context.dispose());
  for (const path of ["/index.md", "/docs/_downloads/fixture/retry_window.model"]) {
    const response = await getSiteAsset(context,path);
    assert.equal(response.status(),200);
    assert.equal(await response.text(),"Original reading.");
    assert.equal(attempts.get(path),2);
  }
  const missing = await getSiteAsset(context,"/missing.model");
  assert.equal(missing.status(),404);
  assert.equal(await missing.text(),"Not found");
  assert.equal(attempts.get("/missing.model"),1);
  await assert.rejects(getSiteAsset(context,"/always-reset"),/ECONNRESET|socket hang up/);
  assert.equal(attempts.get("/always-reset"),2);
});

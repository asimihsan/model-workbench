import assert from "node:assert/strict";
import {once} from "node:events";
import {createServer} from "node:http";
import {createRequire} from "node:module";
import test from "node:test";
import {getReadingAsset} from "./site-reading.mjs";

const require = createRequire(new URL("../crates/web/bridge/package.json",import.meta.url));
const {request} = require("@playwright/test");

test("reading assets retry one localhost reset and report persistent failure", async t => {
  const attempts = new Map();
  const server = createServer((incoming,response) => {
    const count = (attempts.get(incoming.url) ?? 0) + 1;
    attempts.set(incoming.url,count);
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
  const response = await getReadingAsset(context,"/index.md");
  assert.equal(response.status(),200);
  assert.equal(await response.text(),"Original reading.");
  assert.equal(attempts.get("/index.md"),2);
  await assert.rejects(getReadingAsset(context,"/always-reset"),/ECONNRESET|socket hang up/);
  assert.equal(attempts.get("/always-reset"),2);
});

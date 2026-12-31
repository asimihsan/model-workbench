import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import fs from "node:fs/promises";
import path from "node:path";

// Independently audit the published inventory, including under a release prefix.
export async function checkMarkdown(root, origin) {
  const manifest = JSON.parse(await fs.readFile(path.join(root, "build.json")));
  const entries = Object.keys(manifest.files).filter(name =>
    name.startsWith("docs/") && name.endsWith("/index.html") &&
    !["docs/search/index.html", "docs/genindex/index.html"].includes(name));
  const expected = [...entries.map(name => name.replace(/html$/, "md")), "index.md", "workbench/index.md", "semantics.md"];
  const catalog = JSON.parse(await fs.readFile(path.join(root, "examples/catalog.json")));
  for (const {id} of catalog.examples) assert(expected.includes("docs/models/" + id + "/index.md"));
  for (const mount of ["/", "/nested/site/"]) {
    const base = new URL(mount, origin);
    async function read(file, type) {
      const url = new URL(file, base);
      assert(url.href.startsWith(base.href));
      const response = await fetch(url, {redirect:"error"});
      assert.equal(response.status, 200, file);
      assert.equal(response.headers.get("Content-Type").split(";")[0], type);
      const bytes = await response.bytes();
      assert.equal(createHash("sha256").update(bytes).digest("hex"), manifest.files[file]);
      return new TextDecoder("utf-8",{fatal:true}).decode(bytes);
    }
    const index = await read("llms.txt", "text/plain");
    assert.match(index, /^# Model Workbench\n\n> /);
    const files = Array.from(index.matchAll(/^- \[.+?\]\(([^)]+)\)$/gm), match => match[1]);
    assert.deepEqual(files.sort(), expected.sort());
    for (const file of files) {
      const body = await read(file, "text/markdown");
      assert.match(body, /^# /);
      if (file === "semantics.md") continue;
      assert.doesNotMatch(body, /rollback-exercise|\{workbench-tutorial\}|^\x60{3}\w+['",]/m);
      if (file === "docs/models/rollback/index.md") {
        assert(body.includes("[Run the interactive investigation](./#rollback-interactive)"));
        assert(body.includes("target/release/model-workbench replay"));
      }
      if (file === "docs/built-in-functions/index.md") {
        assert(body.includes("[Run the retry exercise](./#retry-window)"));
        assert(body.includes("invariant OnePendingCopy =\n  all r in Request:"));
        assert(body.includes("model-workbench check retry_window.model --all"));
      }
      if (file === "docs/how-to/index.md") {
        assert(body.includes("[Run the shared release exercise](./#can-you-reuse-a-trace-after-adding-a-release)"));
      }
      if (file === "docs/delivery-policy-tutorial/index.md") {
        assert(body.includes("[Open the delivery comparison](../../workbench/?example=delivery-policy)"));
      }
      if (file === "docs/tutorial/index.md") {
        assert(body.includes("[Open the two-service exercise](../../workbench/?example=startup-pair)"));
      }
      if (file === "docs/invitation-tutorial/index.md") {
        assert(body.includes("[Compare invitation rules](./#check-what-the-service-promises)"));
        assert(body.includes("[browser workbench](../../workbench/?example=invitation-reissue)"));
      }
      if (file === "docs/recording-tutorial/index.md") {
        assert(body.includes("[Check all three recordings](./#investigate-a-saved-run-in-the-browser)"));
      }
      if (file === "docs/top-up/index.md") {
        assert(body.includes("[Open the transit card editor](./#test-your-prediction)"));
        assert(body.includes("invariant OneFare = credit != Twice"));
        assert(body.includes("model-workbench replay trial.model trial.json"));
      }
      if (file === "docs/fencing/index.md") {
        assert(body.includes("GrantBlocksFirstOldWrite --trace"));
        assert(body.includes("fencing-execution.svg"));
      }
      const html = await read(file.replace(/md$/, "html"), "text/html");
      assert(html.includes('rel="alternate" type="text/markdown" href="index.md"'));
      assert.equal(new URL(html.match(/rel="describedby" href="([^"]+)"/)[1],
        new URL(file,base)).href, new URL("llms.txt", base).href);
      assert.equal(html.split('class="page-copy"').length - 1, file.startsWith("docs/") ? 1 : 0);
      if (file.startsWith("docs/")) assert(html.includes('data-sha256="' + manifest.files[file] + '"'));
    }
  }
}

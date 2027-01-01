// Capture served bytes, not identities inferred from a later build.
import {createHash} from "node:crypto";
import fs from "node:fs";
import {createRequire} from "node:module";
const require=createRequire(new URL("../crates/web/bridge/package.json",import.meta.url));
const sha256=(bytes)=>createHash("sha256").update(bytes).digest("hex");

export async function browserBenchmarkIdentity(page,browser){
  const builds={};
  for(const [variant,prefix] of [["baseline","/baseline"],["candidate",""]]){
    const response=await page.request.get(`${prefix}/build.json`);
    if(!response.ok())throw new Error(`Missing ${variant} build identity: ${response.status()}`);
    const build=await response.json();
    if(build.schema_version!==1)throw new Error("Unsupported browser build identity");
    const artifacts={};
    for(const name of ["pkg/engine-worker.js","pkg/engine.js","pkg/engine_bg.wasm"]){
      const asset=await page.request.get(`${prefix}/${name}`);
      if(!asset.ok())throw new Error(`Missing ${variant} ${name}: ${asset.status()}`);
      const actual=sha256(await asset.body());
      if(actual!==build.artifacts_sha256[name])throw new Error(`Changed ${variant} ${name}`);
      artifacts[name]=actual;
    }
    builds[variant]={revision:build.revision,working_copy_dirty:build.working_copy_dirty,artifacts_sha256:artifacts};
  }
  const harness={};
  for(const name of ["check-browser-workbench.spec.mjs","browser-worker-benchmark-cases.mjs","browser_benchmark_identity.mjs"]){
    harness[name]=sha256(fs.readFileSync(new URL(name,import.meta.url)));
  }
  return {browser:browser.browserType().name(),browser_version:browser.version(),
    playwright_version:require("@playwright/test/package.json").version,node_version:process.version,
    harness_sha256:harness,builds};
}

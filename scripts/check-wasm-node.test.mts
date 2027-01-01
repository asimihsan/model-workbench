import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {mkdtempSync,rmSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import test from "node:test";
import {fileURLToPath} from "node:url";

test("Wasm parity refuses a successful envelope without its report", () => {
  const directory = mkdtempSync(join(tmpdir(),"workbench-node-parity-"));
  try {
    const binding = join(directory,"binding.cjs");
    const fixtures = join(directory,"fixtures.json");
    writeFileSync(binding,`
      exports.execute = () => '{"ok":true}';
      exports.WorkbenchSession = class {
        execute() { return exports.execute(); }
        presentation_sha256() { return undefined; }
        free() {}
      };
    `);
    writeFileSync(fixtures,JSON.stringify([{request:"{}",expected:{ok:true}}]));
    const runner = fileURLToPath(new URL("./check-wasm-node.mts",import.meta.url));
    const run = spawnSync(process.execPath,[runner,binding,fixtures],{encoding:"utf8"});
    assert.ifError(run.error);
    assert.equal(run.status,1,run.stdout);
    assert.match(run.stderr,/Missing successful engine report in case 0/);
  } finally { rmSync(directory,{recursive:true,force:true}); }
});

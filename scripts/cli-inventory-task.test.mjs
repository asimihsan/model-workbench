import assert from "node:assert/strict";
import {execFileSync, spawnSync} from "node:child_process";
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import test from "node:test";
import {fileURLToPath} from "node:url";
import {verifyMappings} from "./webmcp-inventory.mts";

const task = fileURLToPath(new URL("../mise-tasks/check-cli-inventory", import.meta.url));

function checkout(parent, name) {
  const path = join(parent, name);
  mkdirSync(path);
  const git = (...args) => execFileSync("git", ["-C", path, ...args], {encoding: "utf8"}).trim();
  git("init", "--quiet");
  writeFileSync(join(path, "input"), name);
  git("add", "input");
  git("-c", "user.name=CLI inventory test", "-c", "user.email=fixture@example.invalid",
    "-c", "core.hooksPath=/dev/null",
    "commit", "--quiet", "--no-gpg-sign", "-m", name);
  return {path, revision: git("rev-parse", "HEAD")};
}

test("the CLI inventory stamps its own checkout even when called from another Git hook", () => {
  const temp = mkdtempSync(join(tmpdir(), "cli-inventory-task-"));
  try {
    const source = checkout(temp, "source");
    const foreign = checkout(temp, "foreign");
    assert.notEqual(source.revision, foreign.revision);
    const bin = join(temp, "bin");
    mkdirSync(bin);
    writeFileSync(join(bin, "cargo"), `#!/usr/bin/env bash
set -euo pipefail
if [[ \${GIT_DIR+x} || \${GIT_WORK_TREE+x} || \${GIT_INDEX_FILE+x} ]]; then
    echo 'Cargo inherited a foreign Git checkout' >&2
    exit 2
fi
printf 'checkout revision: %s\\n' "$(git rev-parse HEAD)"
printf 'build revision: %s\\n' "$MODEL_WORKBENCH_REVISION"
printf '%s\\n' "$@"
exit 37
`, {mode: 0o755});

    const result = spawnSync("bash", [task], {
      encoding: "utf8",
      env: {
        ...process.env,
        MISE_PROJECT_ROOT: source.path,
        MODEL_WORKBENCH_REVISION: source.revision,
        PATH: `${bin}:${process.env.PATH}`,
        GIT_DIR: join(foreign.path, ".git"),
        GIT_WORK_TREE: foreign.path,
        GIT_INDEX_FILE: join(foreign.path, ".git", "index"),
      },
    });
    // The sentinel ends the fixture after the first Cargo invocation.
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, new RegExp(`^checkout revision: ${source.revision}$`, "m"), result.stderr);
    assert.match(result.stderr, new RegExp(`^build revision: ${source.revision}$`, "m"));
    assert.ok(result.stderr.split("\n").includes(`env.MODEL_WORKBENCH_REVISION="${source.revision}"`));
    assert.ok(!result.stderr.includes(foreign.revision));
  } finally {
    rmSync(temp, {recursive: true, force: true});
  }
});

test("JavaScript inventory callers cannot pass misspelled profile domains", () => {
  assert.throws(() => verifyMappings({cil: ["Check"]}), /unknown inventory domain: cil/);
});

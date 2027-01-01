import {execFileSync} from "node:child_process";
import {mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
let directory = process.env.WORKBENCH_RUNTIME_DIR;
let ownsDirectory = false;
let wireStaged = false;

function stage(task, output) {
  const env = {...process.env, MISE_PROJECT_ROOT: root};
  delete env.NODE_TEST_CONTEXT;
  execFileSync("bash", [join(root, "mise-tasks", task), output], {env, stdio: "inherit"});
}

export function stagedModule(name, {wire = false} = {}) {
  if (!directory) {
    const temporary = mkdtempSync(join(tmpdir(), "workbench-runtime-"));
    process.once("exit", () => rmSync(temporary, {recursive: true, force: true}));
    stage("web/stage-runtime", temporary);
    directory = temporary;
    ownsDirectory = true;
  }
  if (wire && ownsDirectory && !wireStaged) {
    stage("contracts/stage-study-wire", directory);
    wireStaged = true;
  }
  return import(pathToFileURL(resolve(directory, name)));
}

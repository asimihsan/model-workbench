import {execFileSync} from "node:child_process";
import {mkdtempSync,rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {join,resolve} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";

let directory = process.env.WORKBENCH_RUNTIME_DIR;

export function stagedModule(name) {
  if (!directory) {
    const temporary = mkdtempSync(join(tmpdir(),"workbench-runtime-"));
    process.once("exit",() => rmSync(temporary,{recursive:true,force:true}));
    const root = fileURLToPath(new URL("../",import.meta.url));
    execFileSync("bash",[join(root,"mise-tasks/web/stage-runtime"),temporary],{
      env:{...process.env,MISE_PROJECT_ROOT:root},
      stdio:"inherit",
    });
    directory = temporary;
  }
  return import(pathToFileURL(resolve(directory,name)));
}

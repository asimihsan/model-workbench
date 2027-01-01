import {readFileSync, readdirSync} from "node:fs";
import {join} from "node:path";

// Sample the Linux browser process tree. RSS can count shared pages more than once.
export function treeRss(pid) {
  const pending = [pid];
  const seen = new Set();
  let kib = 0;
  while (pending.length) {
    const child = pending.pop();
    if (seen.has(child)) continue;
    seen.add(child);
    const proc = `/proc/${child}`;
    try {
      const status = readFileSync(join(proc, "status"), "utf8");
      kib += Number(/^VmRSS:\s+(\d+)\s+kB/m.exec(status)?.[1] ?? 0);
      for (const task of readdirSync(join(proc, "task"))) {
        const children = readFileSync(join(proc, "task", task, "children"), "utf8").trim();
        if (children) pending.push(...children.split(/\s+/).map(Number));
      }
    } catch (error) {
      if (error.code !== "ENOENT" && error.code !== "ESRCH") throw error;
    }
  }
  return kib;
}

// Local QA server: serve the SAME production bundle at root and a nested mount.
import http from "node:http";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = path.resolve(process.env.WORKBENCH_WEB_DIST || fileURLToPath(new URL("../target/web", import.meta.url)));
const port = Number(process.env.WORKBENCH_WEB_PORT || 4791);
const types = { ".html": "text/html;charset=utf-8", ".js": "text/javascript;charset=utf-8", ".mjs": "text/javascript;charset=utf-8", ".wasm": "application/wasm", ".css": "text/css;charset=utf-8", ".json": "application/json;charset=utf-8", ".model": "text/plain;charset=utf-8" };
const server = http.createServer(async (request, response) => {
  try {
    let pathname = decodeURIComponent(new URL(request.url, "http://127.0.0.1").pathname);
    if (pathname === "/nested/workbench") { response.writeHead(301, { Location: "/nested/workbench/" }).end(); return; }
    if (pathname.startsWith("/nested/workbench/")) pathname = pathname.slice("/nested/workbench".length);
    let servingRoot = root;
    if (process.env.WORKBENCH_BASELINE_DIST && pathname.startsWith("/baseline/")) {
      servingRoot = path.resolve(process.env.WORKBENCH_BASELINE_DIST);
      pathname = pathname.slice("/baseline".length);
    }
    let filename = path.resolve(servingRoot, `.${pathname}`);
    if (filename !== servingRoot && !filename.startsWith(`${servingRoot}${path.sep}`)) { response.writeHead(403).end(); return; }
    if ((await fs.stat(filename)).isDirectory()) filename = path.join(filename, "index.html");
    response.writeHead(200, { "Content-Type": types[path.extname(filename)] || "application/octet-stream", "Cache-Control": "no-store" });
    response.end(await fs.readFile(filename));
  } catch { response.writeHead(404).end("Not found"); }
});
server.listen(port, "127.0.0.1", () => console.log(`Workbench browser QA: http://127.0.0.1:${port}`));
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => server.close(() => process.exit(0)));

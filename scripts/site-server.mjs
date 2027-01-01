import assert from "node:assert/strict";
import fs from "node:fs/promises";
import http from "node:http";
import path from "node:path";

export async function serveSite(dist) {
  const types = {".md":"text/markdown;charset=utf-8", ".txt":"text/plain;charset=utf-8", ".html":"text/html;charset=utf-8", ".js":"text/javascript;charset=utf-8", ".mjs":"text/javascript;charset=utf-8", ".css":"text/css;charset=utf-8", ".wasm":"application/wasm", ".png":"image/png", ".svg":"image/svg+xml", ".json":"application/json;charset=utf-8", ".model":"text/plain;charset=utf-8"};
  const server = http.createServer(async (request,response)=>{
    try {
      let pathname = decodeURIComponent(new URL(request.url,"http://localhost").pathname);
      if(pathname==="/nested/site") { response.writeHead(301,{Location:"/nested/site/"}).end();return; }
      if(pathname.startsWith("/nested/site/")) pathname=pathname.slice("/nested/site".length);
      let filename=path.resolve(dist,`.${pathname}`);
      if(filename!==dist&&!filename.startsWith(`${dist}${path.sep}`)){response.writeHead(403).end();return;}
      if((await fs.stat(filename)).isDirectory()) filename=path.join(filename,"index.html");
      response.writeHead(200,{"Content-Type":types[path.extname(filename)]||"application/octet-stream","Cache-Control":"no-store"});
      response.end(await fs.readFile(filename));
    }catch{response.writeHead(404).end("Not found");}
  });
  await fs.access(path.join(dist,"workbench/pkg/engine_bg.wasm"));
  await new Promise((resolve,reject)=>{server.once("error",reject);server.listen(0,"127.0.0.1",resolve);});
  const address=server.address();
  assert(address&&typeof address!=="string");
  const origin=`http://127.0.0.1:${address.port}`;
  return {server, origin};
}

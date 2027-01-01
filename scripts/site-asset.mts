import type {APIRequestContext} from "../crates/web/bridge/node_modules/@playwright/test/index.js";

// The harness reads immutable assets from the loopback site server. Retry one
// connection reset and leave response status and byte checks to each caller.
export function getSiteAsset(request: APIRequestContext, url: string) {
  return request.get(url,{maxRetries:1});
}

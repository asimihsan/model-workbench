import type {WorkerRequest} from "./worker-request.mjs";
import type {WorkerResponse} from "./worker-response.mjs";

export const request: WorkerRequest = {id: "1", revision: "2", request: "{}"};
export const withoutDigest: WorkerResponse = {type: "result", id: "1", revision: "2", response: "{}"};
export const nullDigest: WorkerResponse = {...withoutDigest, presentation_sha256: null};
// @ts-expect-error An operation starts only with a request and revision identity.
export const incomplete: WorkerResponse = {type: "started", id: "1"};
// @ts-expect-error A ready packet has no response.
export const excess: WorkerResponse = {type: "ready", response: "{}"};
// @ts-expect-error A Worker result carries the raw JSON string.
export const parsed: WorkerResponse = {type: "result", id: "1", revision: "2", response: {}};

export function describe(packet: WorkerResponse): string {
  switch (packet.type) {
    case "ready": return "ready";
    case "started": return packet.revision;
    case "result": return packet.response;
    case "error": return packet.message;
    default: {
      const unexpected: never = packet;
      return unexpected;
    }
  }
}

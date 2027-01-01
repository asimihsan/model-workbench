import {readFile} from "node:fs/promises";

export const checkRoots = Object.freeze({
  "check-v2": "Report",
  "check-all-v2": "Envelope",
  "study-safety-batch-v1": "StudyBatchReport",
});

export async function readCases(path) {
  return (await readFile(path, "utf8")).trimEnd().split("\n").map(line => JSON.parse(line));
}

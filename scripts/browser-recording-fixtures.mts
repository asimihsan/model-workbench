import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import type {RecordingRequest} from "@workbench/recording-request";

type ResponseRequest = Extract<RecordingRequest, {operation: "recording_response"}>;
type GroundingBinding = NonNullable<ResponseRequest["grounding"]>[number];
type RequestAtom = Extract<GroundingBinding["value"], {kind: "atom"}>;

export function fixtureObject(value: unknown): Record<string, unknown> {
  assert(value && typeof value === "object" && !Array.isArray(value), "Expected a fixture object");
  return value as Record<string, unknown>;
}

export function fixtureList(value: unknown): unknown[] {
  assert(Array.isArray(value), "Expected a fixture list");
  return value;
}

function assertRequestAtom(value: unknown): asserts value is RequestAtom {
  const request = fixtureObject(value);
  const atom = fixtureObject(request["value"]);
  assert(request["kind"] === "atom" && typeof atom["sort"] === "string" && typeof atom["name"] === "string",
    "Expected the recorded delivery request atom");
}

export async function readFixtureJson(path: string | URL): Promise<unknown> {
  return JSON.parse(await readFile(path, "utf8"));
}

// Inspect the independent fixture without rebuilding the recorded atom.
export function recordedGrounding(step: unknown): GroundingBinding[] {
  const args = fixtureList(fixtureObject(step)["arguments"]);
  const request = args.map(fixtureObject).find(argument => argument["name"] === "request");
  const requestValue = request?.["value"];
  assertRequestAtom(requestValue);
  return [{name: "r", value: requestValue}];
}

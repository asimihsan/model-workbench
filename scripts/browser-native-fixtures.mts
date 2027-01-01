import {readFileSync, type PathLike} from "node:fs";

interface Fixture {
  request: string;
  expected: unknown;
}

export function readNativeFixtures(path: PathLike): Fixture[] {
  const input: unknown = JSON.parse(readFileSync(path, "utf8"));
  if (!Array.isArray(input)) throw new Error("native fixtures must be an array");
  return input.map((value: unknown, index) => {
    if (typeof value !== "object" || value === null ||
        !("request" in value) || typeof value.request !== "string" || !("expected" in value)) {
      throw new Error(`invalid native parity fixture ${index}`);
    }
    return {request: value.request, expected: value.expected};
  });
}

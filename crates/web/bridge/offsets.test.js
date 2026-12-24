import { test } from "node:test";
import assert from "node:assert/strict";
import { editorText, utf8ToEditorUtf16, utf8ToUtf16 } from "./offsets.js";

test("UTF-8 diagnostics map to UTF-16 positions without splitting characters", () => {
  const source = "aé🦀z";
  assert.deepEqual([0, 1, 3, 7, 8].map((offset) => utf8ToUtf16(source, offset)), [0, 1, 2, 4, 5]);
  assert.equal(utf8ToUtf16(source, 2), 1);
  assert.equal(utf8ToUtf16(source, 5), 2);
  assert.equal(utf8ToUtf16(source, 100), 5);
  assert.equal(utf8ToUtf16(source, -5), 0);
});


test("raw UTF-8 positions account for CRLF, standalone CR, Unicode and every newline boundary", () => {
  const source = "a\r\né🦀\rb\nc";
  assert.equal(editorText(source), "a\né🦀\nb\nc");
  // Positions immediately before CR, between CR/LF, after LF, inside UTF-8
  // code points, after an astral character and around standalone CR/LF.
  const bytes = [0, 1, 2, 3, 4, 5, 7, 9, 10, 11, 12, 13, 999, -1];
  assert.deepEqual(bytes.map((offset) => utf8ToEditorUtf16(source, offset)),
    [0, 1, 2, 2, 2, 3, 3, 5, 6, 7, 8, 9, 9, 0]);
  const lines = "é\r\n🦀\r\nmissing";
  const start = new TextEncoder().encode(lines.slice(0, lines.indexOf("missing"))).length;
  assert.equal(utf8ToEditorUtf16(lines, start), 5);
  assert.equal(utf8ToEditorUtf16(lines, start + 7), 12);
});

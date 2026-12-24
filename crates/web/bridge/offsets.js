/** Clamp a UTF-8 byte offset to a source boundary and return its UTF-16 position. */
export function utf8ToUtf16(source, byteOffset) {
  const bytes = new TextEncoder().encode(source);
  let end = Math.max(0, Math.min(bytes.length, Math.trunc(byteOffset)));
  const decoder = new TextDecoder("utf-8", { fatal: true });
  while (end > 0) {
    try { return decoder.decode(bytes.subarray(0, end)).length; }
    catch { end -= 1; }
  }
  return 0;
}

/** CodeMirror's default line splitting treats CRLF and standalone CR as LF. */
export function editorText(source) {
  return source.replace(/\r\n?/g, "\n");
}

/** Map raw engine bytes into the normalized editor document's UTF-16 offsets. */
export function utf8ToEditorUtf16(source, byteOffset) {
  return editorText(source.slice(0, utf8ToUtf16(source, byteOffset))).length;
}

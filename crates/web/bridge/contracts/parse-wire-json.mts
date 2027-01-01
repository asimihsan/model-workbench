export function parseWireJson(raw: string): unknown {
  const reply: unknown = JSON.parse(raw);
  const objects: Set<string>[] = [];
  // The native parser has checked the syntax. Walk the raw string tokens so
  // repeated keys cannot disappear before validation, even when escaped.
  const tokens = /"(?:[^"\\]|\\[\s\S])*"([ \t\r\n]*:)?|[{}]/g;
  for (const match of raw.matchAll(tokens)) {
    const token = match[0];
    const colon = match[1];
    if (token === "{") {
      objects.push(new Set());
    } else if (token === "}") {
      objects.pop();
    } else if (colon !== undefined) {
      const key: string = JSON.parse(token.slice(0, -colon.length));
      const object = objects.at(-1);
      if (!object || object.has(key)) throw new TypeError("Duplicate key in engine reply");
      object.add(key);
    }
  }
  return reply;
}

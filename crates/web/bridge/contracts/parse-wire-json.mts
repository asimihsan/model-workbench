function whitespace(character: string | undefined): boolean {
  return character === " " || character === "\t" || character === "\r" || character === "\n";
}

export function parseWireJson(raw: string): unknown {
  const reply: unknown = JSON.parse(raw);
  const objects: Set<string>[] = [];
  // JSON.parse checks the syntax first. Scan original keys without a regular
  // expression stack, even when a quoted artifact is several megabytes long.
  for (let index = 0; index < raw.length; index++) {
    switch (raw[index]) {
      case "{":
        objects.push(new Set());
        break;
      case "}":
        objects.pop();
        break;
      case '"': {
        const start = index++;
        while (raw[index] !== '"') {
          if (raw[index] === "\\") index++;
          index++;
        }
        const end = index + 1;
        let next = end;
        while (whitespace(raw[next])) next++;
        if (raw[next] !== ":") break;
        const key: string = JSON.parse(raw.slice(start, end));
        const object = objects.at(-1);
        if (!object || object.has(key)) throw new TypeError("Duplicate key in engine reply");
        object.add(key);
        break;
      }
    }
  }
  return reply;
}

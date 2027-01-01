const bytes = new TextEncoder();

export function ownFields(value: unknown, fields: object): Record<string, unknown> | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value) ||
      Object.keys(value).some(key => !Object.hasOwn(fields,key))) return;
  const args = value as Record<string, unknown>;
  const snapshot: Record<string, unknown> = Object.create(null);
  for (const key of Object.keys(fields)) {
    if (!Object.hasOwn(args,key)) continue;
    const supplied = args[key];
    if (supplied === undefined) return;
    snapshot[key] = supplied;
  }
  return snapshot;
}

export function validText(value: unknown, max: number): boolean {
  return typeof value === "string" && value.length <= max && value.trim() !== "" &&
    !/[\uD800-\uDFFF]/u.test(value) && bytes.encode(value).length <= max;
}

export function validTextFields(args: Record<string, unknown>, limits: Record<string, number>): boolean {
  return Object.entries(limits).every(([key, max]) =>
    !Object.hasOwn(args,key) || validText(args[key],max));
}

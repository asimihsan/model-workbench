import Ajv from "ajv/dist/2020.js";

const draft = "https://json-schema.org/draft/2020-12/schema";
const maps = ["$defs", "properties"];
const branches = ["allOf", "anyOf", "oneOf", "prefixItems"];
const children = ["additionalProperties", "else", "if", "items", "not", "then"];
const scalars = ["$schema", "$ref", "title", "description", "enum", "const", "format", "type",
  "minimum", "maximum", "minItems", "maxItems", "minLength", "maxLength", "pattern", "required", "default", "uniqueItems"];
const keywords = new Set([...maps, ...branches, ...children, ...scalars]);
const widths = new Map([["uint8", 255], ["uint32", 4294967295], ["uint", 4294967295]]);
const approvedActions = new Set(["object", "array", "required,object"]);
const escape = name => name.replaceAll("~", "~0").replaceAll("/", "~1");

function safeLiteral(value) {
  if (typeof value === "number") return Number.isSafeInteger(value);
  if (value && typeof value === "object") return Object.values(value).every(safeLiteral);
  return true;
}

export function strictCompiler(options = {}) {
  return new Ajv({
    ...options, strict: true, ownProperties: true, coerceTypes: false, useDefaults: false,
    removeAdditional: false,
  });
}

export function projectSchema(original, {target, rewrites = {}}) {
  if (target !== "wasm32") throw new Error("Expected an explicit wasm32 schema producer");
  if (original.$schema !== draft) throw new Error("Expected a Draft 2020-12 schema");

  const result = structuredClone(original);
  const used = new Set();
  function visit(node, path) {
    const fail = message => { throw new Error(`#${path}: ${message}`); };
    if (typeof node === "boolean") return;
    if (!node || typeof node !== "object" || Array.isArray(node)) fail("expected a schema");
    for (const key of Object.keys(node)) {
      if (!keywords.has(key)) fail(`unsupported schema keyword ${key}`);
    }
    if ("$ref" in node && (typeof node.$ref !== "string" || !/^#\/\$defs\/[^/]+$/.test(node.$ref))) {
      fail("expected a local definition reference");
    }
    if ("$schema" in node && (path || node.$schema !== draft)) fail("unexpected schema dialect");
    for (const bound of ["minimum", "maximum"]) {
      if (bound in node && !Number.isSafeInteger(node[bound])) fail(`unsafe numeric ${bound}`);
    }
    for (const key of ["const", "enum", "default"]) {
      if (!safeLiteral(node[key])) fail(`unsafe numeric literal in ${key}`);
    }
    const types = Array.isArray(node.type) ? node.type : [node.type];
    for (const bound of ["minLength", "maxLength"]) {
      if (bound in node && (!types.includes("string") || !Number.isSafeInteger(node[bound]) || node[bound] < 0)) {
        fail(`invalid string ${bound}`);
      }
    }
    if ("uniqueItems" in node && (!types.includes("array") || typeof node.uniqueItems !== "boolean")) {
      fail("uniqueItems requires an array and a boolean");
    }
    if (node.minLength > node.maxLength) fail("empty string length range");
    if (types.includes("number")) fail("unsupported floating-point schema");
    if ("format" in node) {
      const cap = widths.get(node.format);
      if (cap === undefined) fail(`unsupported numeric format ${node.format}`);
      const nullable = Array.isArray(node.type) && node.type.length === 2 &&
        node.type.includes("integer") && node.type.includes("null");
      if (node.type !== "integer" && !nullable) fail("expected an integer or nullable integer");
      node.minimum = Math.max(0, node.minimum ?? 0);
      node.maximum = Math.min(cap, node.maximum ?? cap);
      if (node.minimum > node.maximum) fail("empty numeric range");
      delete node.format;
    }
    if (types.includes("integer") && (!("minimum" in node) || !("maximum" in node))) {
      fail("integer transport requires explicit safe bounds or a known format");
    }

    for (const key of maps) {
      if (key in node) {
        for (const [name, child] of Object.entries(node[key])) visit(child, `${path}/${key}/${escape(name)}`);
      }
    }
    for (const key of branches) {
      if (key in node) node[key].forEach((child, index) => visit(child, `${path}/${key}/${index}`));
    }
    for (const key of children) {
      if (key in node) visit(node[key], `${path}/${key}`);
    }

    if (!Object.hasOwn(rewrites, path)) return;
    const actions = rewrites[path];
    if (!Array.isArray(actions) || actions.some(action => typeof action !== "string" || action.includes(",")) ||
        !approvedActions.has(actions.join(","))) {
      fail("malformed conditional rewrite");
    }
    const missing = (node.required ?? []).filter(key => !Object.hasOwn(node.properties ?? {}, key));
    if (Object.hasOwn(node, "additionalProperties")) fail("rewrite changes evaluated properties");
    if (actions.includes("required")) {
      if (!missing.length) fail("stale required rewrite");
      node.properties ??= {};
      for (const key of missing) {
        Object.defineProperty(node.properties, key, {value: true, enumerable: true, writable: true, configurable: true});
      }
    } else if (missing.length) {
      fail("unreviewed required rewrite");
    }

    const objectKeys = ["properties", "required"].filter(key => Object.hasOwn(node, key));
    const arrayKeys = ["items", "minItems", "maxItems"].filter(key => Object.hasOwn(node, key));
    const type = actions.includes("object") ? "object" : actions.includes("array") ? "array" : undefined;
    if (type) {
      const group = type === "object" ? objectKeys : arrayKeys;
      if ("type" in node || !group.length || (objectKeys.length && arrayKeys.length) ||
          ("prefixItems" in node && arrayKeys.includes("items"))) {
        fail("object or array keywords cannot be scoped independently");
      }
      const typed = {type};
      for (const key of group) {
        typed[key] = node[key];
        delete node[key];
      }
      (node.allOf ??= []).push({anyOf: [{not: {type}}, typed]});
    }
    used.add(path);
  }
  visit(result, "");
  for (const path of Object.keys(rewrites)) {
    if (!used.has(path)) throw new Error(`#${path}: unused rewrite`);
  }
  return result;
}

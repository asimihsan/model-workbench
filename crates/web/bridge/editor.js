// Adapted to a narrow global bridge from SheepText's CodeMirror host pattern.
// The source model is plain text; language colouring has no semantic authority.
import { basicSetup } from "codemirror";
import { EditorState, Prec } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { StreamLanguage } from "@codemirror/language";
import { lintGutter, setDiagnostics } from "@codemirror/lint";
import { editorText, utf8ToEditorUtf16 } from "./offsets.js";

const editors = new Map();
let nextHandle = 1;
const modelLanguage = StreamLanguage.define({
  token(stream) {
    if (stream.eatSpace()) return null;
    if (stream.match("//")) { stream.skipToEnd(); return "comment"; }
    if (stream.match(/\b(model|sig|enum|record|const|var|fn|init|action|when|where|fact|predicate|invariant|temporal|scenario|extends|scope|exactly|bind|assume|find|instance|reachable|check|expect|in|all|any|map|if|then|else|match|is|and|or|not|implies|union)\b/)) return "keyword";
    if (stream.match(/\b(true|false)\b/)) return "bool";
    if (stream.match(/\b\d+\b/)) return "number";
    if (stream.match(/[A-Z][A-Za-z0-9_]*/)) return "typeName";
    stream.next();
    return null;
  },
});

globalThis.WorkbenchEditor = {
  initialExample() { return new URL(globalThis.location.href).searchParams.get("example") || "startup"; },
  mount(host, initial, onChange, onRun, onCursor) {
    const handle = nextHandle++;
    const entry = { suppress: false, view: null, rawSource: initial };
    const reportSelection = (state) => {
      const { selection, doc } = state;
      const { from, to } = selection.main;
      const line = doc.lineAt(from);
      const comment = line.text.indexOf("//");
      if (selection.ranges.length !== 1 || (comment >= 0 && from >= line.from + comment)) {
        onCursor(0, 0);
      } else {
        onCursor(from, to);
      }
    };
    entry.view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: initial,
        extensions: [
          basicSetup, modelLanguage, lintGutter(), EditorView.lineWrapping,
          Prec.highest(keymap.of([
            { key: "Mod-Enter", run: () => { onRun(); return true; } },
            { key: "Alt-Enter", run: () => {
              document.querySelector("#source-actions button:first-child")?.click();
              return true;
            } },
          ])),
          EditorView.contentAttributes.of({ "aria-label": "Model source", "spellcheck": "false" }),
          EditorView.updateListener.of((update) => {
            if (update.selectionSet && !update.docChanged && !entry.suppress) {
              reportSelection(update.state);
            }
            if (update.docChanged && !entry.suppress) {
              const text = update.state.doc.toString();
              // User edits create a new LF source. Programmatic imports retain
              // exact raw bytes until the user changes the document.
              entry.rawSource = text;
              queueMicrotask(() => {
                if (entry.rawSource === text && entry.view.state.doc.toString() === text) {
                  onChange(text);
                  reportSelection(entry.view.state);
                }
              });
            }
          }),
        ],
      }),
    });
    editors.set(handle, entry);
    return handle;
  },
  setText(handle, text) {
    const entry = editors.get(handle);
    if (!entry) return;
    entry.rawSource = text;
    entry.suppress = true;
    try { entry.view.dispatch({ changes: { from: 0, to: entry.view.state.doc.length, insert: text } }); }
    finally { entry.suppress = false; }
    this.clearDiagnostics(handle);
  },
  clearDiagnostics(handle) {
    const entry = editors.get(handle);
    if (entry) entry.view.dispatch(setDiagnostics(entry.view.state, []));
  },
  diagnostic(handle, source, start, end, message) {
    const entry = editors.get(handle);
    // Equal normalized text alone is insufficient freshness evidence: a raw
    // CRLF import and an LF import have different exact-source identities.
    if (!entry || entry.rawSource !== source || entry.view.state.doc.toString() !== editorText(source)) return;
    const from = utf8ToEditorUtf16(source, start);
    const to = Math.max(from, utf8ToEditorUtf16(source, end));
    entry.view.dispatch(setDiagnostics(entry.view.state, [{ from, to, severity: "error", message }]));
  },
  focusSpan(handle, source, start, end) {
    const entry = editors.get(handle);
    if (!entry || entry.rawSource !== source || entry.view.state.doc.toString() !== editorText(source)) return;
    const anchor = utf8ToEditorUtf16(source, start);
    const head = utf8ToEditorUtf16(source, end);
    entry.view.dispatch({ selection: { anchor, head }, scrollIntoView: true });
    entry.view.focus();
  },
  destroy(handle) {
    editors.get(handle)?.view.destroy();
    editors.delete(handle);
  },
  download(name, text) {
    const url = URL.createObjectURL(new Blob([text], { type: "application/json;charset=utf-8" }));
    const link = document.createElement("a");
    link.href = url; link.download = name;
    document.body.append(link); link.click(); link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 0);
  },
};

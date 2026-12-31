// Adapted to a narrow global bridge from SheepText's CodeMirror host pattern.
// The source model is plain text; language colouring has no semantic authority.
import { invertedEffects, isolateHistory } from "@codemirror/commands";
import { basicSetup } from "codemirror";
import { EditorSelection, EditorState, Prec, StateEffect, Transaction } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { StreamLanguage } from "@codemirror/language";
import { lintGutter, setDiagnostics } from "@codemirror/lint";
import { editorText, utf8ToEditorUtf16 } from "./offsets.js";

// Carry only a UI preference hint through this isolated edit and its history.
// A file load, ordinary typing or a skipped notification breaks the chain.
const bindingEdit = StateEffect.define();
const marked = tr => tr.effects.some(effect => effect.is(bindingEdit));
const editors = new Map();
const uniformCRLF = text => text.includes("\r\n") && !/[\r\n]/.test(text.replaceAll("\r\n",""));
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
  mount(host, initial, onChange, onCursor) {
    const handle = nextHandle++;
    const entry = { suppress: false, view: null, rawSource: initial, reported: initial, crlf: uniformCRLF(initial) };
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
    entry.extensions = [
      invertedEffects.of(tr => marked(tr) ? [bindingEdit.of(true)] : []),
      basicSetup, modelLanguage, lintGutter(), EditorView.lineWrapping,
      Prec.highest(keymap.of([
        { key: "Mod-Enter", run: () => { document.getElementById("run")?.click(); return true; } },
        { key: "Alt-Enter", run: () => {
          const preview = document.getElementById("binding-choice");
          if (preview) preview.focus();
          else document.querySelector("#source-actions button")?.click();
          return true;
        } },
      ])),
      EditorView.contentAttributes.of({ "aria-label": "Model source", "aria-describedby": "source-hint", "spellcheck": "false" }),
      EditorView.updateListener.of((update) => {
        if (update.selectionSet && !update.docChanged && !entry.suppress) {
          reportSelection(update.state);
        }
        if (update.docChanged && !entry.suppress) {
          const normalized = update.state.doc.toString();
          // Preserve a uniform CRLF convention across typing, undo and redo.
          const text = entry.crlf ? normalized.replaceAll("\n", "\r\n") : normalized;
          const bindingOnly = entry.reported === entry.rawSource &&
            update.transactions.length === 1 && marked(update.transactions[0]);
          entry.rawSource = text;
          queueMicrotask(() => {
            if (entry.rawSource === text && entry.view.state.doc === update.state.doc) {
              entry.reported = text;
              onChange(text, bindingOnly);
              reportSelection(entry.view.state);
            }
          });
        }
      }),
    ];
    entry.view = new EditorView({
      parent: host,
      state: EditorState.create({ doc: initial, extensions: entry.extensions }),
    });
    editors.set(handle, entry);
    return handle;
  },
  setText(handle, text) {
    const entry = editors.get(handle);
    if (!entry) return;
    entry.rawSource = text;
    entry.reported = text;
    entry.crlf = uniformCRLF(text);
    entry.suppress = true;
    // A model load starts an independent history, even for identical text.
    try {
      entry.view.setState(EditorState.create({ extensions: entry.extensions }));
      entry.view.dispatch({
        changes: { from: 0, insert: text },
        annotations: Transaction.addToHistory.of(false),
      });
    }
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
    entry.view.dispatch({ selection: { anchor, head },
      effects: EditorView.scrollIntoView(EditorSelection.range(anchor, head)),
    });
    entry.view.focus();
    // CodeMirror reveals the range within its scroller. Also reveal the
    // first action below it. On short screens prioritize the source.
    const editor = entry.view.dom;
    const actions = document.getElementById("source-actions");
    if (actions) {
      const top = editor.getBoundingClientRect().top;
      const bottom = (actions.querySelector("button") ?? actions).getBoundingClientRect().bottom;
      const inset = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0;
      if (top < inset || bottom > innerHeight) {
        const spare = Math.max(0, innerHeight - inset - (bottom - top));
        window.scrollBy({ top: top - inset - spare / 2, behavior: "instant" });
      }
    }
  },
  replaceBinding(handle, source, start, old, replacement, from, to) {
    const entry = editors.get(handle);
    if (!entry || entry.rawSource !== source || (source.includes("\r") && !entry.crlf)) return false;
    const { doc, selection } = entry.view.state;
    if (doc.toString() !== editorText(source) || selection.ranges.length !== 1 ||
        selection.main.from !== from || selection.main.to !== to ||
        doc.sliceString(start, start + old.length) !== old) return false;
    entry.view.dispatch({
      changes: { from: start, to: start + old.length, insert: replacement },
      selection: { anchor: start, head: start + replacement.length },
      effects: bindingEdit.of(true),
      annotations: isolateHistory.of("full"), scrollIntoView: true,
    });
    entry.view.focus();
    return true;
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

// The XML editor of Fakt-utils desktop: CodeMirror 6 with XML highlighting, element folding,
// line numbers and finding marks on the line numbers. Bundled into ui/vendor/codemirror/editor.js.
import { EditorState, StateEffect, StateField, RangeSet } from "@codemirror/state";
import { EditorView, keymap, lineNumbers, drawSelection, highlightActiveLine, highlightActiveLineGutter, gutterLineClass, GutterMarker } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { foldGutter, foldKeymap, unfoldAll, foldCode, unfoldCode, foldable, foldEffect, ensureSyntaxTree, syntaxHighlighting, HighlightStyle, bracketMatching } from "@codemirror/language";
import { xml } from "@codemirror/lang-xml";
import { tags as t } from "@lezer/highlight";

const style = HighlightStyle.define([
  { tag: [t.tagName, t.angleBracket], color: "var(--syn-tag)" },
  { tag: t.attributeName, color: "var(--syn-attr)" },
  { tag: t.attributeValue, color: "var(--syn-value)" },
  { tag: t.comment, color: "var(--syn-comment)", fontStyle: "italic" },
  { tag: [t.processingInstruction, t.documentMeta], color: "var(--syn-meta)" },
  { tag: t.character, color: "var(--syn-entity)" },
]);

class Mark extends GutterMarker {
  constructor(cls) { super(); this.elementClass = cls; }
  eq(other) { return other.elementClass === this.elementClass; }
}
const ERROR = new Mark("mark-error");
const WARNING = new Mark("mark-warning");
const setMarks = StateEffect.define();
const marks = StateField.define({
  create: () => RangeSet.empty,
  update(value, tr) {
    value = value.map(tr.changes);
    for (const e of tr.effects) if (e.is(setMarks)) value = e.value;
    return value;
  },
  provide: (f) => gutterLineClass.from(f),
});

export function create(parent, { onChange, onCursor, onScroll }) {
  const extensions = [
    lineNumbers(),
    foldGutter({ openText: "▾", closedText: "▸" }),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    drawSelection(),
    history(),
    bracketMatching(),
    xml(),
    syntaxHighlighting(style),
    marks,
    EditorState.tabSize.of(2),
    keymap.of([...defaultKeymap, ...historyKeymap, ...foldKeymap, indentWithTab]),
    EditorView.contentAttributes.of({ "aria-label": "Invoice XML", spellcheck: "false" }),
    EditorView.updateListener.of((u) => {
      if (u.docChanged && onChange) onChange();
      if ((u.selectionSet || u.docChanged) && onCursor) onCursor();
    }),
    EditorView.domEventHandlers({ scroll: () => { if (onScroll) onScroll(); } }),
  ];
  const view = new EditorView({ parent, state: EditorState.create({ doc: "", extensions }) });

  return {
    view,
    get value() { return view.state.doc.toString(); },
    // A new document: no undo back into the previous one, and no change event.
    set value(text) { view.setState(EditorState.create({ doc: text, extensions })); },
    get selectionStart() { return view.state.selection.main.from; },
    get selectionEnd() { return view.state.selection.main.to; },
    setSelectionRange(from, to) {
      const len = view.state.doc.length;
      const anchor = Math.min(from, len);
      view.dispatch({
        selection: { anchor, head: Math.min(to, len) },
        effects: EditorView.scrollIntoView(anchor, { y: "start", yMargin: view.scrollDOM.clientHeight / 3 }),
      });
    },
    select() { view.dispatch({ selection: { anchor: 0, head: view.state.doc.length } }); },
    focus() { view.focus(); },
    get scrollTop() { return view.scrollDOM.scrollTop; },
    set scrollTop(v) { view.scrollDOM.scrollTop = v; },
    /** Replaces the selection, as one step of undo. */
    insertText(text) {
      view.dispatch(view.state.replaceSelection(text), { scrollIntoView: true, userEvent: "input" });
      return true;
    },
    /** Replaces the whole text, as one step of undo. */
    replaceAll(text) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, userEvent: "input" });
    },
    /** Moves to a line (1-based) and column, selecting to the end of the line, in the upper third. */
    goToLine(line, column = 1) {
      const doc = view.state.doc;
      const l = doc.line(Math.max(1, Math.min(line, doc.lines)));
      const from = Math.min(l.from + column - 1, l.to);
      view.dispatch({
        selection: { anchor: from, head: l.to },
        effects: EditorView.scrollIntoView(from, { y: "start", yMargin: view.scrollDOM.clientHeight / 3 }),
      });
      view.focus();
    },
    /** Marks line numbers: a Map of line (1-based) to "mark-error" or "mark-warning". */
    setMarks(byLine) {
      const doc = view.state.doc;
      const ranges = [...byLine.entries()]
        .filter(([line]) => line >= 1 && line <= doc.lines)
        .sort((a, b) => a[0] - b[0])
        .map(([line, cls]) => (cls === "mark-error" ? ERROR : WARNING).range(doc.line(line).from));
      view.dispatch({ effects: setMarks.of(RangeSet.of(ranges)) });
    },
    cursorLineColumn() {
      const head = view.state.selection.main.head;
      const line = view.state.doc.lineAt(head);
      return [line.number, head - line.from + 1];
    },
    // XmlFolding.collapseAll: every element but the document element, which stays open.
    foldAll() {
      const state = view.state;
      const tree = ensureSyntaxTree(state, state.doc.length, 5000);
      const root = tree && tree.topNode.getChild("Element");
      const rootLine = root ? state.doc.lineAt(root.from).number : 0;
      const effects = [];
      for (let n = 1; n <= state.doc.lines; n++) {
        if (n === rootLine) continue;
        const line = state.doc.line(n);
        const range = foldable(state, line.from, line.to);
        if (range) effects.push(foldEffect.of(range));
      }
      if (effects.length) view.dispatch({ effects });
    },
    unfoldAll() { unfoldAll(view); },
    foldHere() { foldCode(view); },
    unfoldHere() { unfoldCode(view); },
  };
}

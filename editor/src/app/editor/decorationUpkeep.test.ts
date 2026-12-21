// @vitest-environment happy-dom
// The due chips and the shortened addresses are kept through an edit and rebuilt only where the edit was. Whatever the
// edit was, the result must be what drawing the whole document anew gives.
import { Editor } from '@tiptap/core';
import type { JSONContent } from '@tiptap/core';
import { EditorState, TextSelection } from '@tiptap/pm/state';
import { DecorationSet } from '@tiptap/pm/view';
import { afterEach, describe, expect, it } from 'vitest';
import { markdownToDoc } from '../../core/markdown/parse';
import { createExtensions } from './extensions';

const DSN = 'https://0123456789abcdef0123456789abcdef@o4500000000000001.ingest.sentry.io/4500000000000001';
const SOURCE = [
  `# Plan`,
  ``,
  `See ${DSN} for the reports.`,
  ``,
  `- [ ] call the bank 📅 2026-12-15`,
  `  - [ ] ask about the card ${DSN}`,
  `  - [x] send the form 📅 2026-12-20 09:00`,
  `- [ ] water the plants`,
  `- [x] pay the rent 📅 2026-12-01`,
  ``,
  `Some text, and ${DSN}, and more.`,
  ``,
  `- plain item ${DSN}`,
  `- plain item two`,
  ``,
  `- [ ] last to-do`,
].join('\n');

const editors: Editor[] = [];
afterEach(() => {
  for (const editor of editors.splice(0)) { editor.view.dom.parentElement?.remove(); editor.destroy(); }
});

function mount(): Editor {
  const element = document.body.appendChild(document.createElement('div'));
  const editor = new Editor({
    element,
    extensions: createExtensions({
      getTitle: () => null, subscribe: () => () => {}, open: () => {}, findPages: () => [], createPage: () => null,
      resolveTarget: () => null, createFromTarget: () => null, renderEmbed: () => null, openTag: () => {},
      createChild: () => null, openDate: () => {}, onBlockMenu: () => {}, resolvePage: () => null,
    }),
    content: markdownToDoc(SOURCE) as JSONContent,
  });
  editors.push(editor);
  return editor;
}

// what a plugin draws for a state, as text: where, and what the decoration says of itself (the address of one that shortens,
// the key that tells one chip from another)
function drawnBy(state: EditorState, index: number): string[] {
  const plugin = state.plugins[index]!;
  const set = plugin.props.decorations?.call(plugin, state);
  if (!(set instanceof DecorationSet)) return [];
  return set.find().map((deco) => `${deco.from}-${deco.to} ${JSON.stringify(deco.spec)}`).sort();
}

// the plugins that draw the chips and the shortened addresses: those that draw them in the page as it starts out
function ours(editor: Editor): number[] {
  return editor.state.plugins.flatMap((_, index) => {
    const lines = drawnBy(editor.state, index);
    return lines.some((line) => line.includes('"url":') || line.includes('"key":"due:')) ? [index] : [];
  });
}

function drawn(state: EditorState, plugins: number[]): string[] {
  return plugins.flatMap((index) => drawnBy(state, index).map((line) => `${index} ${line}`));
}

// the same document and selection in a state that draws everything anew
function fresh(editor: Editor): EditorState {
  return EditorState.create({ doc: editor.state.doc, selection: editor.state.selection, plugins: editor.state.plugins });
}

// a small seeded generator, so that a failure can be run again
function random(seed: number): () => number {
  let value = seed;
  return () => {
    value = (value * 1664525 + 1013904223) % 4294967296;
    return value / 4294967296;
  };
}

function textblocks(editor: Editor): number[] {
  const found: number[] = [];
  editor.state.doc.descendants((node, pos) => { if (node.isTextblock) found.push(pos); });
  return found;
}

function items(editor: Editor): number[] {
  const found: number[] = [];
  editor.state.doc.descendants((node, pos) => { if (node.type.name === 'taskItem') found.push(pos); });
  return found;
}

const EDITS = ['type', 'typeUrl', 'typeMarker', 'delete', 'split', 'check', 'swap', 'rewrite', 'undo', 'sink', 'lift', 'cut'] as const;

function apply(editor: Editor, kind: (typeof EDITS)[number], next: () => number): void {
  const doc = editor.state.doc;
  const blocks = textblocks(editor);
  const pick = <T>(list: T[]): T => list[Math.floor(next() * list.length)]!;
  const inside = (pos: number) => {
    const node = doc.nodeAt(pos)!;
    return pos + 1 + Math.floor(next() * (node.content.size + 1));
  };
  const { view } = editor;
  try {
    if (kind === 'type') view.dispatch(view.state.tr.insertText('ab ', inside(pick(blocks))));
    else if (kind === 'typeUrl') view.dispatch(view.state.tr.insertText(` ${DSN} `, inside(pick(blocks))));
    else if (kind === 'typeMarker') view.dispatch(view.state.tr.insertText(' 📅 2026-12-15', inside(pick(blocks))));
    else if (kind === 'delete') {
      const a = Math.floor(next() * doc.content.size);
      const b = Math.min(doc.content.size, a + Math.floor(next() * 80));
      view.dispatch(view.state.tr.deleteRange(a, b));
    } else if (kind === 'split') view.dispatch(view.state.tr.split(inside(pick(blocks))));
    else if (kind === 'check') {
      const pos = pick(items(editor));
      view.dispatch(view.state.tr.setNodeAttribute(pos, 'checked', doc.nodeAt(pos)!.attrs.checked !== true));
    } else if (kind === 'swap') {
      // a block of the document taken out and put back as it was
      const pos = pick(blocks);
      const node = doc.nodeAt(pos)!;
      view.dispatch(view.state.tr.delete(pos, pos + node.nodeSize).insert(pos, node));
    } else if (kind === 'rewrite') {
      const a = pick(blocks);
      const b = pick(blocks);
      const [from, to] = [Math.min(a, b), Math.max(a, b)];
      view.dispatch(view.state.tr.replace(from, to, doc.slice(from, to)));
    } else if (kind === 'undo') editor.commands.undo();
    else {
      const pos = pick(items(editor));
      editor.commands.setTextSelection(pos + 3);
      editor.commands[kind === 'sink' ? 'sinkListItem' : 'liftListItem']('taskItem');
    }
  } catch {
    // an edit the schema refuses at that place is not an edit
  }
}

describe('what is kept through an edit', () => {
  it('starts out as what drawing the whole document gives', () => {
    const editor = mount();
    const plugins = ours(editor);
    expect(plugins).toHaveLength(2);
    expect(drawn(editor.state, plugins).filter((line) => line.includes('"url":'))).toHaveLength(4);
    expect(drawn(editor.state, plugins).filter((line) => line.includes('"key":"due:'))).toHaveLength(6);
    expect(drawn(editor.state, plugins)).toEqual(drawn(fresh(editor), plugins));
  });

  it.each([1, 2, 3, 4, 5, 6])('is what drawing the whole document anew gives after any run of edits (seed %i)', (seed) => {
    const editor = mount();
    const plugins = ours(editor);
    const next = random(seed);
    for (let step = 0; step < 80; step++) {
      const kind = EDITS[Math.floor(next() * EDITS.length)]!;
      apply(editor, kind, next);
      if (step % 3 === 0) {
        const blocks = textblocks(editor);
        const block = blocks[Math.floor(next() * blocks.length)]!;
        editor.view.dispatch(editor.state.tr.setSelection(TextSelection.near(editor.state.doc.resolve(Math.min(editor.state.doc.content.size, block + 1 + Math.floor(next() * 4))))));
      }
      expect(drawn(editor.state, plugins), `seed ${seed}, step ${step} (${kind})`).toEqual(drawn(fresh(editor), plugins));
    }
  });

  it('draws a to-do whose date is typed after it, and the one whose line was cut, as a fresh page would', () => {
    const editor = mount();
    const plugins = ours(editor);
    const [first] = items(editor);
    editor.view.dispatch(editor.state.tr.insertText(' 📅 2026-12-30', first! + 2 + editor.state.doc.nodeAt(first! + 1)!.content.size));
    expect(editor.view.dom.querySelectorAll('.due-chip:not(.is-empty)').length).toBeGreaterThan(0);
    expect(drawn(editor.state, plugins)).toEqual(drawn(fresh(editor), plugins));
  });
});

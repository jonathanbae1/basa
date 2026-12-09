// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import type { JSONContent } from '@tiptap/core';
import type { Node as PMNode } from '@tiptap/pm/model';
import { TextSelection } from '@tiptap/pm/state';
import { CellSelection } from '@tiptap/pm/tables';
import type { DecorationSet } from '@tiptap/pm/view';
import { afterEach, describe, expect, it } from 'vitest';
import { selectBlockRange } from './BlockSelect';
import { changeCase, setHeading } from './EditorMenus';
import { tagDecorations } from './Extras';
import { createExtensions } from './extensions';

const text = (value: string, marks?: { type: string }[]): JSONContent => ({ type: 'text', text: value, ...(marks ? { marks } : {}) });
const para = (...content: JSONContent[]): JSONContent => ({ type: 'paragraph', content });

const open: Editor[] = [];

afterEach(() => {
  for (const editor of open.splice(0)) editor.destroy();
  document.body.replaceChildren();
});

function mount(...content: JSONContent[]): Editor {
  const element = document.createElement('div');
  document.body.append(element);
  const editor = new Editor({
    element,
    extensions: createExtensions({
      onBlockMenu: () => {}, resolvePage: () => null, openTag: () => {}, createChild: () => null,
      openDate: () => {}, pages: () => [], createPage: () => null, renderEmbed: () => {},
    } as never),
    content: { type: 'doc', content },
  });
  open.push(editor);
  return editor;
}

// keystrokes reach the input rules through the text-input hook, as a browser's beforeinput does
function type(editor: Editor, keys: string): void {
  const { view } = editor;
  for (const key of keys) {
    const { from, to } = view.state.selection;
    const handled = view.someProp('handleTextInput', (handler) => handler(view, from, to, key, () => view.state.tr.insertText(key, from, to)));
    if (!handled) view.dispatch(view.state.tr.insertText(key, from, to));
  }
}

const blocks = (editor: Editor): JSONContent[] => editor.getJSON().content ?? [];

// the position of the first node of this type, so that the tests do not count positions by hand
function find(editor: Editor, type: string): { node: PMNode; pos: number } {
  let found: { node: PMNode; pos: number } | null = null;
  editor.state.doc.descendants((node, pos) => {
    if (!found && node.type.name === type) found = { node, pos };
    return !found;
  });
  if (!found) throw new Error(`no ${type} in the document`);
  return found;
}

describe('the editor', () => {
  it('turns a line into a toggle titled with it when > is typed in front of it', () => {
    for (const trigger of ['> ', ' > ']) {
      const editor = mount(para(text('Words')));
      editor.commands.setTextSelection(1);
      type(editor, trigger);
      const [toggle, ...rest] = blocks(editor);
      expect(rest, trigger).toEqual([]);
      expect(toggle?.type, trigger).toBe('details');
      expect(toggle?.attrs?.open, trigger).toBe(true);
      const [summary, body] = toggle?.content ?? [];
      expect(summary?.type).toBe('detailsSummary');
      expect(summary?.attrs?.level ?? null).toBeNull();
      expect(summary?.content).toEqual([text('Words')]);
      expect(body?.type).toBe('detailsContent');
      expect(body?.content?.map((line) => [line.type, line.content ?? []])).toEqual([['paragraph', []]]);
      // typing continues in the title, in front of its text
      expect(editor.state.selection.$from.parent.type.name).toBe('detailsSummary');
      expect(editor.state.selection.$from.parentOffset).toBe(0);
    }
  });

  it('keeps a heading level when it becomes a toggle', () => {
    const editor = mount({ type: 'heading', attrs: { level: 2 }, content: [text('Plans')] });
    editor.commands.setTextSelection(1);
    type(editor, '> ');
    const summary = blocks(editor)[0]?.content?.[0];
    expect(blocks(editor)[0]?.type).toBe('details');
    expect(summary?.type).toBe('detailsSummary');
    expect(summary?.attrs?.level).toBe(2);
    expect(summary?.content).toEqual([text('Plans')]);
  });

  it('makes a toggle title a heading with #', () => {
    const doc = (title: string) => ({
      type: 'details', attrs: { open: true },
      content: [{ type: 'detailsSummary', content: [text(title)] }, { type: 'detailsContent', content: [para(text('Body'))] }],
    });
    for (const [marks, level] of [['#', 1], ['###', 3], ['######', 6]] as const) {
      const editor = mount(doc('Plans'));
      editor.commands.setTextSelection(find(editor, 'detailsSummary').pos + 1);
      type(editor, `${marks} `);
      const [toggle] = blocks(editor);
      expect(toggle?.content?.[0]?.attrs?.level, marks).toBe(level);
      expect(toggle?.content?.[0]?.content, marks).toEqual([text('Plans')]);
      expect(toggle?.content?.[1]?.content?.[0]?.content, marks).toEqual([text('Body')]);
    }
    // a hash run in front of words in the body is not a title level
    const editor = mount(doc('Plans'));
    editor.commands.setTextSelection(find(editor, 'detailsContent').pos + 2);
    type(editor, '## ');
    expect(blocks(editor)[0]?.content?.[0]?.attrs?.level ?? null).toBeNull();
  });

  it('keeps no empty line at the end of a page', () => {
    const editor = mount(para(text('One')), { type: 'horizontalRule' });
    expect(blocks(editor).map((block) => block.type)).toEqual(['paragraph', 'horizontalRule']);
    editor.commands.setTextSelection(4);
    type(editor, '!');
    expect(blocks(editor).map((block) => block.type)).toEqual(['paragraph', 'horizontalRule']);
    expect(blocks(editor)[0]?.content).toEqual([text('One!')]);
  });

  it('changes the case of words in a table cell', () => {
    const bold = [{ type: 'bold' }];
    const cell = { type: 'tableCell', content: [para(text('hello '), text('world', bold))] };
    const editor = mount({ type: 'table', content: [{ type: 'tableRow', content: [cell] }] });
    const start = find(editor, 'paragraph').pos + 1;
    const cellText = () => find(editor, 'paragraph').node.content.toJSON() as JSONContent[];

    // a selection inside the cell: only the selected letters change, and the marks stay where they were
    editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc, start + 3, start + 8)));
    changeCase(editor, (words) => words.toUpperCase());
    expect(cellText()).toEqual([text('helLO '), text('WOrld', bold)]);
    expect(editor.state.selection.from).toBe(start + 3);
    expect(editor.state.selection.to).toBe(start + 8);

    // a selection of the whole cell
    editor.view.dispatch(editor.state.tr.setSelection(CellSelection.create(editor.state.doc, find(editor, 'tableCell').pos)));
    changeCase(editor, (words) => words.toLowerCase());
    expect(cellText()).toEqual([text('hello '), text('world', bold)]);
    expect(editor.state.selection).toBeInstanceOf(CellSelection);
  });

  it('makes a toggle heading from the toolbar inside a toggle title', () => {
    const editor = mount({
      type: 'details', attrs: { open: true },
      content: [{ type: 'detailsSummary', content: [text('Plans')] }, { type: 'detailsContent', content: [para(text('Body'))] }],
    });
    editor.commands.setTextSelection(find(editor, 'detailsSummary').pos + 3);
    const shape = () => {
      const [toggle] = blocks(editor);
      return [toggle?.type, toggle?.content?.[0]?.attrs?.level ?? null, toggle?.content?.[0]?.content, toggle?.content?.[1]?.content?.[0]?.content, toggle?.attrs?.open];
    };

    setHeading(editor, 2);
    expect(shape()).toEqual(['details', 2, [text('Plans')], [text('Body')], true]);
    expect(editor.view.dom.querySelector('summary')?.getAttribute('data-level')).toBe('2');

    setHeading(editor, 4);
    expect(shape()[1]).toBe(4);

    // pressing the level that is already set takes it off again and leaves the words and the body
    setHeading(editor, 4);
    expect(shape()).toEqual(['details', null, [text('Plans')], [text('Body')], true]);
    expect(editor.view.dom.querySelector('summary')?.hasAttribute('data-level')).toBe(false);
  });

  it('copies pictures with the words when blocks are picked in the margin', () => {
    const src = 'https://ex.test/pictures/bird.png';
    const editor = mount(para(text('Before')), { type: 'image', attrs: { src, alt: 'A bird' } });
    selectBlockRange(editor.view, { from: 0, to: editor.state.doc.content.size });
    const clipboard = new DataTransfer();
    const event = new ClipboardEvent('copy', { clipboardData: clipboard, bubbles: true, cancelable: true });
    editor.view.dom.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(clipboard.getData('text/plain')).toBe('Before');
    const html = clipboard.getData('text/html');
    expect(html).toContain('<img');
    expect(html).toContain(src);
    expect(html).toContain('Before');
    // a copy does not take anything out of the page
    expect(blocks(editor)).toHaveLength(2);
  });

  it('keeps tag chips right while typing, updating only what changed', () => {
    const lines = ['#a and words', 'no tags here', '#Alpha/한글 (#near) x', 'a#no #42 ##two', '#é #a_b-c #x.y'];
    const editor = mount(...lines.map((line) => para(text(line))));
    // the plugin and the attributes of a decoration are not public API; Reflect reads them without a made-up shape
    const plugin = editor.state.plugins.find((candidate) => String(Reflect.get(candidate, 'key')).startsWith('tags$'))!;
    const chips = (set: DecorationSet) => set.find().map((deco) => [deco.from, deco.to, JSON.stringify(Reflect.get(Reflect.get(deco, 'type'), 'attrs'))]);
    const incremental = () => plugin.getState(editor.state) as DecorationSet;

    expect(chips(incremental())).toEqual(chips(tagDecorations(editor.state.doc)));
    expect(chips(incremental()).length).toBeGreaterThan(4);

    let seed = 20_260_912;
    const next = (bound: number) => {
      seed = (Math.imul(seed, 1_664_525) + 1_013_904_223) >>> 0;
      return seed % bound;
    };
    const pieces = ['#a', '#tag', ' ', 'x', '#', '##', '/', '5', 'é', ' #b', '_'];
    const spots = (doc: PMNode): number[] => {
      const found: number[] = [];
      doc.descendants((node, pos) => {
        if (node.isTextblock) for (let offset = 0; offset <= node.content.size; offset++) found.push(pos + 1 + offset);
      });
      return found;
    };

    const seen = new Set<string>();
    for (let step = 0; step < 400; step++) {
      const { doc } = editor.state;
      const places = spots(doc);
      const at = places[next(places.length)]!;
      const kind = next(8);
      const tr = editor.state.tr;
      if (kind < 4) tr.insertText(pieces[next(pieces.length)]!, at);
      else if (kind < 6) {
        const $at = doc.resolve(at);
        tr.delete(at, Math.min($at.end(), at + 1 + next(4)));
      } else if (kind === 6) tr.split(at);
      else {
        const joins: number[] = [];
        doc.forEach((_child, offset, index) => { if (index > 0 && offset > 0) joins.push(offset); });
        if (joins.length) tr.join(joins[next(joins.length)]!);
      }
      if (!tr.docChanged) continue;
      editor.view.dispatch(tr);
      const expected = chips(tagDecorations(editor.state.doc));
      expect(chips(incremental()), `step ${step} (${kind}) in ${JSON.stringify(editor.getText())}`).toEqual(expected);
      for (const [, , attrs] of expected) seen.add(String(attrs));
    }
    expect(seen.size).toBeGreaterThan(2);
  });
});

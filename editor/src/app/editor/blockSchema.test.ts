// @vitest-environment happy-dom
import { Editor, getSchema } from '@tiptap/core';
import { Fragment, Slice } from '@tiptap/pm/model';
import { describe, expect, it } from 'vitest';
import { createExtensions } from './extensions';

const extensions = () => createExtensions({
  getTitle: () => null, subscribe: () => () => {}, open: () => {},
  findPages: () => [], createPage: () => null, resolveTarget: () => null,
  createFromTarget: () => null, renderEmbed: () => null,
  openTag: () => {}, createChild: () => null, openDate: () => {},
  onBlockMenu: () => {}, resolvePage: () => null,
});

const schema = getSchema(extensions());

describe('block attributes', () => {
  it('declares blockId on every block, with a null default', () => {
    for (const node of Object.values(schema.nodes)) {
      if (node.isBlock && node.name !== 'doc') {
        expect(node.spec.attrs?.blockId, node.name).toMatchObject({ default: null });
      }
    }
  });

  it.each([
    ['image', 'title', 'caption'], ['image', 'ref', ''], ['image', 'shortcut', true],
    ['table', 'align', ['left', null, 'right']], ['taskItem', 'state', '/'],
    ['doc', 'definitions', [{ kind: 'link', label: 'x', source: '[x]: /url' }]],
  ])('retains %s.%s', (type, attr, value) => {
    const node = schema.nodes[type]!;
    expect(node.spec.attrs?.[attr]).toMatchObject({ default: null });
    const json = node.create({ [attr]: value }).toJSON();
    expect(schema.nodeFromJSON(json).attrs[attr]).toEqual(value);
  });

  it('clears later duplicate ids without changing unique ids', () => {
    const editor = new Editor({ extensions: extensions(), content: {
      type: 'doc', content: [
        { type: 'paragraph', attrs: { blockId: 'same' }, content: [{ type: 'text', text: 'first' }] },
        { type: 'paragraph', attrs: { blockId: 'other' }, content: [{ type: 'text', text: 'second' }] },
      ],
    } });
    const first = editor.state.doc.firstChild!;
    editor.view.dispatch(editor.state.tr.insert(editor.state.doc.content.size, first));
    expect(editor.state.doc.content.content.map((node) => node.attrs.blockId)).toEqual(['same', 'other', null]);
    editor.destroy();
  });

  it('clears ids recursively from pasted slices and preserves other attributes', () => {
    const editor = new Editor({ extensions: extensions() });
    const paragraph = editor.schema.nodes.paragraph!.create({ blockId: 'nested' }, editor.schema.text('text'));
    const quote = editor.schema.nodes.blockquote!.create({ blockId: 'outer' }, paragraph);
    const slice = new Slice(Fragment.from(quote), 0, 0);
    let pasted = slice;
    editor.view.someProp('transformPasted', (transform) => { pasted = transform(pasted, editor.view, false); });
    expect(pasted.content.firstChild!.attrs.blockId).toBeNull();
    expect(pasted.content.firstChild!.firstChild!.attrs.blockId).toBeNull();
    expect(pasted.content.firstChild!.textContent).toBe('text');
    editor.destroy();
  });
});

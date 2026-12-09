// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { expect, it } from 'vitest';
import { FindReplace, findMatches, setFindQuery } from './Blocks';

it('finds and highlights the same word through nested lists and paragraphs', () => {
  const editor = new Editor({
    extensions: [StarterKit, FindReplace],
    content: '<p>Plant tomatoes</p><ul><li><p>water the Tomatoes</p><ul><li><p>tomatoes again</p></li></ul></li></ul>',
  });
  try {
    const { state, view } = editor;
    const expected = ['tomatoes', 'Tomatoes', 'tomatoes'];
    const literal = findMatches(state, 'tomatoes', false);
    expect(literal.map(({ from, to }) => state.doc.textBetween(from, to))).toEqual(expected);
    expect(findMatches(state, 't.m', true).map(({ from }) => from)).toEqual(literal.map(({ from }) => from));
    setFindQuery(state, view.dispatch, 'tomatoes');
    expect(Array.from(view.dom.querySelectorAll('.find-match'), (hit) => hit.textContent)).toEqual(expected);
  } finally {
    editor.destroy();
  }
});

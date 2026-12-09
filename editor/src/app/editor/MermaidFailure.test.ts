// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import mermaid from 'mermaid';
import { expect, it, vi } from 'vitest';
import { CodeBlock } from './Extras';

vi.mock('mermaid', () => ({ default: { initialize: vi.fn(), render: vi.fn() } }));

it.each([
  ['non-Error rejection', 'non-Error diagnostic from renderer', 'Unknown error'],
  ['multiline Error', new Error('Synthetic parse failure\nsecond line: source excerpt\nthird line: caret'), 'Synthetic parse failure'],
  ['empty Error', new Error(''), ''],
] as const)('shows the contracted Mermaid message for a %s', async (_kind, error, detail) => {
  const render = vi.mocked(mermaid.render);
  const source = 'flowchart TD\nA --> B';
  render.mockReset().mockRejectedValueOnce(error);
  const element = document.body.appendChild(document.createElement('div'));
  const editor = new Editor({
    element,
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock],
    content: { type: 'doc', content: [{ type: 'codeBlock', attrs: { language: 'mermaid' }, content: [{ type: 'text', text: source }] }] },
  });
  try {
    await vi.waitFor(() => {
      const diagram = editor.view.dom.querySelector('.mermaid-diagram.is-error');
      expect(diagram?.textContent).toBe(`This diagram has a mistake: ${detail}`);
    });
    expect(render).toHaveBeenCalledExactlyOnceWith(expect.any(String), source);
    expect(editor.state.doc.textContent).toBe(source);
    expect(editor.state.doc.firstChild?.attrs.language).toBe('mermaid');
  } finally {
    editor.destroy();
    element.remove();
  }
});

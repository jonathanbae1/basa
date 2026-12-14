// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { expect, it, vi } from 'vitest';
import { Callout } from '../Blocks';
import { CodeBlock } from '../Extras';

it('projects rich blocks without rewriting their source or treating invalid content as HTML', async () => {
  const code = 'items: [{label: Samples, value: 12}, {label: Bays, value: 3}]';
  const editor = new Editor({
    extensions: [StarterKit.configure({ codeBlock: false, trailingNode: false }), CodeBlock, Callout],
    content: { type: 'doc', content: [
      { type: 'codeBlock', attrs: { language: 'stats' }, content: [{ type: 'text', text: code }] },
      { type: 'callout', attrs: { kind: 'status', meta: 'state:at risk' }, content: [
        { type: 'paragraph', content: [{ type: 'text', text: 'Needs you: Confirm' }] },
      ] },
      { type: 'codeBlock', attrs: { language: 'chart' }, content: [{ type: 'text', text: 'type: <img src=x>' }] },
    ] },
  });
  try {
    const start = editor.getJSON();
    const root = editor.view.dom;
    await vi.waitFor(() => expect(root.querySelectorAll('.rich-card')).toHaveLength(2));
    expect(root.querySelector('.rich-fields')?.textContent).toContain('Confirm');
    expect(root.querySelector('.rich-warning')?.textContent).toContain('chart');
    expect(root.querySelector('img')).toBeNull();
    const source = root.querySelector<HTMLElement>('.rich-source')!;
    expect(source.hidden).toBe(true);
    root.querySelector<HTMLButtonElement>('.rich-toggle')!.click();
    expect(source.hidden).toBe(false);
    expect(source.textContent).toBe(code);
    expect(editor.getJSON()).toEqual(start);
  } finally { editor.destroy(); }
});

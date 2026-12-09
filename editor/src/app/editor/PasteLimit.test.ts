// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CoreError, MAX_INPUT_BYTES } from '../../core/loader';
import { markdownToDoc } from '../../core/markdown/parse';
import type * as MarkdownParse from '../../core/markdown/parse';
import { toast } from '../../host/ui';
import { MarkdownPaste } from './MarkdownPaste';
import { pasteLimit } from './PasteLimit';

vi.mock('../../host/ui', () => ({ toast: vi.fn() }));
vi.mock('../../core/markdown/parse', async (importOriginal) => {
  const actual = await importOriginal<typeof MarkdownParse>();
  return { ...actual, markdownToDoc: vi.fn(actual.markdownToDoc) };
});

let editor: Editor;
afterEach(() => { editor?.destroy(); vi.clearAllMocks(); });

function makeEditor() {
  editor = new Editor({ element: document.createElement('div'), extensions: [StarterKit, ...pasteLimit, MarkdownPaste], content: '<p>Original</p>' });
  editor.commands.setTextSelection(1);
  return editor;
}

function transfer(payload: Record<string, string>): DataTransfer {
  return { types: Object.keys(payload), getData: (type: string) => payload[type] ?? '' } as unknown as DataTransfer;
}

function send(target: Editor, kind: 'paste' | 'drop', payload: Record<string, string>) {
  const event = new Event(kind, { bubbles: true, cancelable: true });
  Object.defineProperty(event, kind === 'paste' ? 'clipboardData' : 'dataTransfer', { value: transfer(payload) });
  target.view.dom.dispatchEvent(event);
  return event;
}

describe('paste limit', () => {
  for (const kind of ['paste', 'drop'] as const) {
    for (const [label, payload] of [
      ['plain', { 'text/plain': 'a'.repeat(MAX_INPUT_BYTES + 1) }],
      ['HTML', { 'text/html': '<p>' + 'a'.repeat(MAX_INPUT_BYTES) + '</p>' }],
      ['Markdown', { 'text/plain': '# ' + 'a'.repeat(MAX_INPUT_BYTES) }],
      ['UTF-8', { 'text/plain': 'é'.repeat(Math.floor(MAX_INPUT_BYTES / 2) + 1) }],
    ] as const) {
      it(`refuses over-limit ${label} ${kind} before conversion`, () => {
        const target = makeEditor();
        const before = target.getJSON();
        const event = send(target, kind, payload);
        expect(event.defaultPrevented).toBe(true);
        expect(target.getJSON()).toEqual(before);
        expect(markdownToDoc).not.toHaveBeenCalled();
        expect(toast).toHaveBeenCalledWith(expect.stringContaining(String(MAX_INPUT_BYTES)), { tone: 'error' });
      });
    }
  }

  it('converts a 10 KB Markdown paste into blocks', () => {
    const target = makeEditor();
    send(target, 'paste', { 'text/plain': '# Heading\n\n' + 'a'.repeat(10_000) });
    expect(markdownToDoc).toHaveBeenCalledOnce();
    expect(target.getJSON().content?.some((node) => node.type === 'heading')).toBe(true);
    expect(target.getText()).toContain('a'.repeat(10_000));
  });

  it('refuses a failed Markdown mapping without default paste', () => {
    const target = makeEditor();
    const before = target.getJSON();
    vi.mocked(markdownToDoc).mockImplementationOnce(() => { throw new CoreError('mapping failed'); });
    const event = send(target, 'paste', { 'text/plain': '# Heading' });
    expect(event.defaultPrevented).toBe(true);
    expect(target.getJSON()).toEqual(before);
    expect(toast).toHaveBeenCalledWith(expect.stringContaining('mapping failed'), { tone: 'error' });
  });
});

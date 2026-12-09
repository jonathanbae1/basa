// @vitest-environment happy-dom
import { Editor, type AnyExtension } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { afterEach, describe, expect, it } from 'vitest';
import { LONG_URL_MIN, LongUrl, URL_HEAD, URL_TAIL, findLongUrls, isBeingEdited, shortened } from './LongUrl';

const DSN = 'https://0123456789abcdef0123456789abcdef@o4500000000000000.ingest.sentry.io/4500000000000001';
const LINK = 'https://docs.example.com/guides/getting-started/installation/prerequisites?utm_source=newsletter&utm_medium=email';

let editor: Editor | undefined;
afterEach(() => { editor?.destroy(); editor = undefined; });

function mount(content: object, extensions: AnyExtension[] = [LongUrl]) {
  const element = document.createElement('div');
  document.body.append(element);
  editor = new Editor({ element, content, extensions: [StarterKit.configure({ trailingNode: false }), ...extensions] });
  return editor;
}

const text = (value: string, marks?: object[]) => ({ type: 'text', text: value, ...(marks && { marks }) });
const paragraph = (...content: object[]) => ({ type: 'doc', content: [{ type: 'paragraph', content }] });

describe('shortened', () => {
  it('draws an address of up to the limit whole', () => {
    expect(shortened('https://ex.test/' + 'a'.repeat(LONG_URL_MIN - 16))).toBeNull();
    expect(shortened('https://ex.test/' + 'a'.repeat(LONG_URL_MIN - 15))).not.toBeNull();
  });

  it('keeps the start and the end of a longer one, so that the host and what the address ends in stay readable', () => {
    const { head, tail } = shortened(DSN)!;
    expect(DSN.slice(0, head)).toBe('https://0123456789abcdef0123456789ab');
    expect(DSN.slice(-tail)).toBe('io/4500000000000001');
  });

  it('starts the end after the separators of the address, so that the ellipsis never runs into a dot or a slash', () => {
    const url = 'https://ex.test/' + 'a'.repeat(30) + '/' + 'b'.repeat(URL_TAIL - 1);
    expect(shortened(url)).toEqual({ head: URL_HEAD, tail: URL_TAIL - 1 });
    expect(shortened('https://ex.test/' + 'a'.repeat(60))).toEqual({ head: URL_HEAD, tail: URL_TAIL });
  });

  it('never cuts a character that is two code units in half', () => {
    const url = 'https://ex.test/' + '😀'.repeat(40);
    const { head, tail } = shortened(url)!;
    expect(url.slice(0, head).endsWith('\uD83D')).toBe(false);
    expect(url.slice(url.length - tail).startsWith('\uDE00')).toBe(false);
  });
});

describe('findLongUrls', () => {
  it('finds addresses in plain text and in links, without the punctuation of the sentence', () => {
    const doc = mount(paragraph(text(`See ${DSN}.`), text(' and '), text(LINK, [{ type: 'link', attrs: { href: LINK } }]), text(` (${DSN}).`))).state.doc;
    expect(findLongUrls(doc).map(({ url }) => url)).toEqual([DSN, LINK, DSN]);
  });

  it('leaves short addresses, code and a label that is not an address alone', () => {
    const doc = mount({ type: 'doc', content: [
      { type: 'paragraph', content: [text('https://ex.test/short and '), text(DSN, [{ type: 'code' }]), text(' and '), text('a long label', [{ type: 'link', attrs: { href: DSN } }])] },
      { type: 'codeBlock', content: [text(DSN)] },
    ] }).state.doc;
    expect(findLongUrls(doc)).toEqual([]);
  });

  it('reports the exact range of each address', () => {
    const doc = mount(paragraph(text(`x ${DSN} y`))).state.doc;
    const [url] = findLongUrls(doc);
    expect(doc.textBetween(url!.from, url!.to)).toBe(DSN);
  });
});

describe('isBeingEdited', () => {
  const url = { from: 10, to: 110, url: '' };
  it.each([
    [{ from: 10, to: 10, empty: true }, true], [{ from: 60, to: 60, empty: true }, true], [{ from: 110, to: 110, empty: true }, true],
    [{ from: 9, to: 9, empty: true }, false], [{ from: 111, to: 111, empty: true }, false],
    [{ from: 20, to: 40, empty: false }, true], [{ from: 5, to: 60, empty: false }, true], [{ from: 60, to: 130, empty: false }, true],
    [{ from: 1, to: 200, empty: false }, false], [{ from: 10, to: 110, empty: false }, false],
  ])('%j: %s', (selection, expected) => {
    expect(isBeingEdited(selection, url)).toBe(expected);
  });
});

describe('the drawing of a long address', () => {
  it('hides the middle, puts an ellipsis in its place and names the whole address on hover', () => {
    const view = mount(paragraph(text('Sentry: '), text(DSN), text(' is the DSN'))).view;
    const hidden = view.dom.querySelector('.url-elided')!;
    expect(hidden.textContent).toBe(DSN.slice(URL_HEAD, DSN.length - 19));
    expect(view.dom.querySelectorAll('.url-ellipsis')).toHaveLength(1);
    expect(view.dom.querySelector('.url-ellipsis')!.textContent).toBe('\u2060…\u2060');
    const visible = view.dom.querySelector('.url-long')!;
    expect(visible.getAttribute('title')).toBe(DSN);
    expect(view.dom.querySelector('.url-ellipsis')!.compareDocumentPosition(hidden) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('changes nothing in the document: the text, the JSON and the HTML keep the whole address', () => {
    const content = paragraph(text('Sentry: '), text(DSN), text(' and '), text(LINK, [{ type: 'link', attrs: { href: LINK } }]));
    const plain = mount(content, []);
    const expected = { json: plain.getJSON(), text: plain.getText(), html: plain.getHTML() };
    plain.destroy();
    const target = mount(content);
    expect(target.view.dom.querySelectorAll('.url-elided')).toHaveLength(2);
    expect(target.getJSON()).toEqual(expected.json);
    expect(target.getText()).toBe(expected.text);
    expect(target.getText()).toBe(`Sentry: ${DSN} and ${LINK}`);
    expect(target.getHTML()).toBe(expected.html);
  });

  it('draws the address whole while the cursor is in it or next to it, and shortens it again after', () => {
    const target = mount(paragraph(text('a '), text(DSN), text(' b')));
    const [url] = findLongUrls(target.state.doc);
    target.commands.setTextSelection(url!.from + 40);
    expect(target.view.dom.querySelector('.url-elided')).toBeNull();
    expect(target.view.dom.querySelector('.url-ellipsis')).toBeNull();
    target.commands.setTextSelection(url!.to);
    expect(target.view.dom.querySelector('.url-elided')).toBeNull();
    target.commands.setTextSelection(url!.to + 2);
    expect(target.view.dom.querySelector('.url-elided')).not.toBeNull();
  });

  it('follows an edit: a typed address is found, and a deleted one goes', () => {
    const target = mount(paragraph(text('start')));
    expect(target.view.dom.querySelector('.url-elided')).toBeNull();
    target.commands.insertContentAt(6, ` ${DSN} `);
    target.commands.setTextSelection(1);
    expect(target.view.dom.querySelectorAll('.url-elided')).toHaveLength(1);
    target.commands.setContent(paragraph(text('start')));
    expect(target.view.dom.querySelector('.url-elided')).toBeNull();
  });
});

describe('copying a long address', () => {
  function copy(target: Editor) {
    const written: Record<string, string> = {};
    const event = new Event('copy', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'clipboardData', { value: { clearData() {}, setData: (type: string, value: string) => { written[type] = value; } } });
    target.view.dom.dispatchEvent(event);
    return written;
  }

  it('puts the whole address on the clipboard, as text and as HTML, when the selection spans it', () => {
    const target = mount(paragraph(text('Sentry: '), text(DSN), text(' and '), text(LINK, [{ type: 'link', attrs: { href: LINK } }]), text(' end')));
    expect(target.view.dom.querySelectorAll('.url-elided')).toHaveLength(2);
    target.commands.setTextSelection({ from: 1, to: target.state.doc.content.size - 1 });
    expect(target.view.dom.querySelectorAll('.url-elided')).toHaveLength(2);
    const written = copy(target);
    expect(written['text/plain']).toBe(`Sentry: ${DSN} and ${LINK} end`);
    expect(written['text/html']).toContain(DSN);
    expect(written['text/html']).toContain(`href="${LINK.replaceAll('&', '&amp;')}"`);
  });

  it('puts the whole address on the clipboard when only the shortened part of it is selected', () => {
    const target = mount(paragraph(text('Sentry: '), text(DSN)));
    const [url] = findLongUrls(target.state.doc);
    target.commands.setTextSelection({ from: url!.from + 2, to: url!.to - 2 });
    expect(copy(target)['text/plain']).toBe(DSN.slice(2, -2));
  });
});

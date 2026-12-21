// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { describe, expect, it } from 'vitest';
import { Column, Columns, TableOfContents, resizeColumnWidths } from './Structure';

function editor(content: string): Editor {
  return new Editor({ extensions: [StarterKit, Columns, Column], content });
}

describe('LAY-1 columns', () => {
  it('parses valid widths and ignores invalid decimal values', () => {
    const instance = editor('<div data-columns><div data-column data-width="1.5"><p>a</p></div><div data-column data-width="2e1"><p>b</p></div></div>');
    const columns = instance.state.doc.child(0);
    expect(columns.child(0).attrs.width).toBe(1.5);
    expect(columns.child(1).attrs.width).toBeNull();
    instance.destroy();
  });

  it('renders widths as flex ratios and omits absent widths', () => {
    const instance = editor('<div data-columns><div data-column data-width="2"><p>a</p></div><div data-column><p>b</p></div></div>');
    const html = document.createElement('div');
    html.innerHTML = instance.getHTML();
    const columns = html.querySelectorAll<HTMLElement>('[data-column]');
    expect(html.querySelector<HTMLElement>('[data-columns]')!.style.display).toBe('flex');
    expect(columns[0]!.getAttribute('data-width')).toBe('2');
    expect(columns[0]!.style.flexGrow).toBe('2');
    expect(columns[1]!.hasAttribute('data-width')).toBe(false);
    expect(columns[1]!.style.flexGrow).toBe('1');
    instance.destroy();
  });

  it('previews a pointer drag and commits both widths in one transaction', () => {
    const instance = editor('<div data-columns><div data-column><p>a</p></div><div data-column><p>b</p></div></div>');
    const elements = instance.view.dom.querySelectorAll<HTMLElement>('[data-column]');
    for (const element of elements) {
      element.getBoundingClientRect = () => ({ width: 100 }) as DOMRect;
    }
    const handle = instance.view.dom.querySelector<HTMLElement>('[aria-label="Resize columns"]')!;
    let transactions = 0;
    instance.on('transaction', ({ transaction }) => { if (transaction.docChanged) transactions++; });
    handle.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: 0 }));
    document.dispatchEvent(new PointerEvent('pointermove', { pointerId: 1, clientX: 50 }));
    expect(transactions).toBe(0);
    document.dispatchEvent(new PointerEvent('pointerup', { pointerId: 1, clientX: 50 }));
    expect(transactions).toBe(1);
    expect(instance.state.doc.child(0).child(0).attrs.width).toBe(1.5);
    expect(instance.state.doc.child(0).child(1).attrs.width).toBe(0.5);
    instance.destroy();
  });

  it('lets the first block of every column start at the top, the columns with a resize handle too', () => {
    // a column with a neighbour on its right holds the handle as its first element; the margin rule for a column's
    // first block (blocks.css) must still reach its heading, or the columns with a handle start lower
    const instance = editor('<div data-columns><div data-column><h2>Mon</h2></div><div data-column><h2>Tue</h2></div><div data-column><h2>Wed</h2></div></div>');
    const firstBlock = '.prose .column > :first-child, .prose .column > .columns-resize-handle:first-child + *';
    instance.view.dom.classList.add('prose');
    const headings = [...instance.view.dom.querySelectorAll('h2')];
    expect(headings).toHaveLength(3);
    for (const heading of headings) expect(heading.matches(firstBlock), heading.textContent ?? '').toBe(true);
    expect(instance.view.dom.querySelectorAll('.columns-resize-handle')).toHaveLength(2);
    instance.destroy();
  });

  it('preserves the ratio sum and clamps both ends while dragging', () => {
    expect(resizeColumnWidths(1, 1, 50, 200)).toEqual([1.5, 0.5]);
    expect(resizeColumnWidths(1, 1, -500, 200)).toEqual([0.2, 1.8]);
    expect(resizeColumnWidths(1, 1, 500, 200)).toEqual([1.8, 0.19999999999999996]);
    expect(resizeColumnWidths(2, 1, 10, 0)).toEqual([2, 1]);
  });
});

describe('the ids an outline links to', () => {
  const instance = (content: string) => new Editor({ element: document.body.appendChild(document.createElement('div')), extensions: [StarterKit, TableOfContents], content });
  const ids = (target: Editor) => [...target.view.dom.querySelectorAll('h1, h2')].map((heading) => heading.id);

  it('are put on the headings only while the page holds an outline, and follow them as they change', () => {
    const target = instance('<h1>One</h1><p>text</p><h2>Two</h2>');
    expect(ids(target)).toEqual(['', '']);
    target.commands.insertContentAt(0, '<nav data-toc></nav>');
    const named = ids(target);
    expect(named[0]).toMatch(/^heading-\d+-0$/);
    expect(named[1]).toMatch(/^heading-\d+-1$/);
    target.commands.insertContentAt(target.state.doc.content.size, '<h2>Three</h2>');
    expect(ids(target)).toEqual([named[0], named[1], named[0]!.replace(/0$/, '2')]);
    target.commands.deleteRange({ from: 0, to: 1 });
    expect(ids(target)).toEqual(['', '', '']);
    target.destroy();
  });
});

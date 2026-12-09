import { useEffect, useLayoutEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from 'react';

// the horizontal padding of the editor: the text of the field it opens over keeps its place
const PAD = 8;
// how far the editor may grow to the right of its field before it wraps
const MAX_WIDTH = 480;
const EDGE = 16;

type Field = HTMLInputElement | HTMLTextAreaElement;

// a field shows less than it holds: the text runs past the end of a line, or a wrapped text past its last whole line
export function isTruncated(field: Field): boolean {
  return field.scrollWidth > field.clientWidth + 1 || field.scrollHeight > field.clientHeight + 1;
}

/**
 * The editor of a table cell: a text area that opens over the cell, as wide as the cell at least and as tall as its text,
 * up to a limit and then scrolling. It is the field the person types into for as long as the cell is edited, so that an
 * input method keeps its composition while the text grows past the cell; the cell's own field stays under it.
 */
export function CellEditor({ field, value, label, placeholder, multiline, readOnly, selection, onChange, onKeyDown, onBlur }: {
  field: Field; value: string; label: string; placeholder?: string; multiline: boolean; readOnly: boolean; selection: [number, number];
  onChange(text: string): void; onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>): void; onBlur(text: string): void;
}) {
  const area = useRef<HTMLTextAreaElement>(null);
  const [expanded, setExpanded] = useState(false);

  const place = () => {
    const editor = area.current;
    if (!editor) return;
    const cell = (field.closest('td') ?? field).getBoundingClientRect();
    const own = field.getBoundingClientRect();
    const left = own.left + parseFloat(getComputedStyle(field).paddingLeft || '0') - PAD;
    const width = Math.max(cell.right - left, 0);
    const reach = Math.max(width, Math.min(MAX_WIDTH, window.innerWidth - left - EDGE));
    editor.style.left = `${left}px`;
    editor.style.top = `${cell.top}px`;
    editor.style.minWidth = `${width}px`;
    editor.style.maxWidth = `${reach}px`;
    editor.style.minHeight = `${cell.height - 1}px`;
    // a containing block other than the window (a transformed ancestor) shifts the editor: the shift is taken out
    const at = editor.getBoundingClientRect();
    if (Math.abs(at.left - left) > 0.5) editor.style.left = `${2 * left - at.left}px`;
    if (Math.abs(at.top - cell.top) > 0.5) editor.style.top = `${2 * cell.top - at.top}px`;
    if (typeof CSS === 'undefined' || !CSS.supports('field-sizing', 'content')) {
      // without `field-sizing` the editor is as wide as its cell and as tall as its text
      editor.style.width = `${width}px`;
      editor.style.height = 'auto';
      if (editor.scrollHeight) editor.style.height = `${editor.scrollHeight + editor.offsetHeight - editor.clientHeight}px`;
    }
    setExpanded(editor.offsetHeight > cell.height + 1 || editor.offsetWidth > width + 1);
  };

  useLayoutEffect(() => {
    const editor = area.current!;
    const style = getComputedStyle(field);
    editor.style.fontWeight = style.fontWeight;
    editor.style.fontSize = style.fontSize;
    editor.style.lineHeight = style.lineHeight;
    editor.focus({ preventScroll: true });
    editor.setSelectionRange(selection[0], selection[1]);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the selection is the one the editor opens with
  }, []);
  useLayoutEffect(place, [value]);
  useEffect(() => {
    // the table and the page scroll under the editor, which stays on its cell
    window.addEventListener('scroll', place, true);
    window.addEventListener('resize', place);
    return () => { window.removeEventListener('scroll', place, true); window.removeEventListener('resize', place); };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `place` reads the elements, which do not change while it is open
  }, []);

  return <textarea
    ref={area} className={`cell-editor${expanded ? ' is-expanded' : ''}`} aria-label={label} placeholder={placeholder} readOnly={readOnly} rows={1} value={value}
    onChange={(event: ChangeEvent<HTMLTextAreaElement>) => onChange(multiline ? event.target.value : event.target.value.replace(/\r?\n/g, ' '))}
    onKeyDown={onKeyDown} onBlur={(event) => onBlur(event.currentTarget.value)} />;
}

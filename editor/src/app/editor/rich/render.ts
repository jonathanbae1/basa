import type { Editor } from '@tiptap/core';
import { DOMSerializer, Fragment, type Node as PmNode } from '@tiptap/pm/model';
import { canonicalRich, parseRich, type RichBlock } from '../../../core/richBlocks';
import { mountCardForm, type CardForm, type CardHost, type CardKind } from './cardForm';
import { renderCard } from './cards';
import { renderChart } from './chart';
import { gridOf, mountDataTable } from './dataTable';
import './view.css';
import type { RichSession } from './view';
import { mountWidget } from './widget';

// The text of an inline node as the core reads it for a projection: links by their alias or label.
function inlineText(node: PmNode): string {
  return node.textBetween(0, node.content.size, '', leaf => {
    switch (leaf.type.name) {
      case 'hardBreak': return '\n';
      case 'pageLink': return leaf.attrs.alias || leaf.attrs.label || '';
      case 'dateMention': return leaf.attrs.date ?? '';
      case 'inlineMath': return leaf.attrs.latex ?? '';
      default: return '';
    }
  });
}

// What the core expects of a status body: a paragraph as its lines, a task as `- [ ] text` or `- [x] text`. Other blocks
// are Markdown the projection does not read.
function statusText(node: PmNode): string {
  const lines: string[] = [];
  node.forEach(child => {
    if (child.type.name === 'paragraph') lines.push(inlineText(child));
    else if (child.type.name === 'taskList') {
      child.forEach(item => lines.push(`- [${item.attrs.checked ? 'x' : ' '}] ${inlineText(item.firstChild ?? item).replaceAll('\n', ' ')}`));
    }
  });
  return lines.join('\n');
}

// The body of a status callout for reading: what the card does not already show as a field or a request. Nothing in it
// can be followed or fetched.
function statusBody(node: PmNode, block: Extract<RichBlock, { kind: 'status' }>, editor: Editor): HTMLElement | DocumentFragment | null {
  const fields = new Set(block.fields.map(field => `${field.label}\0${field.value}`));
  const needs = new Set(block.needs);
  const shown: PmNode[] = [];
  node.forEach(child => {
    if (child.type.name === 'paragraph') {
      const lines = inlineText(child).split('\n').map(line => line.trim()).filter(Boolean);
      const pair = (line: string) => line.split(/:(.*)/s).slice(0, 2).map(part => part.trim()).join('\0');
      if (lines.length && lines.every(line => fields.has(pair(line)))) return;
    } else if (child.type.name === 'taskList') {
      const items: PmNode[] = [];
      child.forEach(item => {
        if (item.attrs.checked || !needs.has(inlineText(item.firstChild ?? item).replaceAll('\n', ' ').trim())) items.push(item);
      });
      if (!items.length) return;
      if (items.length < child.childCount) { shown.push(child.copy(Fragment.from(items))); return; }
    }
    shown.push(child);
  });
  if (!shown.length) return null;
  const body = DOMSerializer.fromSchema(editor.schema).serializeFragment(Fragment.from(shown));
  body.querySelectorAll('img, iframe, video, audio, object, embed').forEach(media => media.remove());
  body.querySelectorAll('a').forEach(link => link.removeAttribute('href'));
  body.querySelectorAll('input').forEach(input => { input.disabled = true; });
  return body;
}

export function previewBlock(node: PmNode, editor: Editor, preview: HTMLElement, source: HTMLElement, ko: boolean, session: RichSession) {
  const callout = node.type.name === 'callout';
  const kind: string = callout ? node.attrs.kind : node.attrs.language;
  const status = callout && kind === 'status';
  const body = status ? statusText(node)
    : callout ? node.textBetween(0, node.content.size, '\n', leaf => leaf.type.name === 'hardBreak' ? '\n' : '\ufffc') : node.textContent;
  const meta: string = node.attrs.meta ?? '';
  const title: string = node.attrs.title ?? '';
  let plain = true;
  if (callout && !status) node.descendants(child => {
    if (!child.isText && child.type.name !== 'paragraph' && child.type.name !== 'hardBreak') plain = false;
    return plain;
  });
  const result = plain ? parseRich(kind, body, meta, title) : { warning: ko ? '일반 텍스트만 입력하세요.' : 'Expected plain text.' };
  // While a callout's form is open its text stays where the person is typing, valid or not: a line typed halfway must
  // not take the caret away. The warning shows above it, and the card comes back once the text is valid again.
  const editing = callout && session.card.open && editor.isEditable;
  let raw: HTMLElement | undefined;
  function warning(message: string) {
    const note = document.createElement('div');
    note.className = 'rich-warning';
    note.setAttribute('role', 'status');
    note.textContent = message.startsWith(`${kind}.`) || message.startsWith(`${kind}:`) ? message : `${kind}: ${message}`;
    preview.append(note);
    if (callout) {
      raw = document.createElement('pre');
      raw.textContent = `> [!${kind}${meta ? `|${meta}` : ''}] ${title}\n> ${body.replaceAll('\n', '\n> ')}`;
      raw.hidden = editing;
      preview.append(raw);
    }
    source.hidden = callout && !editing;
    if (!callout && editor.isFocused) source.dataset.open = 'true';
  }

  // A status or a source callout: Edit opens a form for its header under the card, and its own text is edited in place
  function cardEdit(): () => void {
    const state = session.card;
    const actions = document.createElement('div');
    actions.className = 'rich-actions';
    // the button must not take the focus from the field being typed in, or the field would be written first
    actions.onmousedown = event => event.preventDefault();
    const edit = document.createElement('button');
    edit.type = 'button';
    edit.className = 'rich-toggle rich-edit-card';
    actions.append(edit);
    preview.prepend(actions);
    const holder = document.createElement('div');
    preview.append(holder);
    let form: CardForm | undefined;
    const host: CardHost = {
      write: attrs => session.setAttrs(attrs),
      close() {
        state.open = false;
        state.field = null;
        sync();
        edit.focus();
      },
      undo: () => { editor.commands.undo(); },
      redo: () => { editor.commands.redo(); },
    };
    function sync() {
      const open = state.open && editor.isEditable;
      edit.hidden = !editor.isEditable;
      edit.textContent = state.open ? (ko ? '완료' : 'Done') : (ko ? '편집' : 'Edit');
      edit.setAttribute('aria-expanded', String(open));
      actions.toggleAttribute('data-open', open);
      source.hidden = !open;
      if (raw) raw.hidden = open;
      if (open) {
        form ??= mountCardForm(holder, { kind: kind as CardKind, title, meta, ko, state, host });
      } else if (form) {
        form.dispose();
        form = undefined;
        holder.replaceChildren();
      }
    }
    edit.onclick = () => {
      if (state.open) {
        // Done: a field typed in and not yet committed is written, or kept open when the header would not be valid
        state.open = false;
        state.field = null;
        const flushed = form?.flush();
        if (flushed === 'invalid') { state.open = true; return; }
        if (flushed === 'wrote') return;
      } else {
        state.open = true;
        state.field = 'title';
      }
      sync();
    };
    sync();
    return () => form?.dispose();
  }

  if ('warning' in result) {
    session.widget.draft.clear();
    session.widget.held.clear();
    warning(result.warning);
    return editing ? cardEdit() : undefined;
  }
  const { block } = result;
  // the block and the text it was read from; a widget takes later ones without being drawn again
  let current = { block, text: node.textContent };
  const target = document.createElement('div');
  preview.append(target);
  const stopCard = block.kind === 'chart' || block.kind === 'ui' ? undefined
    : renderCard(target, block, ko, block.kind === 'status' ? statusBody(node, block, editor) : null);
  if (callout) {
    const stopForm = cardEdit();
    return () => { stopForm(); stopCard?.(); };
  }
  const actions = document.createElement('div');
  actions.className = 'rich-actions';
  const toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'rich-toggle';
  actions.append(toggle);
  preview.prepend(actions);
  // a button pressed with the pointer must not take the focus from the cell being typed in (see the data table)
  actions.onmousedown = event => event.preventDefault();
  const sync = () => {
    const failed = target.hasAttribute('data-warning');
    const raw = source.dataset.open === 'true';
    toggle.hidden = failed;
    target.hidden = raw && !failed;
    source.hidden = !failed && !raw;
    toggle.textContent = raw ? (ko ? '미리보기' : 'Preview') : (ko ? '원본' : 'Source');
    toggle.setAttribute('aria-expanded', String(!source.hidden));
    syncGrid?.();
  };
  let syncGrid: (() => void) | undefined;
  let flushGrid: (() => 'none' | 'wrote' | 'invalid') | undefined;
  let flushWidget: (() => void) | undefined;
  toggle.onclick = () => {
    // a cell typed in and not yet committed is written first, which draws this block again: the click is made again there
    const flushed = flushGrid?.();
    if (flushed === 'invalid') return;
    if (flushed === 'wrote') { preview.querySelector<HTMLButtonElement>('.rich-toggle')?.click(); return; }
    flushWidget?.();
    const raw = !source.hidden;
    source.dataset.open = String(!raw);
    if (raw) {
      // Back to Preview after the person edited the source: the block takes its normal form, as one step to undo.
      const text = session.edited ? canonicalRich(current.block) : null;
      if (text !== null && text !== current.text) session.replace(text);
    }
    session.edited = false;
    sync();
  };
  let stop = stopCard;
  let observer: MutationObserver | undefined;
  if (block.kind === 'chart') {
    stop = renderChart(target, block, editor, ko);
    observer = new MutationObserver(sync);
    observer.observe(target, { attributes: true, attributeFilter: ['data-warning'] });
  }
  if (block.kind === 'ui') {
    const widget = mountWidget(target, block, {
      editor, ko, state: session.widget,
      host: { text: () => current.text, write: session.replace, end: session.end },
    });
    flushWidget = widget.flush;
    session.refresh = next => {
      const text = next.textContent;
      const parsed = next.attrs.language === kind ? parseRich(kind, text) : null;
      if (!parsed || 'warning' in parsed || parsed.block.kind !== 'ui') return false;
      const before = current;
      current = { block: parsed.block, text };
      if (widget.update(parsed.block)) return true;
      current = before;
      return false;
    };
    stop = () => { session.refresh = undefined; widget.dispose(); };
  }
  let stopGrid: (() => void) | undefined;
  const table = gridOf(block, ko, session.grid.open ? session.grid.order : undefined);
  if (table) {
    const state = session.grid;
    const grid = document.createElement('div');
    const edit = document.createElement('button');
    edit.type = 'button';
    edit.className = 'rich-toggle rich-edit-data';
    actions.append(edit);
    preview.append(grid);
    const host = {
      write: (text: string) => session.replace(text),
      undo: () => { editor.commands.undo(); },
      redo: () => { editor.commands.redo(); },
      close() {
        state.open = false;
        state.cell = null;
        sync();
        edit.focus();
      },
    };
    syncGrid = () => {
      const editable = editor.isEditable && !target.hasAttribute('data-warning') && source.dataset.open !== 'true';
      edit.hidden = !editable;
      edit.textContent = state.open ? (ko ? '완료' : 'Done') : (ko ? '데이터 편집' : 'Edit data');
      edit.setAttribute('aria-expanded', String(state.open && editable));
      actions.toggleAttribute('data-open', state.open && editable);
      if (state.open && editable) {
        if (flushGrid) return;
        const mounted = mountDataTable(grid, table, { current: node.textContent, ko, state, host });
        flushGrid = mounted.flush;
        stopGrid = mounted.dispose;
      } else if (flushGrid) {
        stopGrid?.();
        stopGrid = flushGrid = undefined;
        grid.replaceChildren();
      }
    };
    edit.onclick = () => {
      if (state.open) {
        // Done: a cell typed in and not yet committed is written, or kept open when it does not hold what the chart needs
        state.open = false;
        state.cell = null;
        const flushed = flushGrid?.();
        if (flushed === 'invalid') { state.open = true; return; }
        if (flushed === 'wrote') return;
      } else {
        state.open = true;
        state.cell = { row: 0, col: 0 };
      }
      sync();
    };
  }
  sync();
  return () => { stopGrid?.(); stop?.(); observer?.disconnect(); };
}

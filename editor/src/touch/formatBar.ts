// The iPhone's formatting bar. The shell draws a native bar above the keyboard; the editor tells it
// what the caret is in (`formatState`) and runs what its buttons ask (`format`), spec/BRIDGE.md. The host turns this on
// with `formatBar`; until then nothing is posted and the floating formatting toolbar is the editor's own.
import type { Editor } from '@tiptap/core';
import { askAboutSelection, currentKind, normalizeHref, turnInto } from '../app/editor/EditorMenus';
import type { TurnTarget } from '../app/editor/turnInto';
import { indentListItem, outdentListItem } from '../app/editor/turnInto';
import { edgePadding } from '../app/components/safeArea';
import { chromeInsets, subscribeChrome } from '../bridge/chrome';
import { setNativeFormatBar } from './keyboardBar';

const MARKS = ['bold', 'italic', 'underline', 'strike', 'code', 'highlight', 'link'] as const;
type Mark = (typeof MARKS)[number];

export interface FormatState {
  type: 'formatState';
  // the page body has the caret and can be edited; false while the title or another field has the keyboard
  focused: boolean;
  marks: Record<Mark, boolean>;
  // the address of the link at the caret, for the bar's link sheet
  href: string | null;
  // what the block at the caret is: paragraph, heading1 … heading6, bulletList, orderedList, taskList (a to-do list),
  // checklist, toggle, blockquote, codeBlock, or other (a table cell and the like, which the bar does not turn)
  block: string;
  canIndent: boolean;
  canOutdent: boolean;
  canUndo: boolean;
  canRedo: boolean;
}

const TURNABLE_KINDS = new Set(['paragraph', 'bulletList', 'orderedList', 'taskList', 'checklist', 'blockquote', 'codeBlock']);

// the block the caret is in, as the block menu would name it: a list item or a toggle rather than the line inside it,
// a quote rather than its paragraph. null inside a table, whose cells the bar does not turn
export function blockAtCursor(editor: Editor): number | null {
  const { $from } = editor.state.selection;
  for (let depth = 1; depth <= $from.depth; depth++) {
    const name = $from.node(depth).type.name;
    if (name === 'table') return null;
    if (name === 'listItem' || name === 'taskItem' || name === 'details' || name === 'blockquote') return $from.before(depth);
  }
  return $from.depth > 0 ? $from.before($from.depth) : null;
}

function blockName(editor: Editor): string {
  const pos = blockAtCursor(editor);
  const kind = pos === null ? null : currentKind(editor, pos);
  if (!kind) return 'other';
  if (kind.kind === 'heading') return `heading${kind.level ?? 1}`;
  if (kind.kind === 'toggle' || TURNABLE_KINDS.has(kind.kind)) return kind.kind;
  return 'other';
}

function canList(editor: Editor, command: 'sinkListItem' | 'liftListItem'): boolean {
  return ['listItem', 'taskItem'].some((item) => editor.schema.nodes[item] && editor.can()[command](item));
}

export function formatState(editor: Editor): FormatState {
  const marks = Object.fromEntries(MARKS.map((mark) => [mark, editor.isActive(mark)])) as Record<Mark, boolean>;
  const href = marks.link ? String(editor.getAttributes('link').href ?? '') : null;
  return {
    type: 'formatState',
    focused: editor.isEditable && editor.isFocused,
    marks,
    href,
    block: blockName(editor),
    canIndent: canList(editor, 'sinkListItem'),
    canOutdent: canList(editor, 'liftListItem'),
    canUndo: editor.can().undo(),
    canRedo: editor.can().redo(),
  };
}

const LEVELS = new Set([1, 2, 3, 4, 5, 6]);

function turnTarget(value: unknown): TurnTarget | null {
  if (typeof value !== 'object' || value === null) return null;
  const { kind, level } = value as { kind?: unknown; level?: unknown };
  if (kind === 'heading') return LEVELS.has(level as number) ? { kind, level: level as 1 | 2 | 3 | 4 | 5 | 6 } : null;
  if (kind === 'toggle') return { kind };
  if (typeof kind === 'string' && TURNABLE_KINDS.has(kind)) return { kind } as TurnTarget;
  return null;
}

export class FormatBar {
  private enabled = false;
  private editor: Editor | null = null;
  private stop: (() => void) | null = null;
  private last = '';
  private frame = 0;

  constructor(private readonly post: (state: FormatState) => void) {}

  enable(on: boolean): void {
    this.enabled = on;
    setNativeFormatBar(on);
    this.attach(this.editor);
  }

  // the editor of the page now shown; the bar follows it from here
  attach(editor: Editor | null): void {
    this.stop?.();
    this.stop = null;
    this.editor = editor;
    this.last = '';
    if (!this.enabled || !editor) return;
    const changed = () => this.schedule();
    editor.on('transaction', changed);
    editor.on('focus', changed);
    editor.on('blur', changed);
    // the caret stays clear of the bars over the page and of the keyboard with the bar on it: the page scrolls inside its
    // own scroller, which WebKit does not move for the caret, so a tap low on the page left the caret under the keyboard
    // until something was typed, and then it sat on the keyboard's edge
    // the shell's glass over the page, when the host measures it, is cleared the same way
    const setMargin = () => {
      if (editor.isDestroyed) return;
      const margin = { top: edgePadding(16).top, bottom: Math.max(48, (chromeInsets()?.bottom ?? 0) + 16), left: 0, right: 0 };
      editor.view.setProps({ scrollMargin: margin, scrollThreshold: margin });
    };
    setMargin();
    const stopChrome = subscribeChrome(setMargin);
    let revealFrame = 0;
    const reveal = () => {
      if (!editor.isFocused || revealFrame) return;
      revealFrame = requestAnimationFrame(() => {
        revealFrame = 0;
        if (!editor.isDestroyed && editor.isFocused && !editor.view.composing) editor.commands.scrollIntoView();
      });
    };
    window.addEventListener('resize', reveal);
    this.stop = () => {
      stopChrome();
      editor.off('transaction', changed);
      editor.off('focus', changed);
      editor.off('blur', changed);
      window.removeEventListener('resize', reveal);
      if (revealFrame) cancelAnimationFrame(revealFrame);
      if (this.frame) cancelAnimationFrame(this.frame);
      this.frame = 0;
    };
    this.report();
  }

  // one report a frame at most, and only when something the bar shows changed
  private schedule(): void {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.report();
    });
  }

  private report(): void {
    const editor = this.editor;
    if (!editor || editor.isDestroyed) return;
    const state = formatState(editor);
    const key = JSON.stringify(state);
    if (key === this.last) return;
    this.last = key;
    this.post(state);
  }

  // a button of the bar. `ok` is false when nothing was done: no editable page, an address that is not one
  run(message: Record<string, unknown>): { ok: boolean } {
    const editor = this.editor;
    const action = message.action;
    if (action === 'blur') {
      // the keyboard goes away whichever field has it, the title's too
      (document.activeElement as HTMLElement | null)?.blur();
      return { ok: true };
    }
    if (!editor || editor.isDestroyed || !editor.isEditable || editor.view.composing) return { ok: false };
    const chain = () => editor.chain().focus();
    switch (action) {
      case 'bold':
        return { ok: chain().toggleBold().run() };
      case 'italic':
        return { ok: chain().toggleItalic().run() };
      case 'underline':
        return { ok: chain().toggleUnderline().run() };
      case 'strike':
        return { ok: chain().toggleStrike().run() };
      case 'code':
        return { ok: chain().toggleCode().run() };
      case 'highlight':
        return { ok: chain().toggleHighlight().run() };
      case 'undo':
        return { ok: chain().undo().run() };
      case 'redo':
        return { ok: chain().redo().run() };
      // what Tab and Shift-Tab do there, so a list item moves in and out as it does with a keyboard
      case 'indent':
        editor.commands.focus();
        return { ok: indentListItem(editor) };
      case 'outdent':
        editor.commands.focus();
        return { ok: outdentListItem(editor) };
      case 'askAgent':
        return { ok: askAboutSelection(editor) };
      case 'link':
        return this.link(editor, message.href);
      case 'turnInto': {
        const target = turnTarget(message.target);
        const pos = blockAtCursor(editor);
        if (!target || pos === null) return { ok: false };
        // the block menu puts the caret at the start of the turned block; typing goes on where it was
        const { $from, $to } = editor.state.selection;
        const start = $from.parentOffset;
        const end = $from.sameParent($to) ? $to.parentOffset : start;
        turnInto(editor, pos, target);
        const $at = editor.state.selection.$from;
        const size = $at.parent.content.size;
        editor.commands.setTextSelection({ from: $at.start() + Math.min(start, size), to: $at.start() + Math.min(end, size) });
        return { ok: true };
      }
      case 'insert':
        return this.insertBlock(editor);
      // the page picker opens where the caret is, as typing [[ does; not in code, where it is text
      case 'pageLink':
        if (editor.state.selection.$from.parent.type.spec.code) return { ok: false };
        return { ok: chain().insertContent('[[').run() };
      default:
        return { ok: false };
    }
  }

  private link(editor: Editor, raw: unknown): { ok: boolean } {
    const text = typeof raw === 'string' ? raw : '';
    if (!text.trim()) return { ok: editor.chain().focus().extendMarkRange('link').unsetLink().run() };
    const href = normalizeHref(text);
    if (!href) return { ok: false };
    if (editor.state.selection.empty && !editor.isActive('link')) {
      // nothing picked: the address goes in as the link's text, as a pasted address would
      return {
        ok: editor.chain().focus().insertContent({ type: 'text', text: text.trim(), marks: [{ type: 'link', attrs: { href } }] }).run(),
      };
    }
    return { ok: editor.chain().focus().extendMarkRange('link').setLink({ href }).run() };
  }

  // the slash menu on a line of its own: the line at the caret when it is empty, otherwise a new one after it, made the
  // way Return makes it (a new item in a list, a paragraph after a heading). not in code, where a slash is text
  private insertBlock(editor: Editor): { ok: boolean } {
    const { $from, empty } = editor.state.selection;
    if ($from.parent.type.spec.code) return { ok: false };
    if (!empty || $from.parent.content.size > 0) {
      editor.chain().focus().setTextSelection($from.end()).run();
      editor.commands.keyboardShortcut('Enter');
    }
    return { ok: editor.chain().focus().insertContent('/').run() };
  }
}

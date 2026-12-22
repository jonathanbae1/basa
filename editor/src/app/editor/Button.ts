import { Node, type Editor } from '@tiptap/core';
import { markdownToDoc } from '../../core/markdown/parse';
import { getHost } from '../../host/EditorHost';
import { getState } from '../../host/workspace';
import type { PageId } from '../../core/model';
import type { Result } from '../../host/EditorHost';
import { parseButton, runButton } from '../buttons/executor';
import type { PageLinkOptions } from './PageLink';
import { t } from '../i18n';
import { buttonEditor } from './ButtonEditor';

// Runs a button that sits in the page, for a person who pressed it. What it inserts goes after the block the button is
// in, whose end is `end()`: undefined once the block is gone.
export function runPageButton(button: unknown, editor: Editor, resolve: (target: string) => PageId | null, end: () => number | undefined): Promise<Result<void>> {
  let inserted = 0;
  return runButton(button, {
    resolve,
    execute: commands => getHost().executeAcknowledged(commands),
    propertiesOf: id => getState().pages[id]?.database?.properties ?? null,
    open: (id, anchor) => getHost().openPage(id, null, anchor),
    insert: markdown => {
      const pos = end();
      if (pos === undefined) throw new Error('Button no longer exists');
      const doc = markdownToDoc(markdown, { resolvePage: resolve });
      const before = editor.state.doc.content.size;
      if (!editor.commands.insertContentAt(pos + inserted, doc.content ?? [])) throw new Error('Could not insert Markdown');
      inserted += editor.state.doc.content.size - before;
    },
  });
}

export const Button = Node.create<Pick<PageLinkOptions, 'resolveTarget' | 'findPages'>>({
  name: 'button', group: 'block', atom: true, selectable: true, draggable: true,
  addOptions() { return { resolveTarget: () => null, findPages: () => [] }; },
  addAttributes() { return { json: { default: '' }, valid: { default: false } }; },
  parseHTML() { return [{ tag: 'div[data-button-json]', getAttrs: element => ({ json: element.getAttribute('data-button-json') ?? '' }) }]; },
  renderHTML({ node }) { return ['div', { 'data-button-json': node.attrs.json }]; },
  addNodeView() {
    const options = this.options;
    return ({ node, getPos, editor }) => {
      let current = node;
      const dom = document.createElement('div');
      dom.className = 'button-block';
      dom.contentEditable = 'false';
      const render = () => {
        dom.replaceChildren();
        let button = null;
        try { button = parseButton(JSON.parse(String(current.attrs.json))); } catch { /* Display malformed source below. */ }
        if (!button) {
          const warning = document.createElement('div');
          warning.className = 'button-block-warning';
          warning.textContent = t('editor.invalidButton');
          const code = document.createElement('pre');
          code.textContent = String(current.attrs.json);
          dom.append(warning, code);
          return;
        }
        const run = document.createElement('button');
        run.type = 'button'; run.className = 'button button-block-run'; run.textContent = button.label;
        run.addEventListener('click', () => {
          if (!editor.isEditable) return;
          void runPageButton(button, editor, options.resolveTarget, () => {
            const pos = getPos();
            return pos === undefined ? undefined : pos + current.nodeSize;
          }).then(result => { if (!result.ok) getHost().toast(result.error, { tone: 'error' }); });
        });
        const edit = document.createElement('button');
        edit.type = 'button'; edit.className = 'button small button-block-edit'; edit.textContent = t('editor.editButton');
        edit.addEventListener('click', () => {
          if (!editor.isEditable) return;
          const panel = buttonEditor(button, options.findPages, definition => {
            const pos = getPos();
            if (pos === undefined) return;
            const atPos = editor.state.doc.nodeAt(pos);
            if (atPos?.type !== current.type) return;
            editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, {
              ...atPos.attrs, json: JSON.stringify(definition), valid: true,
            }));
          });
          dom.append(panel);
        });
        dom.append(run, edit);
      };
      render();
      return {
        dom,
        // The editor panel owns native selection and IME events. A press on
        // the rest of the draggable atom still belongs to ProseMirror.
        stopEvent: event => event.target instanceof Element && !!event.target.closest('.button-editor, button'),
        ignoreMutation: () => true,
        update(updated) {
          if (updated.type !== current.type) return false;
          current = updated;
          render();
          return true;
        },
      };
    };
  },
});

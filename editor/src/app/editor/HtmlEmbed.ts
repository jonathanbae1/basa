import { Node } from '@tiptap/core';
import { getHost } from '../../host/EditorHost';
import type { Transport } from '../../host/hostContext';
import { resourceBase } from '../../host/resourceBases';
import { t } from '../i18n';

let transport: Pick<Transport, 'request'> | null = null;

export function setEmbedTransport(value: Pick<Transport, 'request'>): void {
  transport = value;
}

// Two independent 32-bit hashes keep the URL stable for identical content.
function embedId(html: string): string {
  let a = 0x811c9dc5;
  let b = 0x9e3779b9;
  for (let i = 0; i < html.length; i++) {
    const c = html.charCodeAt(i);
    a = Math.imul(a ^ c, 0x01000193);
    b = Math.imul(b ^ c, 0x85ebca6b);
  }
  return `${(a >>> 0).toString(16).padStart(8, '0')}${(b >>> 0).toString(16).padStart(8, '0')}`;
}

// Until the page reports its own height (the host adds the script that does), and for a page that never does
const DEFAULT_HEIGHT = 240;
const MAX_HEIGHT = 10000;

// The frame of an embedded page, whether it came from a fenced block or from an .html file. The page runs with
// scripts and nothing else (no same-origin, so no reach into this document, the bridge or basa://files).
export function createEmbedFrame(title: string): { frame: HTMLIFrameElement; dispose(): void } {
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-scripts');
  // the frame's name for VoiceOver; a `title` would also show as a tooltip whenever the pointer rests on the frame
  frame.setAttribute('aria-label', title);
  // a page is written for a white browser window: without a background of its own, unstyled black text would
  // sit on the editor's dark theme
  frame.style.cssText = `display:block;width:100%;border:0;height:${DEFAULT_HEIGHT}px;background:#fff;color-scheme:light`;
  const onMessage = (event: MessageEvent) => {
    if (event.source !== frame.contentWindow || !event.data || event.data.type !== 'embed-height') return;
    const height = event.data.height;
    if (typeof height !== 'number' || !Number.isFinite(height) || height < 0) return;
    frame.style.height = `${Math.min(height, MAX_HEIGHT)}px`;
  };
  window.addEventListener('message', onMessage);
  return { frame, dispose: () => window.removeEventListener('message', onMessage) };
}

// Where to show an .html file of the vault from, or null when the host refuses. The host serves the folder of the
// file under an id of its own, so the page finds its relative style sheets, scripts and pictures and no other file.
export async function embedFileSource(path: string): Promise<string | null> {
  if (!transport) return null;
  const slash = path.lastIndexOf('/');
  const folder = slash < 0 ? '' : path.slice(0, slash);
  const id = `f${embedId(folder)}`;
  const reply = await transport.request({ type: 'embedFolder', embedId: id, folder });
  if (!reply || typeof reply !== 'object' || !('ok' in reply) || reply.ok !== true) return null;
  return `${resourceBase('embed')}${id}/${encodeURIComponent(path.slice(slash + 1))}`;
}

// Whether the vault holds the file at `path` (vault-relative) now. A page can link a file that sync has not adopted yet,
// and neither `basa://files/` nor `basa://embed/` tells a missing file from a present one before it is requested. With no
// host to ask, nothing is known and the file counts as there.
export async function vaultFileExists(path: string): Promise<boolean> {
  if (!transport) return true;
  const reply = await transport.request({ type: 'fileExists', path });
  return !!reply && typeof reply === 'object' && 'ok' in reply && reply.ok === true;
}

// Shows an .html file of the vault as a page of its own, filling the page area of the window instead of one frame of this
// page (the host's Back returns to this page). `path` is vault-relative, as for `embedFileSource`.
export async function openHtmlFile(path: string): Promise<void> {
  const reply = transport ? await transport.request({ type: 'openHtmlFile', path }) : null;
  if (!reply || typeof reply !== 'object' || !('ok' in reply) || reply.ok !== true) {
    getHost().toast(t('toasts.fileMissing'), { tone: 'error' });
  }
}

export const HtmlEmbed = Node.create({
  name: 'htmlEmbed',
  group: 'block',
  atom: true,
  selectable: true,
  draggable: true,
  addAttributes() {
    return { html: { default: '' } };
  },
  parseHTML() {
    return [{ tag: 'div[data-html-embed]', getAttrs: (element) => ({ html: element.getAttribute('data-html-embed') ?? '' }) }];
  },
  renderHTML({ node }) {
    return ['div', { 'data-html-embed': String(node.attrs.html ?? '') }];
  },
  addNodeView() {
    return ({ node, getPos, editor }) => {
      let current = node;
      let generation = 0;
      let destroyed = false;
      const dom = document.createElement('div');
      dom.className = 'media-block media-html';
      dom.contentEditable = 'false';
      const edit = document.createElement('button');
      edit.type = 'button';
      edit.className = 'button small';
      edit.textContent = t('editor.editSource');
      const { frame, dispose } = createEmbedFrame('HTML embed');
      dom.append(edit, frame);

      const load = (html: string) => {
        const version = ++generation;
        frame.removeAttribute('src');
        const id = embedId(html);
        if (!transport) return;
        void transport.request({ type: 'embedContent', embedId: id, html }).then((reply) => {
          if (!destroyed && version === generation && reply && typeof reply === 'object' && 'ok' in reply && reply.ok === true) {
            frame.src = `${resourceBase('embed')}${id}`;
          }
        }).catch((error: unknown) => {
          console.error('Failed to register HTML embed', error);
        });
      };
      edit.addEventListener('click', () => {
        if (!editor.isEditable) return;
        getHost().openDialog({
          kind: 'source', title: 'Edit HTML source', value: String(current.attrs.html ?? ''), language: 'markdown',
          onSave: (html) => {
            const pos = getPos();
            if (pos === undefined) return;
            const atPos = editor.state.doc.nodeAt(pos);
            if (atPos?.type !== current.type) return;
            editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...atPos.attrs, html }));
          },
        });
      });
      load(String(current.attrs.html ?? ''));
      return {
        dom,
        update(updated) {
          if (updated.type !== current.type) return false;
          const previous = current.attrs.html;
          current = updated;
          if (updated.attrs.html !== previous) load(String(updated.attrs.html ?? ''));
          return true;
        },
        destroy() {
          destroyed = true;
          dispose();
        },
      };
    };
  },
});

export const htmlEmbed = [HtmlEmbed];

import { Extension, Node, type Editor, type JSONContent } from '@tiptap/core';
import { type Node as PmNode, type Slice } from '@tiptap/pm/model';
import { NodeSelection, Plugin, TextSelection, type Transaction } from '@tiptap/pm/state';
import type { EditorView } from '@tiptap/pm/view';
import { mediaKind, resolveMediaPath, vaultFileUrl, youtubeId } from '../../core/loader';
import type { FileMeta } from '../../core/model';
import { downloadFile, fileUrlNow, formatBytes, getFile, onFilesChanged, storeFiles } from '../../host/attachments';
import { settlePickedFiles } from '../../host/files';
import { copyRich, fetchImage } from '../../host/desktop';
import { getHost, type StoredFile } from '../../host/EditorHost';
import { resourceBase } from '../../host/resourceBases';
import { currentPagePath } from '../../host/workspace';
import { t } from '../i18n';
import { audioPlayer } from './AudioPlayer';
import { selectBlockRange, selectedBlocks } from './BlockSelect';
import { createEmbedFrame, embedFileSource, openHtmlFile, vaultFileExists } from './HtmlEmbed';
import { youtubeEmbed } from './MediaEmbeds';

export { mediaKind, youtubeId };
type Align = 'left' | 'center' | 'right' | null;

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    image: {
      setImageAlign: (align: Align) => ReturnType;
      addCaption: () => ReturnType;
    };
  }
}

const alignAttribute = 'data-align';
const captionTag = 'figcaption';
const Figure = Node.create({
  name: 'figure',
  group: 'block',
  content: `image ${captionTag}?`,
  addAttributes() {
    return { align: { default: null, parseHTML: (element) => element.getAttribute(alignAttribute),
      renderHTML: ({ align }) => ({ [alignAttribute]: align }) } };
  },
  parseHTML: () => [{ tag: 'figure', getAttrs: (element) => element.firstElementChild?.matches('img') ? null : false }],
  renderHTML: ({ HTMLAttributes }) => ['figure', HTMLAttributes, 0],
});

const Figcaption = Node.create({
  name: captionTag,
  content: 'inline*',
  parseHTML: () => [{ tag: captionTag }],
  renderHTML: ({ HTMLAttributes }) => [captionTag, HTMLAttributes, 0],
});

function selectedFigure({ selection }: Transaction): { image: PmNode; pos: number; figure?: PmNode } | null {
  const { $from } = selection;
  if (selection instanceof NodeSelection && selection.node.type.name === 'figure' && selection.node.firstChild) {
    return { pos: $from.pos, image: selection.node.firstChild, figure: selection.node };
  }
  for (let depth = $from.depth; depth > 0; depth--) {
    const figure = $from.node(depth);
    if (figure.type.name === 'figure' && figure.firstChild) return { pos: $from.before(depth), image: figure.firstChild, figure };
  }
  return selection instanceof NodeSelection && selection.node.type.name === 'image' ? { pos: $from.pos, image: selection.node } : null;
}

function button(className: string, label: string, action: () => void): HTMLButtonElement {
  const control = document.createElement('button');
  control.type = 'button';
  control.className = className;
  control.textContent = label;
  control.addEventListener('click', action);
  return control;
}

function videoPlayer(): HTMLVideoElement {
  const element = document.createElement('video');
  element.controls = true;
  element.preload = 'metadata';
  return element;
}

function filePlayer(path: string, kind: 'audio' | 'video' | 'pdf' | 'html', row: HTMLElement, title: string, attachment: boolean) {
  const dom = document.createElement('div');
  dom.className = `media-block media-${kind}`;
  const html = kind === 'html' ? createEmbedFrame(title) : undefined;
  const sound = kind === 'audio' ? audioPlayer() : undefined;
  let surface: HTMLMediaElement | HTMLIFrameElement | undefined;
  let open: HTMLButtonElement | undefined;
  if (html) {
    surface = html.frame;
    open = button('file-open', t('editor.openHtmlFile'), () => { void openHtmlFile(path); });
    open.disabled = true;
    const save = row.querySelector('.file-save');
    row.insertBefore(open, save);
  } else if (kind === 'pdf') {
    const host = typeof window !== 'undefined' && window.basaResourceBases ? getHost() : null;
    if (host && typeof host.openVaultLink === 'function') {
      open = button('file-open', t('editor.openHtmlFile'), () => {
        const encoded = path.split('/').map(encodeURIComponent).join('/');
        void host.openVaultLink(`/${encoded}`, null).then((opened) => {
          if (!opened) host.toast(t('toasts.fileMissing'), { tone: 'error' });
        }, (error: unknown) => {
          console.error('Failed to open PDF', error);
        });
      });
      open.disabled = true;
      const save = row.querySelector('.file-save');
      row.insertBefore(open, save);
    } else {
      surface = document.createElement('iframe');
      surface.title = title;
    }
  } else surface = sound?.audio ?? videoPlayer();
  // what stands in the block: an audio element sits inside its player
  const box = sound?.dom ?? surface;
  const note = document.createElement('div');
  note.className = 'file-unsynced';
  note.textContent = t('editor.fileNotSynced');
  dom.append(row);
  if (box) dom.append(box);
  let revision = 0;
  let disposed = false;
  let waiting = true;
  async function refresh() {
    const token = ++revision;
    if (attachment) {
      const exists = await vaultFileExists(path);
      if (disposed || token !== revision) return;
      waiting = !exists;
      dom.classList.toggle('is-unsynced', !exists);
      if (!exists) {
        dom.classList.add('is-missing');
        if (open) open.disabled = true;
        surface?.removeAttribute('src');
        dom.insertBefore(note, box ?? null);
        return;
      }
    } else waiting = false;
    note.remove();
    const url = kind === 'html' ? await embedFileSource(path) : fileUrlNow(path);
    if (disposed || token !== revision) return;
    if (url !== null) { if (surface) surface.src = url; }
    else surface?.removeAttribute('src');
    dom.classList.toggle('is-missing', url === null);
    if (open) open.disabled = url === null;
  }
  const unsubscribe = attachment ? onFilesChanged((paths) => {
    if (waiting && paths.has(path)) void refresh();
  }) : undefined;
  void refresh();
  return {
    dom,
    destroy() { disposed = true; unsubscribe?.(); html?.dispose(); sound?.destroy(); },
  };
}

const https = /^https:\/\//i;

export const Image = Node.create({
  name: 'image',
  group: 'block',
  atom: true,
  draggable: true,
  addExtensions: () => [Figure, Figcaption],
  addAttributes() {
    return {
      fileId: { default: null, rendered: false, parseHTML: (element) => element.getAttribute('data-file-id') },
      src: { default: null, rendered: false, parseHTML: (element) => {
        const source = element.getAttribute('src');
        return element.getAttribute('data-src') ?? (element.hasAttribute('data-file-id') && source?.startsWith('data:') ? null : source);
      } },
      alt: { default: null },
      width: { default: null, parseHTML: (element) => {
        const value = element.getAttribute('width');
        return value && /^\d+(?:\.\d+)?$/.test(value) ? Number(value) : null;
      } },
    };
  },
  parseHTML: () => [{ tag: 'img' }],
  renderHTML({ node, HTMLAttributes }) {
    const { fileId, src } = node.attrs;
    return ['img', { ...HTMLAttributes, src, 'data-file-id': fileId, 'data-src': fileId ? src : null }];
  },
  addCommands() {
    return {
      setImageAlign: (align) => ({ tr, dispatch }) => {
        const target = selectedFigure(tr);
        if (!target) return false;
        if (!dispatch) return true;
        const { pos, image, figure } = target;
        if (figure) tr.setNodeAttribute(pos, 'align', align);
        else {
          tr.replaceWith(pos, pos + image.nodeSize, tr.doc.type.schema.nodes.figure!.create({ align }, image));
          tr.setSelection(NodeSelection.create(tr.doc, pos + 1));
        }
        return true;
      },
      addCaption: () => ({ tr, dispatch }) => {
        const target = selectedFigure(tr);
        if (!target) return false;
        if (!dispatch) return true;
        const { pos, image, figure } = target;
        const nodes = tr.doc.type.schema.nodes;
        const captionPos = pos + 1 + image.nodeSize;
        if (!figure) tr.replaceWith(pos, pos + image.nodeSize, nodes.figure!.create(null, [image, nodes[captionTag]!.create()]));
        else if (figure.childCount === 1) tr.insert(captionPos, nodes[captionTag]!.create());
        tr.setSelection(TextSelection.create(tr.doc, captionPos + 1)).scrollIntoView();
        return true;
      },
    };
  },
  addNodeView() {
    return ({ node: initial, editor, getPos }) => {
      let node = initial;
      const { fileId } = node.attrs as { fileId: string | null };
      const src: string = node.attrs.src ?? '';
      const videoId = !fileId && src ? youtubeId(src) : null;
      if (videoId) return { dom: youtubeEmbed(document.createElement('figure'), videoId), stopEvent: (event) => event.type === 'click' };
      const dom = document.createElement('figure');
      dom.className = 'image-block';
      dom.contentEditable = 'false';
      const path = !fileId && src ? resolveMediaPath(src, currentPagePath(), 'dotPrefixed') : null;
      const kind = path !== null ? mediaKind(src) : null;
      if (path !== null && kind === 'html') {
        const row = document.createElement('div');
        row.className = 'file-block is-compact';
        const embed = filePlayer(path, kind, row, node.attrs.alt || path, false);
        dom.append(embed.dom);
        return { dom, destroy: embed.destroy, stopEvent: (event) => event.type === 'click', ignoreMutation: () => true };
      }
      if (path !== null && kind === 'audio') {
        const sound = audioPlayer();
        sound.audio.src = vaultFileUrl(path);
        dom.classList.add('media-block', 'media-audio');
        dom.append(sound.dom);
        return {
          dom,
          stopEvent: (event) => event.type === 'click' || (event.target instanceof Element && !!event.target.closest('.audio-player')),
          ignoreMutation: () => true,
          destroy: sound.destroy,
        };
      }
      if (path !== null && kind === 'video') {
        const local = videoPlayer();
        local.src = vaultFileUrl(path);
        dom.classList.add('media-block', 'media-video');
        dom.append(local);
        return { dom, stopEvent: (event) => event.type === 'click', ignoreMutation: () => true };
      }

      const frame = document.createElement('span');
      frame.className = 'image-frame';
      const img = document.createElement('img');
      img.draggable = false;
      dom.append(frame);
      frame.append(img);
      const message = document.createElement('div');
      message.className = 'image-remote';
      message.setAttribute('role', 'status');
      const remote = !fileId && path === null && https.test(src) && URL.canParse(src);
      let stopResize: (() => void) | undefined;
      let dead = false;
      let objectUrl: string | undefined;

      function width(value: number | null) {
        frame.style.width = value === null ? '' : `${value}px`;
      }
      function paint() {
        img.alt = node.attrs.alt ?? '';
        width(node.attrs.width);
      }
      function missing(label: string) {
        dom.classList.remove('is-loading');
        dom.classList.add('is-missing');
        message.textContent = label;
        if (remote || fileId || path !== null) message.append(button('button small', t('editor.retryImage'), retry));
        dom.append(message);
      }
      function load(url: string) {
        dom.classList.remove('is-missing');
        dom.classList.add('is-loading');
        message.remove();
        img.src = url;
      }
      img.addEventListener('load', () => dom.classList.remove('is-loading'));
      const failed = () => {
        if (!dead) missing(remote ? t('editor.couldNotLoadImage') : fileId ? t('editor.imageMissing') : t('editor.imageNotFound', { src }));
      };
      function retry() {
        if (fileId) {
          const url = fileUrlNow(fileId);
          if (url === null) failed();
          else load(url);
        } else if (!remote) load(vaultFileUrl(path ?? ''));
        else if (!window.webkit?.messageHandlers?.basa) load(src);
        else {
          message.textContent = t('editor.loadingImage');
          dom.classList.add('is-loading');
          void fetchImage(src).then(file => {
            if (dead) return;
            if (!file) return failed();
            if (objectUrl) URL.revokeObjectURL(objectUrl);
            objectUrl = URL.createObjectURL(new Blob([file.data], { type: file.type }));
            load(objectUrl);
          }, failed);
        }
      }
      img.addEventListener('error', failed);
      paint();
      if (remote) {
        message.append(t('editor.imageFrom', { host: new URL(src).host }), button('button small', t('editor.loadImage'), retry));
        dom.append(message);
      } else if (fileId || path !== null || src === '') retry();
      else failed();

      function beginResize(event: PointerEvent, direction: number) {
        if (!editor.isEditable || editor.isDestroyed || event.button !== 0) return;
        const { pointerId, clientX } = event;
        event.preventDefault();
        event.stopPropagation();
        stopResize?.();
        const root = editor.view.dom;
        const max = Math.max(60, root.clientWidth || root.getBoundingClientRect().width);
        const start = img.getBoundingClientRect().width || frame.getBoundingClientRect().width || node.attrs.width || max;
        let next = start;
        const move = (pointer: PointerEvent) => {
          if (pointer.pointerId !== pointerId) return;
          next = Math.round(Math.max(60, Math.min(max, start + direction * (pointer.clientX - clientX) * 2)));
          width(next);
        };
        const end = (pointer: PointerEvent) => {
          if (pointer.pointerId !== pointerId) return;
          cancel();
          const pos = editor.isDestroyed ? undefined : getPos();
          if (typeof pos !== 'number') return;
          const saved = next >= max ? null : next;
          if (saved !== node.attrs.width) editor.view.dispatch(editor.state.tr.setNodeAttribute(pos, 'width', saved));
          else width(saved);
        };
        const cancelPointer = (pointer: PointerEvent) => { if (pointer.pointerId === pointerId) cancel(); };
        function cancel() {
          window.removeEventListener('pointermove', move);
          window.removeEventListener('pointerup', end);
          window.removeEventListener('pointercancel', cancelPointer);
          stopResize = undefined;
        }
        stopResize = cancel;
        window.addEventListener('pointermove', move);
        window.addEventListener('pointerup', end);
        window.addEventListener('pointercancel', cancelPointer);
      }
      for (const [side, direction] of [['left', -1], ['right', 1]] as const) {
        const handle = document.createElement('span');
        handle.className = `image-resize is-${side}`;
        handle.addEventListener('pointerdown', (event) => beginResize(event, direction));
        frame.append(handle);
      }
      return {
        dom,
        update(next) {
          if (next.type !== node.type || next.attrs.fileId !== node.attrs.fileId || next.attrs.src !== node.attrs.src) return false;
          node = next;
          paint();
          return true;
        },
        ignoreMutation: () => true,
        stopEvent: (event) => event.target instanceof Element && !!event.target.closest('button, .image-resize'),
        destroy() { dead = true; stopResize?.(); if (objectUrl) URL.revokeObjectURL(objectUrl); },
      };
    };
  },
});

export const FileAttachment = Node.create({
  name: 'fileAttachment',
  group: 'block',
  atom: true,
  draggable: true,
  addAttributes() {
    return {
      fileId: { default: null, rendered: false, parseHTML: (element) => element.getAttribute('data-file-id') },
      name: { default: '', rendered: false, parseHTML: (element) => element.getAttribute('data-name') ?? element.textContent },
      size: { default: 0, rendered: false, parseHTML: (element) => Number(element.getAttribute('data-size')) },
    };
  },
  parseHTML: () => [{ tag: 'div[data-file-attachment]' }],
  renderHTML({ node, HTMLAttributes }) {
    const { fileId, name, size } = node.attrs;
    return ['div', { ...HTMLAttributes, 'data-file-attachment': '', 'data-file-id': fileId, 'data-name': name, 'data-size': size }, name];
  },
  addNodeView() {
    return ({ node }) => {
      const { fileId, name, size } = node.attrs as { fileId: string | null; name: string; size: number };
      const row = document.createElement('div');
      row.className = 'file-block';
      const title = document.createElement('span');
      title.className = 'file-name';
      title.textContent = name;
      const meta = document.createElement('span');
      meta.className = 'file-meta';
      // Markdown links carry a path and name, not a byte count. Ask the
      // protected file origin for headers only; never load media to measure it.
      if (size > 0 || !fileId) meta.textContent = formatBytes(size);
      else {
        const url = fileUrlNow(fileId);
        if (url?.startsWith(resourceBase('files'))) {
          void fetch(url, { method: 'HEAD' }).then(response => {
            const bytes = response.headers.get('Content-Length');
            if (response.ok && bytes !== null) meta.textContent = formatBytes(Number(bytes));
          }, () => { meta.hidden = true; });
        }
      }
      const save = button('file-save', t('editor.saveACopy'), () => { if (fileId) void downloadFile(fileId); });
      row.append(title, meta, save);
      const media = fileId ? mediaKind(name) : null;
      const stopEvent = (event: Event) => event.target instanceof Element && !!event.target.closest('button, .audio-player, video, iframe');
      if (!fileId || !media) return { dom: row, stopEvent, ignoreMutation: () => true };
      row.classList.add('is-compact');
      const result = filePlayer(fileId, media, row, name, true);
      return { ...result, stopEvent, ignoreMutation: () => true };
    };
  },
});

export function mediaNodes(files: FileMeta[]): JSONContent[] {
  return files.map(({ id, name, type, size }) => type.startsWith('image/')
    ? { type: 'image', attrs: { fileId: id, alt: name.replace(/\.[^.]+$/, '') } }
    : { type: 'fileAttachment', attrs: { fileId: id, name, size } });
}

// stores `files` and inserts what the vault made of them: at `at` (a document position, moved along with the edits made
// while the files are being stored), or at the selection without one
export async function insertFiles(editor: Editor, files: File[], at?: number): Promise<void> {
  if (!files.length) return;
  if (editor.isDestroyed || !editor.isEditable) {
    settlePickedFiles(files, 'failed');
    return;
  }
  let target = at;
  const follow = ({ transaction }: { transaction: Transaction }) => {
    if (target !== undefined && transaction.docChanged) target = transaction.mapping.map(target);
  };
  editor.on('transaction', follow);
  let stored: FileMeta[];
  try {
    stored = await storeFiles(files);
  } catch (error) {
    settlePickedFiles(files, 'failed');
    throw error;
  } finally {
    editor.off('transaction', follow);
  }
  if (!stored.length || editor.isDestroyed || !editor.isEditable) {
    settlePickedFiles(files, 'failed');
    return;
  }
  const nodes = mediaNodes(stored);
  let inserted: boolean;
  try {
    inserted = target === undefined
      ? editor.commands.insertContent(nodes)
      : editor.commands.insertContentAt(Math.min(target, editor.state.doc.content.size), nodes);
  } catch (error) {
    settlePickedFiles(files, 'failed');
    throw error;
  }
  settlePickedFiles(files, inserted ? 'inserted' : 'failed');
}

function clipboardFile(source: string): Promise<File | null> | File | null {
  const data = /^data:(image\/[\w.+-]+);base64,(.*)$/is.exec(source);
  if (data) {
    try {
      const type = data[1]!;
      const bytes = Uint8Array.from(atob(data[2]!), (character) => character.charCodeAt(0));
      return new File([bytes], `image.${type.slice(6).split('+')[0]}`, { type });
    } catch { return null; }
  }
  if (!https.test(source)) return null;
  return fetchImage(source).then((file) => {
    if (!file) return null;
    const type = file.type || 'image/png';
    return new File([file.data], `image.${type.split('/')[1]?.split('+')[0] ?? 'png'}`, { type });
  });
}

async function adoptImages(editor: Editor, from: number, to: number, sources: ReadonlySet<string>) {
  let pending: { pos: number; src: string }[] = [];
  editor.state.doc.nodesBetween(from, Math.min(to, editor.state.doc.content.size), (node, pos) => {
    if (node.type.name === 'image' && !node.attrs.fileId && sources.has(node.attrs.src)) pending.push({ pos, src: node.attrs.src });
  });
  if (!pending.length) return;
  const track = ({ transaction }: { transaction: Transaction }) => {
    if (!transaction.docChanged) return;
    pending = pending.filter((item) => {
      const result = transaction.mapping.mapResult(item.pos, 1);
      if (result.deleted) return false;
      const next = transaction.doc.nodeAt(result.pos);
      if (!next || next.type.name !== 'image' || next.attrs.src !== item.src || next.attrs.fileId) return false;
      item.pos = result.pos;
      return true;
    });
  };
  editor.on('transaction', track);
  try {
    const stored = new Map<string, string>();
    await Promise.all([...new Set(pending.map(({ src }) => src))].map(async (src) => {
      const file = await clipboardFile(src);
      if (!file || editor.isDestroyed || !pending.some((item) => item.src === src)) return;
      const [meta] = await storeFiles([file]);
      if (meta) stored.set(src, meta.id);
    }));
    if (editor.isDestroyed || !stored.size) return;
    const { tr } = editor.state;
    for (const { pos, src } of pending) {
      const node = tr.doc.nodeAt(pos);
      const fileId = stored.get(src);
      if (fileId && node?.type.name === 'image' && node.attrs.src === src && !node.attrs.fileId) {
        tr.setNodeMarkup(pos, undefined, { ...node.attrs, fileId, src: null });
      }
    }
    if (tr.docChanged) editor.view.dispatch(tr);
  } finally { editor.off('transaction', track); }
}

function pasteRich(view: EditorView, editor: Editor, slice: Slice) {
  const sources = new Set<string>();
  slice.content.descendants((node) => {
    if (node.type.name === 'image' && !node.attrs.fileId && typeof node.attrs.src === 'string') sources.add(node.attrs.src);
  });
  const { tr, doc } = view.state;
  tr.replaceSelection(slice).setMeta('paste', true).setMeta('uiEvent', 'paste').scrollIntoView();
  const from = sources.size ? doc.content.findDiffStart(tr.doc.content) : null;
  const to = from === null ? null : doc.content.findDiffEnd(tr.doc.content)?.b;
  view.dispatch(tr);
  if (from !== null && to !== undefined && to !== null && from < to) void adoptImages(editor, from, to, sources);
}

async function copyPortable(dom: HTMLElement, text: string) {
  const images = [...dom.querySelectorAll<HTMLImageElement>('img[data-file-id]')];
  if (!images.length || (!text && dom.childElementCount === 1 && images.length === 1)) return;
  const files = new Map<string, Promise<StoredFile | null>>();
  await Promise.all(images.map(async (img) => {
    const id = img.dataset.fileId!;
    let request = files.get(id);
    if (!request) { request = getFile(id); files.set(id, request); }
    const file = await request;
    if (!file) return;
    const bytes = new Uint8Array(file.data);
    const parts: string[] = [];
    for (let i = 0; i < bytes.length; i += 0x6000) parts.push(String.fromCharCode(...bytes.subarray(i, i + 0x6000)));
    img.src = `data:${file.meta.type};base64,${btoa(parts.join(''))}`;
  }));
  await copyRich(text, dom.innerHTML);
}

function copyBlocks(view: EditorView, event: ClipboardEvent, cut: boolean): boolean {
  const range = selectedBlocks(view.state);
  if (!range || !event.clipboardData) return false;
  const { from, to } = range;
  const { dom, text } = view.serializeForClipboard(view.state.doc.slice(from, to));
  event.clipboardData.setData('text/plain', text);
  event.clipboardData.setData('text/html', dom.innerHTML);
  event.preventDefault();
  void copyPortable(dom, text);
  if (cut && view.editable) {
    view.dispatch(view.state.tr.deleteRange(from, to).setMeta('uiEvent', 'cut').scrollIntoView());
    selectBlockRange(view, null);
  }
  return true;
}

const carriesFiles = (event: DragEvent) => !!event.dataTransfer && Array.from(event.dataTransfer.types).includes('Files');

// A file dropped on the page attaches to it. The text takes the file where it was dropped. A drop the text does not take,
// in the margins, below the last block, on the title or on a view inside the page, attaches it where it fell if that is in
// the text, and otherwise after the last block. Without a handler on the page the web view would open the dropped file.
export const FileDrop = Extension.create({
  name: 'fileDrop',
  addProseMirrorPlugins() {
    const acceptFiles = (files: FileList, at?: number) => void insertFiles(this.editor, Array.from(files), at);
    return [new Plugin({ view: (view) => {
      const page = view.dom.ownerDocument;
      // a file drag no handler has taken yet, on the page or on a view in it, but not on another editable text
      const untaken = (event: DragEvent) => {
        const target = event.target;
        if (!(target instanceof Element) || event.defaultPrevented || !view.editable || !carriesFiles(event)) return false;
        const editable = target.closest('[contenteditable="true"]');
        return (!editable || editable === view.dom) && !target.closest('input[type="file"]');
      };
      const accept = (event: DragEvent) => {
        if (!untaken(event)) return;
        event.preventDefault();
        if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy';
      };
      const drop = (event: DragEvent) => {
        if (!untaken(event) || !event.dataTransfer?.files.length) return;
        event.preventDefault();
        const inText = event.target instanceof Element && view.dom.contains(event.target);
        const hit = inText ? view.posAtCoords({ left: event.clientX, top: event.clientY }) : null;
        acceptFiles(event.dataTransfer.files, hit?.pos ?? view.state.doc.content.size);
      };
      page.addEventListener('dragenter', accept);
      page.addEventListener('dragover', accept);
      page.addEventListener('drop', drop);
      return { destroy() {
        page.removeEventListener('dragenter', accept);
        page.removeEventListener('dragover', accept);
        page.removeEventListener('drop', drop);
      } };
    }, props: {
      handleDOMEvents: {
        copy: (view, event) => copyBlocks(view, event, false),
        cut: (view, event) => copyBlocks(view, event, true),
        drop(view, event) {
          if (!view.editable || !event.dataTransfer?.files?.length) return false;
          const target = view.posAtCoords({ left: event.clientX, top: event.clientY });
          event.preventDefault();
          acceptFiles(event.dataTransfer.files, target?.pos ?? view.state.doc.content.size);
          return true;
        },
      },
      handlePaste: (view, event, slice) => {
        if (!view.editable) return false;
        const clipboard = event.clipboardData;
        const files = clipboard?.files;
        const isHTML = !!clipboard?.getData('text/html');
        if (clipboard && (!isHTML || !slice.content.textBetween(0, slice.content.size).trim())) {
          if (files?.length) {
            acceptFiles(files);
            return true;
          }
          // Some web views expose a screenshot only through items, not files.
          if (clipboard.items?.length) {
            const images: File[] = [];
            for (const item of clipboard.items) {
              if (item.kind !== 'file' || !item.type.startsWith('image/')) continue;
              const file = item.getAsFile();
              if (file) images.push(file);
            }
            if (images.length) {
              void insertFiles(this.editor, images);
              return true;
            }
          }
        }
        if (!isHTML) return false;
        let image = false;
        slice.content.descendants((node) => { if (node.type.name === 'image') image = true; });
        if (!image) return false;
        pasteRich(view, this.editor, slice);
        return true;
      },
    } })];
  },
});

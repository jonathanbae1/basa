// Build a real test editor with Basa’s extensions and the block identity plugin. The scripted
// host records session output and supplies replies and host messages.
import { Editor, Extension } from '@tiptap/core';
import { createExtensions } from '../app/editor/extensions';
import type { DocNode } from '../core/model';
import { markdownToDoc } from '../core/markdown/parse';
import { blockIds } from './blockIdentity';
import { PageSession } from './pageSession';
import type { SessionOutput } from './pageSession';
import type { AckMessage, ConflictStateMessage, FlushReply, PageLoad, PatchMessage, PatchOp, PatchReply, ResyncMessage, WriteMessage } from './protocol';

export interface KitOptions {
  generation?: number;
  revision?: string;
  readOnly?: boolean;
  pageId?: string;
}

export interface Kit {
  editor: Editor;
  session: PageSession;
  // everything the session posted, and the writes among it
  posts: Array<WriteMessage | ResyncMessage>;
  writes: WriteMessage[];
  resyncs: ResyncMessage[];
  // the requests the host answers, in order
  requests: ConflictStateMessage[];
  logs: string[];
  // how many times a load of the loaded page was applied
  loads: number;
  // what the host answers a request with; ok by default
  requestReply: (message: ConflictStateMessage) => Promise<unknown>;
  // the ids of the saved top-level blocks right now
  ids(): string[];
  // the text of each saved top-level block
  texts(): string[];
  ack(write: WriteMessage, ok?: boolean, revision?: string): void;
  ackOutcome(write: WriteMessage, outcome: AckMessage['outcome'], extra?: Partial<AckMessage>): void;
  // types `text` `offset` characters into the saved block `index`
  type(index: number, offset: number, text: string): void;
  // sends the host's patch from the session's base revision (or `from`) to `to`
  patch(ops: PatchOp[], to?: string, extra?: Partial<PatchMessage>): PatchReply;
  flush(): FlushReply;
  composition(phase: 'start' | 'end'): void;
  // the host sends the loaded page again; false when it was parked
  reload(doc: DocNode | string, revision: string, generation: number, extra?: Partial<PageLoad>): boolean;
  destroy(): void;
}

// a Tiptap editor with the extensions of the page editor and the block identity plugin of `session`; not yet
// attached
export function makeEditor(session: PageSession): Editor {
  return new Editor({
    element: document.createElement('div'),
    extensions: [
      ...createExtensions({
        onBlockMenu: () => {},
        resolvePage: () => null,
        openTag: () => {},
        createChild: () => null,
        openDate: () => {},
        getTitle: () => null,
        subscribe: () => () => {},
        open: () => {},
        findPages: () => [],
        createPage: () => null,
        resolveTarget: () => null,
        createFromTarget: () => null,
        renderEmbed: () => null,
      }),
      Extension.create({ name: 'blockIdentity', addProseMirrorPlugins: () => [session.plugin()] }),
    ],
  });
}

export function makeKit(source: DocNode | string, generation = 1, options: KitOptions = {}): Kit {
  const doc = typeof source === 'string' ? markdownToDoc(source) : source;
  const pageId = options.pageId ?? 'page-1';
  const posts: Kit['posts'] = [];
  const writes: WriteMessage[] = [];
  const resyncs: ResyncMessage[] = [];
  const requests: ConflictStateMessage[] = [];
  const logs: string[] = [];
  const out: SessionOutput = {
    post: (message) => {
      posts.push(message);
      if (message.type === 'write') writes.push(message);
      else resyncs.push(message);
    },
    request: (message) => {
      requests.push(message);
      return kit.requestReply(message);
    },
    log: (level, text) => logs.push(`${level}: ${text}`),
    loaded: () => {
      kit.loads++;
    },
  };
  const session = new PageSession(
    { pageId, revision: options.revision ?? 'r1', doc, readOnly: options.readOnly ?? false, generation: options.generation ?? generation },
    out,
  );
  const editor = makeEditor(session);
  session.attach(editor);
  const kit: Kit = {
    editor,
    session,
    posts,
    writes,
    resyncs,
    requests,
    logs,
    loads: 0,
    requestReply: (message) => Promise.resolve({ ok: true, file: `copy-of-${message.pageId}.md` }),
    ids: () => [...blockIds(editor.state)].slice(0, session.savedBlockCount(editor.state)),
    texts: () => {
      const texts: string[] = [];
      const saved = session.savedBlockCount(editor.state);
      editor.state.doc.forEach((node, _offset, index) => {
        if (index < saved) texts.push(node.textContent);
      });
      return texts;
    },
    ack: (write, ok = true, revision = 'r2') =>
      session.ack({
        type: 'ack',
        requestId: write.requestId,
        ok,
        ...(ok && revision ? { revision } : {}),
        ...(ok ? {} : { error: 'refused' }),
      }),
    ackOutcome: (write, outcome, extra = {}) =>
      session.ack({ type: 'ack', requestId: write.requestId, ok: outcome === 'applied' || outcome === 'merged', outcome, ...extra }),
    type: (index, offset, text) => {
      editor.commands.setTextSelection(insideBlock(editor, index, offset));
      editor.commands.insertContent(text);
    },
    patch: (ops, to = 'r-patch', extra = {}) =>
      session.patch({ type: 'patch', pageId, fromRevision: session.baseRevision, toRevision: to, ops, ...extra }),
    flush: () => session.flush(pageId),
    composition: (phase) => {
      editor.view.dom.dispatchEvent(new Event(phase === 'start' ? 'compositionstart' : 'compositionend'));
    },
    reload: (source, revision, gen, extra = {}) =>
      session.receiveLoad({
        pageId,
        revision,
        doc: typeof source === 'string' ? markdownToDoc(source) : source,
        readOnly: false,
        generation: gen,
        ...extra,
      }),
    destroy: () => {
      session.unmount();
      editor.destroy();
    },
  };
  return kit;
}

// the position inside the top-level block `index`, `offset` characters into its first text
export function insideBlock(editor: Editor, index: number, offset: number): number {
  let pos = 0;
  for (let i = 0; i < index; i++) pos += editor.state.doc.child(i).nodeSize;
  return pos + 1 + offset;
}

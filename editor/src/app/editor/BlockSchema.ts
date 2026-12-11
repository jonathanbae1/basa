import type { AnyExtension } from '@tiptap/core';
import { Extension } from '@tiptap/core';
import { Fragment, Slice, type Node as ProseMirrorNode } from '@tiptap/pm/model';
import { Plugin } from '@tiptap/pm/state';

const blockTypes = [
  'paragraph', 'heading', 'blockquote', 'bulletList', 'orderedList', 'listItem',
  'taskList', 'taskItem', 'codeBlock', 'horizontalRule', 'image', 'fileAttachment',
  'rawBlock', 'callout', 'columns', 'column', 'tableOfContents', 'table',
  'tableRow', 'tableHeader', 'tableCell', 'details', 'detailsSummary', 'detailsContent',
  'blockMath', 'htmlEmbed', 'button', 'figure', 'figcaption',
];

function clearPastedIds(fragment: Fragment): Fragment {
  const children: ProseMirrorNode[] = [];
  fragment.forEach((node) => {
    const content = node.isLeaf ? node.content : clearPastedIds(node.content);
    const copy = node.copy(content);
    children.push(node.isBlock && node.attrs.blockId != null
      ? node.type.create({ ...node.attrs, blockId: null }, content, node.marks)
      : copy);
  });
  return Fragment.fromArray(children);
}

export const BlockIds = Extension.create({
  name: 'blockIds',
  addGlobalAttributes() {
    return [{
      types: blockTypes,
      attributes: {
        blockId: {
          default: null,
          keepOnSplit: false,
          parseHTML: (element) => element.getAttribute('data-block-id'),
          renderHTML: (attrs) => (attrs.blockId ? { 'data-block-id': attrs.blockId } : {}),
        },
      },
    }];
  },
  addProseMirrorPlugins() {
    return [new Plugin({
      props: {
        transformPasted(slice) {
          return new Slice(clearPastedIds(slice.content), slice.openStart, slice.openEnd);
        },
      },
      appendTransaction(transactions, _oldState, state) {
        if (!transactions.some((transaction) => transaction.docChanged)) return null;
        const seen = new Set<string>();
        const tr = state.tr;
        state.doc.descendants((node, pos) => {
          const id = node.isBlock ? node.attrs.blockId : null;
          if (id == null) return;
          if (seen.has(id)) tr.setNodeMarkup(pos, undefined, { ...node.attrs, blockId: null });
          else seen.add(id);
        });
        return tr.docChanged ? tr : null;
      },
    })];
  },
});

export const blockSchema: AnyExtension[] = [Extension.create({
  name: 'e2BlockAttributes',
  addGlobalAttributes() {
    return [
      {
        types: ['doc'],
        attributes: { definitions: { default: null, rendered: false } },
      },
      {
        types: ['image'],
        attributes: {
          title: { default: null },
          ref: {
            default: null,
            parseHTML: (element) => element.getAttribute('data-ref'),
            renderHTML: (attrs) => attrs.ref == null ? {} : { 'data-ref': attrs.ref },
          },
          shortcut: {
            default: null,
            parseHTML: (element) => element.hasAttribute('data-shortcut') ? element.getAttribute('data-shortcut') === 'true' : null,
            renderHTML: (attrs) => attrs.shortcut == null ? {} : { 'data-shortcut': String(attrs.shortcut) },
          },
        },
      },
      {
        types: ['table'],
        attributes: {
          align: {
            default: null,
            parseHTML: (element) => {
              const value = element.getAttribute('data-align');
              return value == null ? null : JSON.parse(value);
            },
            renderHTML: (attrs) => attrs.align == null ? {} : { 'data-align': JSON.stringify(attrs.align) },
          },
        },
      },
      {
        // a checklist is a taskList with `checklist: true` (FORMAT TASK-7); no attribute means a to-do list
        types: ['taskList'],
        attributes: {
          checklist: {
            default: null,
            parseHTML: (element) => element.getAttribute('data-checklist') === 'true' ? true : null,
            renderHTML: (attrs) => attrs.checklist ? { 'data-checklist': 'true' } : {},
          },
        },
      },
      {
        types: ['taskItem'],
        attributes: {
          state: {
            default: null,
            parseHTML: (element) => element.getAttribute('data-state'),
            renderHTML: (attrs) => attrs.state == null ? {} : { 'data-state': attrs.state },
          },
        },
      },
    ];
  },
})];

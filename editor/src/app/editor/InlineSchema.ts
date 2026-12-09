import { Extension, Node } from '@tiptap/core';
import type { AnyExtension } from '@tiptap/core';

const HtmlInline = Node.create({
  name: 'htmlInline',
  group: 'inline',
  inline: true,
  atom: true,
  addAttributes() {
    return {
      html: {
        default: null,
        parseHTML: (element: HTMLElement) => element.getAttribute('data-html'),
        renderHTML: (attributes: Record<string, unknown>) =>
          attributes.html == null ? {} : { 'data-html': attributes.html },
      },
    };
  },
  parseHTML() {
    return [{ tag: 'span[data-e2-html-inline]' }];
  },
  renderHTML({ node, HTMLAttributes }) {
    return ['span', { ...HTMLAttributes, 'data-e2-html-inline': '', class: 'html-inline', style: 'font-family: monospace; opacity: 0.7' }, node.attrs.html ?? ''];
  },
});

const FootnoteRef = Node.create({
  name: 'footnoteRef',
  group: 'inline',
  inline: true,
  atom: true,
  addAttributes() {
    return {
      label: {
        default: null,
        parseHTML: (element: HTMLElement) => element.getAttribute('data-label'),
        renderHTML: (attributes: Record<string, unknown>) =>
          attributes.label == null ? {} : { 'data-label': attributes.label },
      },
    };
  },
  parseHTML() {
    return [{ tag: 'sup[data-e2-footnote-ref]' }];
  },
  renderHTML({ node, HTMLAttributes }) {
    return ['sup', { ...HTMLAttributes, 'data-e2-footnote-ref': '' }, node.attrs.label ?? ''];
  },
});

const LinkAttributes = Extension.create({
  name: 'e2LinkAttributes',
  addGlobalAttributes() {
    return [{
      types: ['link'],
      attributes: {
        title: { default: null },
        ref: {
          default: null,
          parseHTML: (element: HTMLElement) => element.getAttribute('data-ref'),
          renderHTML: (attributes: Record<string, unknown>) =>
            attributes.ref == null ? {} : { 'data-ref': attributes.ref },
        },
        shortcut: {
          default: null,
          parseHTML: (element: HTMLElement) => {
            const value = element.getAttribute('data-shortcut');
            return value === null ? null : value === 'true';
          },
          renderHTML: (attributes: Record<string, unknown>) =>
            attributes.shortcut == null ? {} : { 'data-shortcut': String(attributes.shortcut) },
        },
      },
    }];
  },
});

export const inlineSchema: AnyExtension[] = [HtmlInline, FootnoteRef, LinkAttributes];

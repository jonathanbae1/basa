import { Extension, Mark, Node, markInputRule, mergeAttributes, textblockTypeInputRule, type Editor, type NodeViewRenderer } from '@tiptap/core';
import type { Node as PmNode } from '@tiptap/pm/model';
import { NodeSelection, Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import type { KatexOptions } from 'katex';
import { CODE_LANGUAGES } from 'virtual:basa-code-languages';
import { resolveMediaPath, tagColor, vaultFileUrl } from '../../core/loader';
import type { ColorName } from '../../core/model';
import { currentPagePath } from '../../host/workspace';
import { getPreferences, resolvedTheme, setPreferences } from '../../host/preferences';
import { openDialog } from '../../host/ui';
import { audioPlayer, type AudioPlayer } from './AudioPlayer';
import { emojiElement } from '../components/Emoji';
import { t, type TranslationKey } from '../i18n';
import { HighlightedCodeBlock, loadGrammars } from './codeHighlight';
import { drawNearViewport } from './nearViewport';
import { isRich, richLanguages, richView } from './rich/view';

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    highlight: { toggleHighlight: () => ReturnType; setHighlightColor: (color: ColorName | null) => ReturnType };
    textColor: { setTextColor: (color: ColorName | null) => ReturnType };
  }
}

function paletteAttribute(prefix: 'text' | 'bg') {
  return { default: null, parseHTML: (element: HTMLElement) => element.getAttribute('data-color'),
    renderHTML: ({ color }: { color?: string }) => color ? { 'data-color': color, class: `${prefix}-${color}` } : {} };
}

export const Highlight = Mark.create({
  name: 'highlight',
  addAttributes: () => ({ color: paletteAttribute('bg') }),
  parseHTML: () => [{ tag: 'mark' }],
  renderHTML: ({ HTMLAttributes }) => ['mark', HTMLAttributes, 0],
  addCommands() {
    return {
      toggleHighlight: () => ({ commands }) => commands.toggleMark(this.name),
      setHighlightColor: (color) => ({ commands }) => color === null
        ? commands.unsetMark(this.name) : commands.setMark(this.name, { color }),
    };
  },
  addInputRules() {
    return [markInputRule({ find: /(?:^|[^\p{L}\p{N}_=\\])==([^=\r\n]+)==$/u, type: this.type })];
  },
  addKeyboardShortcuts() {
    return {
      'Mod-Shift-h': () => {
        const previous = getPreferences().lastColor;
        if (this.editor.isActive(this.name)) return this.editor.commands.unsetMark(this.name);
        return this.editor.commands.setMark(this.name, { color: previous?.kind === 'bg' ? previous.color : null });
      },
    };
  },
});

export const TextColor = Mark.create({
  name: 'textColor',
  addAttributes: () => ({ color: paletteAttribute('text') }),
  parseHTML: () => [{ tag: 'span[data-color]' }],
  renderHTML: ({ HTMLAttributes }) => ['span', HTMLAttributes, 0],
  addCommands() {
    return { setTextColor: (color) => ({ commands }) => color === null
      ? commands.unsetMark(this.name) : commands.setMark(this.name, { color }) };
  },
});

export function audioSource(text: string): string | null {
  const { body } = new DOMParser().parseFromString(text, 'text/html');
  if (body.childElementCount !== 1 || body.firstElementChild?.localName !== 'audio') return null;
  for (const node of body.childNodes) if (node.nodeType === 3 && node.textContent?.trim()) return null;
  return body.firstElementChild.getAttribute('src');
}

export function audioUrl(src: string): string | null {
  const path = resolveMediaPath(src, currentPagePath(), 'any');
  return path === null ? null : vaultFileUrl(path);
}

function styled<K extends keyof HTMLElementTagNameMap>(tag: K, className: string): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  return element;
}

export const RawBlock = Node.create({
  name: 'rawBlock',
  group: 'block',
  atom: true,
  addAttributes() {
    return { text: { default: '', rendered: false, parseHTML: (element) => element.querySelector('pre')?.textContent
      ?? element.getAttribute('data-raw-block') ?? '' } };
  },
  parseHTML: () => [{ tag: 'div[data-raw-block]', preserveWhitespace: 'full' }],
  renderHTML: ({ node, HTMLAttributes }) => ['div', { ...HTMLAttributes, 'data-raw-block': '' }, ['pre', node.attrs.text]],
  addNodeView() {
    return ({ node: initial, editor, getPos }) => {
      let node = initial;
      const dom = document.createElement('div');
      dom.contentEditable = 'false';
      let literal: HTMLPreElement | undefined;
      let sound: AudioPlayer | undefined;
      function draw() {
        const source = audioSource(node.attrs.text);
        const url = source !== null ? audioUrl(source) : null;
        sound?.destroy();
        sound = undefined;
        if (url !== null) {
          dom.className = 'media-block media-audio';
          sound = audioPlayer();
          sound.audio.src = url;
          dom.replaceChildren(sound.dom);
          literal = undefined;
        } else {
          if (!literal) {
            const label = styled('span', 'raw-block-label');
            label.textContent = t('editor.keptAsWritten');
            literal = document.createElement('pre');
            dom.className = 'raw-block';
            dom.replaceChildren(label, literal);
          }
          literal.textContent = node.attrs.text;
        }
      }
      draw();
      let dead = false;
      dom.addEventListener('dblclick', (event) => {
        // two quick presses of play, or two seeks, are not a request to edit the source
        if (!editor.isEditable || (event.target as Element).closest('button, [role="slider"]')) return;
        openDialog({ kind: 'source', title: t('editor.editAsWritten'), value: node.attrs.text, language: 'markdown', onSave(text) {
          if (dead || editor.isDestroyed || !editor.isEditable) return;
          const pos = getPos();
          if (typeof pos === 'number') editor.view.dispatch(editor.state.tr.setNodeAttribute(pos, 'text', text));
        } });
      });
      return {
        dom,
        update(next) {
          if (next.type !== node.type) return false;
          const changed = next.attrs.text !== node.attrs.text;
          node = next;
          if (changed) draw();
          return true;
        },
        ignoreMutation: () => true,
        stopEvent: (event) => event.target instanceof Element && !!event.target.closest('.audio-player'),
        destroy() { dead = true; sound?.destroy(); },
      };
    };
  },
});

function isMath(node: PmNode | null): node is PmNode {
  return node !== null && (node.type.name === 'inlineMath' || node.type.name === 'blockMath');
}

function editMath(editor: Editor, node: PmNode, position: number, placeholder = false) {
  if (!editor.isEditable || editor.isDestroyed) return;
  const block = node.type.name === 'blockMath';
  const value: string = node.attrs.latex;
  function positionNow(): number | undefined {
    if (editor.isDestroyed || !editor.isEditable) return;
    const { doc } = editor.state;
    if (position <= doc.content.size && doc.nodeAt(position) === node) return position;
    let found: number | undefined;
    doc.descendants((child, pos) => {
      if (child === node) found = pos;
      return found === undefined;
    });
    return found;
  }
  openDialog({ kind: 'math', value, block,
    onSave(latex) {
      const pos = positionNow();
      if (pos !== undefined) editor.view.dispatch(editor.state.tr.setNodeAttribute(pos, 'latex', latex));
    },
    onCancel() {
      if (!placeholder) return;
      const pos = positionNow();
      if (pos !== undefined) editor.view.dispatch(editor.state.tr.deleteRange(pos, pos + node.nodeSize));
    },
  });
}

export function editMathNear(editor: Editor, around: number): void {
  if (editor.isDestroyed || !editor.isEditable) return;
  const { doc } = editor.state;
  if (around < 0 || around > doc.content.size) return;
  const $at = doc.resolve(around);
  const after = $at.nodeAfter;
  const before = $at.nodeBefore;
  if (isMath(after)) editMath(editor, after, around);
  else if (isMath(before)) editMath(editor, before, around - before.nodeSize);
}

// The mathematics views report a node and position, not their editor. Bind a
// trusted callback to the editor whose DOM actually received the click.
let clickedMathEditor: Editor | undefined;

export const MathViewTracker = Extension.create({
  name: 'mathViewTracker',
  addProseMirrorPlugins() {
    const editor = this.editor;
    return [new Plugin({
      view(view) {
        const capture = (event: MouseEvent) => {
          if (!view.editable || !(event.target instanceof Element) || !event.target.closest('.tiptap-mathematics-render')) return;
          clickedMathEditor = editor;
          queueMicrotask(() => { if (clickedMathEditor === editor) clickedMathEditor = undefined; });
        };
        view.dom.addEventListener('click', capture, true);
        return { destroy() {
          view.dom.removeEventListener('click', capture, true);
          if (clickedMathEditor === editor) clickedMathEditor = undefined;
        } };
      },
    })];
  },
});

function clickMath(node: PmNode, pos: number) {
  const editor = clickedMathEditor;
  clickedMathEditor = undefined;
  if (editor) editMath(editor, node, pos);
}

type Katex = { render(latex: string, element: HTMLElement, options?: KatexOptions): void };
let katex: Katex | undefined;
let katexLoading: Promise<void> | undefined;

// KaTeX and its stylesheet are about 270 KB, so they load when the first formula is shown. Nothing imports `katex`
// statically, which is why the two math nodes are defined here and not taken from @tiptap/extension-mathematics.
export function loadKatex(): Promise<void> {
  katexLoading ??= Promise.all([import('katex'), import('katex/dist/katex.min.css')]).then(([module]) => { katex = module.default; });
  return katexLoading;
}

type MathOptions = { onClick?: (node: PmNode, pos: number) => void; katexOptions?: KatexOptions };

// The node view of the math nodes, which draws the formula once KaTeX is there: until then the element
// holds the LaTeX source.
function mathView(extension: { editor: Editor; options: MathOptions }, block: boolean): NodeViewRenderer {
  const { editor, options } = extension;
  return ({ node, getPos }) => {
    const wrapper = document.createElement(block ? 'div' : 'span');
    const target = block ? document.createElement('div') : wrapper;
    wrapper.className = 'tiptap-mathematics-render';
    if (editor.isEditable) wrapper.classList.add('tiptap-mathematics-render--editable');
    const kind = block ? 'block' : 'inline';
    wrapper.dataset.type = `${kind}-math`;
    wrapper.setAttribute('data-latex', node.attrs.latex);
    if (block) { target.className = 'block-math-inner'; wrapper.append(target); }
    let dead = false;
    function draw() {
      if (dead) return;
      try {
        katex!.render(node.attrs.latex, target, options.katexOptions);
        wrapper.classList.remove(`${kind}-math-error`);
      } catch {
        wrapper.textContent = node.attrs.latex;
        wrapper.classList.add(`${kind}-math-error`);
      }
    }
    const click = (event: Event) => {
      event.preventDefault();
      event.stopPropagation();
      const pos = getPos();
      if (pos != null) options.onClick?.(node, pos);
    };
    if (options.onClick) wrapper.addEventListener('click', click);
    // until it draws, the element holds the LaTeX source; a formula far below the fold draws when it comes near
    target.textContent = node.attrs.latex;
    const cancel = drawNearViewport(wrapper, () => {
      if (katex) draw();
      else void loadKatex().then(draw);
    });
    return { dom: wrapper, destroy() { dead = true; cancel(); wrapper.removeEventListener('click', click); } };
  };
}

function mathNode(block: boolean) {
  const kind = block ? 'block' : 'inline';
  return Node.create<MathOptions>({
    name: block ? 'blockMath' : 'inlineMath',
    group: block ? 'block' : 'inline',
    inline: !block,
    atom: true,
    addOptions: () => ({}),
    addAttributes() {
      return { latex: {
        default: '',
        parseHTML: (element) => element.getAttribute('data-latex'),
        renderHTML: (attributes) => ({ 'data-latex': attributes.latex }),
      } };
    },
    parseHTML() { return [{ tag: `${block ? 'div' : 'span'}[data-type="${kind}-math"]` }]; },
    renderHTML({ HTMLAttributes }) { return [block ? 'div' : 'span', mergeAttributes(HTMLAttributes, { 'data-type': `${kind}-math` })]; },
    addNodeView() { return mathView(this, block); },
  });
}

export function mathExtensions() {
  const katexOptions = { throwOnError: false, strict: false, output: 'html' as const };
  const inline = mathNode(false).configure({ katexOptions, onClick: clickMath });
  const block = mathNode(true).configure({ katexOptions: { ...katexOptions, displayMode: true }, onClick: clickMath });
  return [inline, block, Extension.create({
    name: 'inlineMathDollar',
    addProseMirrorPlugins() {
      const editor = this.editor;
      return [new Plugin({ props: {
        handleTextInput(view, from, to, text) {
          if (!view.editable || text !== '$' || from !== to) return false;
          const { doc, schema, tr } = view.state;
          const at = doc.resolve(from);
          if (!at.parent.isTextblock || at.parent.type.spec.code || at.marks().some((mark) => mark.type.spec.code)) return false;
          const before = at.nodeBefore?.text ?? '';
          if (before.endsWith('$') && !before.endsWith('\\$')) {
            const block = at.depth > 0 && at.parent.type.name === 'paragraph' && at.parent.content.size === 1;
            const math = (block ? schema.nodes.blockMath : schema.nodes.inlineMath)!.create({ latex: '' });
            const pos = block ? at.before() : from - 1;
            tr.replaceWith(pos, block ? at.after() : from, math);
            if (block) tr.setSelection(NodeSelection.create(tr.doc, pos));
            view.dispatch(tr.scrollIntoView());
            const inserted = view.state.doc.nodeAt(pos);
            if (isMath(inserted)) editMath(editor, inserted, pos, true);
            return true;
          }
          const match = /(?:^|[^\p{L}\p{N}_$\\])\$([^$\r\n]+)$/u.exec(before);
          if (!match || !match[1]?.trim()) return false;
          const pos = from - match[1].length - 1;
          const math = schema.nodes.inlineMath!.create({ latex: match[1] });
          view.dispatch(tr.replaceWith(pos, from, math).scrollIntoView());
          return true;
        },
      } })];
    },
  })];
}

const languages = ['', ...new Set([...CODE_LANGUAGES, 'mermaid', ...richLanguages].sort())];
let nextDiagram = 0;

export const CodeBlock = HighlightedCodeBlock.extend({
  renderHTML({ node, HTMLAttributes }) {
    const language = node.attrs.language;
    return ['pre', { ...HTMLAttributes, spellcheck: 'false' }, ['code', language ? { class: `language-${language}` } : {}, 0]];
  },
  addInputRules() {
    return [textblockTypeInputRule({ find: /^(?:```|~~~)([\w-]*) $/, type: this.type,
      getAttributes: (match) => ({ language: match[1] || null }) })];
  },
  addCommands() {
    return {
      setCodeBlock: (attrs) => ({ commands }) => commands.setNode(this.name, { language: getPreferences().codeLanguage || null, ...attrs }),
      toggleCodeBlock: (attrs) => ({ commands }) => commands.toggleNode(this.name, 'paragraph', { language: getPreferences().codeLanguage || null, ...attrs }),
    };
  },
  addNodeView() {
    return ({ node: initial, editor, getPos }) => {
      let node = initial;
      if (isRich(node)) return richView(node, editor, getPos);
      const dom = styled('div', 'code-block');
      const select = styled('select', 'code-language');
      select.contentEditable = 'false';
      select.setAttribute('aria-label', t('editor.codeLanguage'));
      const toggle = styled('button', 'code-toggle');
      toggle.type = 'button';
      toggle.contentEditable = 'false';
      const split = styled('div', 'code-split');
      const pre = document.createElement('pre');
      pre.spellcheck = false;
      const code = document.createElement('code');
      const diagram = styled('div', 'mermaid-diagram');
      diagram.contentEditable = 'false';
      pre.append(code);
      split.append(pre, diagram);
      dom.append(select, toggle, split);
      for (const value of languages) {
        const option = document.createElement('option');
        option.value = value;
        option.textContent = value === '' ? t('editor.plainText') : value === 'mermaid' ? 'Mermaid' : value;
        select.append(option);
      }
      let unknown: HTMLOptionElement | undefined;
      let showCode = false;
      let last: { text: string; theme: string } | undefined;
      let version = 0;
      let dead = false;
      function mode() {
        const active = node.attrs.language === 'mermaid';
        dom.classList.toggle('is-mermaid', active);
        dom.classList.toggle('hide-code', active && !showCode);
        toggle.hidden = !active;
        diagram.hidden = !active;
        toggle.textContent = t(showCode ? 'editor.hideCode' : 'editor.editDiagram');
        toggle.setAttribute('aria-pressed', String(showCode));
      }
      function render() {
        if (node.attrs.language !== 'mermaid') { version++; last = undefined; return; }
        const text = node.textContent;
        const root = document.documentElement;
        const theme = root.dataset.theme === 'dark' || root.dataset.theme === 'light' ? root.dataset.theme : resolvedTheme(getPreferences().theme);
        if (last?.text === text && last.theme === theme) return;
        last = { text, theme };
        const request = ++version;
        diagram.classList.remove('is-error');
        diagram.replaceChildren();
        if (!text.trim()) return;
        void import('mermaid').then(async ({ default: mermaid }) => {
          if (dead || request !== version) return;
          mermaid.initialize({ startOnLoad: false, securityLevel: 'strict', suppressErrorRendering: true,
            theme: 'base', themeVariables: theme === 'dark' ? {
              darkMode: true, background: '#191919', primaryColor: '#2c2b38', primaryTextColor: '#eee', lineColor: '#aaa',
            } : { primaryColor: '#efecff', primaryTextColor: '#2e2925', lineColor: '#756c62' } });
          const result = await mermaid.render(`basa-diagram-${++nextDiagram}`, text);
          if (!dead && request === version) diagram.innerHTML = result.svg;
        }).catch((error: unknown) => {
          if (dead || request !== version) return;
          diagram.classList.add('is-error');
          let detail: string;
          if (error instanceof Error) {
            const lineBreak = error.message.indexOf('\n');
            detail = lineBreak === -1 ? error.message : error.message.slice(0, lineBreak);
          } else {
            detail = t('topBar.unknownError');
          }
          diagram.textContent = t('editor.diagramMistake', { error: detail });
        });
      }
      function draw() {
        const language: string = node.attrs.language ?? '';
        code.className = language ? `language-${language}` : '';
        unknown?.remove();
        unknown = undefined;
        if (language && !languages.includes(language)) {
          unknown = document.createElement('option');
          unknown.value = language;
          unknown.textContent = language;
          select.append(unknown);
        }
        select.value = language;
        select.disabled = !editor.isEditable;
        mode();
        render();
      }
      select.addEventListener('change', () => {
        if (!editor.isEditable || editor.isDestroyed) return;
        const pos = getPos();
        if (typeof pos !== 'number') return;
        const language = select.value;
        if (!richLanguages.includes(language)) setPreferences({ codeLanguage: language });
        editor.view.dispatch(editor.state.tr.setNodeAttribute(pos, 'language', language || null));
      });
      toggle.addEventListener('click', () => { showCode = !showCode; mode(); });
      const themeObserver = new MutationObserver(render);
      themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme', 'class', 'style'] });
      draw();
      void loadGrammars();
      return {
        dom, contentDOM: code,
        update(next) {
          if (next.type !== node.type) return false;
          if (isRich(next)) return false;
          if (node.attrs.language !== next.attrs.language) showCode = false;
          node = next;
          draw();
          return true;
        },
        ignoreMutation: (mutation) => mutation.type !== 'selection' && !code.contains(mutation.target),
        stopEvent: (event) => event.target === select || event.target === toggle,
        destroy() { dead = true; themeObserver.disconnect(); },
      };
    };
  },
});

const tones: Record<string, { label: TranslationKey; icon: string }> = {
  note: { label: 'editor.note', icon: '📝' }, tip: { label: 'editor.tip', icon: '💡' },
  warning: { label: 'editor.warning', icon: '⚠️' }, danger: { label: 'editor.danger', icon: '🚨' },
};
const kindIcons: Record<string, string> = {
  abstract: '📋', summary: '📋', tldr: '📋', info: 'ℹ️', todo: '☑️', tip: '💡', hint: '💡', important: '❗',
  success: '✅', check: '✅', done: '✅', question: '❓', help: '❓', faq: '❓', warning: '⚠️', caution: '⚠️',
  attention: '⚠️', failure: '❌', fail: '❌', missing: '❌', danger: '🚨', error: '🚨', bug: '🐞', example: '📖',
  quote: '💬', cite: '💬', note: '📝',
};

export function calloutNodeView(): NodeViewRenderer {
  return ({ node: initial, editor, getPos }) => {
    let node = initial;
    let dead = false;
    if (isRich(node)) return richView(node, editor, getPos);
    const dom = styled('div', 'callout');
    const icon = styled('button', 'callout-icon');
    const fold = styled('button', 'callout-fold');
    icon.type = fold.type = 'button';
    const main = styled('div', 'callout-main');
    const header = styled('div', 'callout-header');
    const title = styled('input', 'callout-title');
    title.placeholder = t('editor.addATitle');
    title.setAttribute('aria-label', t('editor.calloutTitle'));
    const body = styled('div', 'callout-body');
    header.contentEditable = icon.contentEditable = 'false';
    header.append(title, fold);
    main.append(header, body);
    dom.append(icon, main);
    let currentIcon: string | null | undefined;
    function draw(updateTitle: boolean) {
      const { tone, kind, title: value, fold: state, icon: override } = node.attrs;
      const presentation = tones[tone] ?? tones.note!;
      const nextIcon = override === 'none' ? null : override || kindIcons[kind] || presentation.icon;
      if (currentIcon !== nextIcon) {
        currentIcon = nextIcon;
        if (nextIcon) icon.replaceChildren(emojiElement(nextIcon));
        else icon.replaceChildren();
      }
      dom.dataset.tone = tone || 'note';
      dom.classList.toggle('no-icon', !currentIcon);
      dom.classList.toggle('is-folded', state === '-');
      const name = t(presentation.label);
      icon.title = editor.isEditable ? `${name}, ${t('editor.changeIcon')}` : name;
      icon.setAttribute('aria-label', icon.title);
      title.readOnly = !editor.isEditable;
      if (updateTitle) title.value = value ?? '';
      header.hidden = !value && !state;
      fold.hidden = !state;
      fold.setAttribute('aria-expanded', String(state === '+'));
      const label = t(state === '-' ? 'common.expand' : 'common.collapse');
      fold.title = label;
      fold.setAttribute('aria-label', label);
      fold.textContent = state === '-' ? '▸' : '▾';
    }
    function change(attribute: 'icon' | 'title' | 'fold', value: string | null) {
      if (dead || editor.isDestroyed || (attribute !== 'fold' && !editor.isEditable)) return;
      const pos = getPos();
      if (typeof pos === 'number' && value !== node.attrs[attribute]) editor.view.dispatch(editor.state.tr.setNodeAttribute(pos, attribute, value));
    }
    icon.addEventListener('click', () => {
      if (!editor.isEditable) return;
      openDialog({ kind: 'emoji', title: t('editor.calloutIcon'), current: currentIcon ?? null, onPick: (value) => change('icon', value) });
    });
    fold.addEventListener('click', () => { if (node.attrs.fold) change('fold', node.attrs.fold === '-' ? '+' : '-'); });
    title.addEventListener('change', () => { const value = title.value.trim(); title.value = value; change('title', value || null); });
    title.addEventListener('keydown', (event) => { if (event.key === 'Enter') title.blur(); });
    draw(true);
    return {
      dom, contentDOM: body,
      update(next) {
        if (next.type !== node.type) return false;
        if (isRich(next)) return false;
        const updateTitle = next.attrs.title !== node.attrs.title;
        const refresh = !next.sameMarkup(node) || title.readOnly === editor.isEditable;
        node = next;
        if (refresh) draw(updateTitle);
        return true;
      },
      stopEvent: (event) => event.target === icon || icon.contains(event.target as globalThis.Node) || header.contains(event.target as globalThis.Node),
      ignoreMutation: (mutation) => mutation.type !== 'selection' && !body.contains(mutation.target),
      destroy() { dead = true; },
    };
  };
}

function scanTags(doc: PmNode, from: number, to: number): Decoration[] {
  const decorations: Decoration[] = [];
  doc.nodesBetween(from, to, (node, pos) => {
    if (!node.isTextblock) return true;
    if (node.type.spec.code || !node.content.size) return false;
    const text = node.textBetween(0, node.content.size, '', '\ufffc');
    const matcher = /(?:^|[^\p{L}\p{M}\p{N}_#])#(\p{L}[\p{L}\p{M}\p{N}_/-]*)/gu;
    for (const match of text.matchAll(matcher)) {
      const tag = match[1]!;
      const start = match.index + match[0].length - tag.length - 1;
      const end = start + tag.length + 1;
      let excluded = false;
      node.nodesBetween(start, end, (child) => {
        if (child.marks.some(({ type }) => type.spec.code || type.name === 'link')) excluded = true;
      });
      if (!excluded) decorations.push(Decoration.inline(pos + 1 + start, pos + 1 + end, {
        nodeName: 'span', class: `tag-chip tag-${tagColor(tag)}`, 'data-tag': tag,
      }));
    }
    return false;
  });
  return decorations;
}

export function tagDecorations(doc: PmNode): DecorationSet {
  return DecorationSet.create(doc, scanTags(doc, 0, doc.content.size));
}

export function Tags(openTag: (tag: string) => void) {
  return Extension.create({
    name: 'tags',
    addProseMirrorPlugins() {
      const key = new PluginKey<DecorationSet>('tags');
      return [new Plugin<DecorationSet>({
        key,
        state: {
          init: (_config, state) => tagDecorations(state.doc),
          apply(tr, old, before) {
            if (!tr.docChanged) return old;
            const doc = tr.doc;
            const start = before.doc.content.findDiffStart(doc.content);
            if (start === null) return old;
            const end = before.doc.content.findDiffEnd(doc.content)?.b ?? start;
            const first = doc.resolve(Math.max(0, start - 1));
            const last = doc.resolve(Math.min(doc.content.size, Math.max(start, end) + 1));
            const from = first.parent.isTextblock ? first.start() : first.pos;
            const to = last.parent.isTextblock ? last.end() : last.pos;
            const mapped = old.map(tr.mapping, doc);
            const dirt = mapped.find(from, to);
            return mapped.remove(dirt).add(doc, scanTags(doc, from, to));
          },
        },
        props: {
          decorations: (state) => key.getState(state),
          handleClick(view, _pos, event) {
            if (view.editable && !event.ctrlKey && !event.metaKey) return false;
            const tag = event.target instanceof Element ? event.target.closest<HTMLElement>('.tag-chip')?.dataset.tag : undefined;
            if (!tag) return false;
            openTag(tag);
            return true;
          },
        },
      })];
    },
  });
}

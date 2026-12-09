import { FileText, LayoutTemplate } from 'lucide-react';
import { useEffect } from 'react';
import type { Editor } from '@tiptap/core';
import type { EditorBridge } from '../../bridge/bridge';
import { templateTarget, templateTitle } from '../../core/database';
import type { PageId, PageMeta } from '../../core/model';
import { getMirror } from '../../host/mirror';
import { toast } from '../../host/ui';
import { run, useWorkspace } from '../../host/workspace';
import { t } from '../i18n';
import { Emoji } from './Emoji';
import { ownIcon } from './ownIcon';

// the page starters the strip offers after the vault's own templates: the folder names of the starters of the app
export const STRIP_STARTERS = ['Meeting notes', 'Weekly planner', 'Project brief', 'Class notes'] as const;
// the vault's templates shown before "Browse templates…", which lists them all
const MAX_VAULT_TEMPLATES = 4;

// the templates of the vault that make a page, in the order of the Templates page: not the ones that make a row of a
// database, which a page does not take
export function vaultPageTemplates(pages: Record<PageId, PageMeta>): PageMeta[] {
  const root = Object.values(pages).find((page) => page.kind === 'templates' && !page.parentId && page.trashedAt === null);
  if (!root) return [];
  const state = getMirror();
  return Object.values(pages)
    .filter((page) => page.parentId === root.id && page.trashedAt === null && page.archivedAt === null && !templateTarget(state, page))
    .sort((a, b) => a.order - b.order);
}

// whether a page's document says nothing yet: no block, or only paragraphs with no content
export function isEmptyDoc(doc: unknown): boolean {
  const content = (doc as { content?: Array<{ type?: string; content?: unknown[] }> } | null)?.content;
  return !content?.length || content.every((block) => block.type === 'paragraph' && !block.content?.length);
}

// "Start with a template", under the title of a page that was just made and is still empty (Notion's new page). The
// choice fills this page: a template of the vault is a `page.applyTemplate` command; a starter of the app and the
// template picker are the host's, which holds the starters' files and the picker. Typing in the page hides the strip
// for good, as Return in the title does (the shell calls `onDismiss`)
export function TemplateStrip({
  page,
  editor,
  bridge,
  onDismiss,
}: {
  page: PageMeta;
  editor: Editor | null;
  bridge: EditorBridge;
  onDismiss: (id: PageId) => void;
}) {
  const templates = vaultPageTemplates(useWorkspace().pages).slice(0, MAX_VAULT_TEMPLATES);
  const transport = bridge.host.ctx.transport;

  useEffect(() => {
    if (!editor) return undefined;
    // a change that leaves the page empty (a blank line, a normalising transaction) is not typing
    const typed = () => {
      if (!editor.isEmpty) onDismiss(page.id);
    };
    editor.on('update', typed);
    return () => {
      editor.off('update', typed);
    };
  }, [editor, page.id, onDismiss]);

  const applyTemplate = (templateId: PageId) => {
    onDismiss(page.id);
    run({ type: 'page.applyTemplate', id: page.id, templateId, now: Date.now(), tzOffsetMinutes: -new Date().getTimezoneOffset() });
  };
  const applyStarter = (starter: string) => {
    onDismiss(page.id);
    transport.request({ type: 'applyStarter', pageId: page.id, starter }).then((reply) => {
      const failed = reply as { ok?: boolean; error?: string } | null;
      if (failed?.ok === false) toast(failed.error ?? t('templateStrip.failed'), { tone: 'error' });
    }).catch((error: unknown) => {
      toast(error instanceof Error ? error.message : t('templateStrip.failed'), { tone: 'error' });
    });
  };
  const browse = () => transport.post({ type: 'browseTemplates', pageId: page.id });

  return (
    <section className="template-strip" aria-label={t('templateStrip.aria')}>
      <div className="template-strip-label">{t('templateStrip.label')}</div>
      <div className="template-strip-choices">
        {templates.map((template) => (
          <button type="button" key={template.id} className="template-strip-choice" data-template-id={template.id}
            onClick={() => applyTemplate(template.id)}>
            {template.icon && ownIcon(template.icon) !== null ? <Emoji emoji={template.icon} /> : <FileText size={14} aria-hidden="true" />}
            <span>{templateTitle(template) ?? t('database.untitledTemplate')}</span>
          </button>
        ))}
        {STRIP_STARTERS.map((starter) => (
          <button type="button" key={starter} className="template-strip-choice" data-starter={starter}
            onClick={() => applyStarter(starter)}>
            <FileText size={14} aria-hidden="true" />
            <span>{starter}</span>
          </button>
        ))}
        <button type="button" className="template-strip-choice template-strip-browse" onClick={browse}>
          <LayoutTemplate size={14} aria-hidden="true" />
          <span>{t('templateStrip.browse')}</span>
        </button>
      </div>
    </section>
  );
}

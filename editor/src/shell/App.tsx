// The hosted page draws the title, properties and document editor. Navigation is native.
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { Editor } from '@tiptap/core';
import { PageEditor } from '../app/editor/PageEditor';
import { PageProperties } from '../app/components/PageProperties';
import { PageTitle } from '../app/components/PageTitle';
import { TemplateBanner } from '../app/components/TemplateBanner';
import { RepeatBar, isTemplatePage } from '../app/components/RepeatBar';
import { TemplateStrip, isEmptyDoc } from '../app/components/TemplateStrip';
import { templateTarget } from '../core/database';
import { TableOfContents } from '../app/components/TableOfContents';
import { LinkedFrom } from '../app/components/LinkedFrom';
import { UnlinkedMentions } from '../app/components/UnlinkedMentions';
import { CoverBanner } from '../app/components/Cover';
import { DatabaseDescription, DatabaseView } from '../app/components/database/DatabaseView';
import { usePreferences } from '../host/preferences';
import { stepProperties, useWorkspace } from '../host/workspace';
import { ownsUndo } from '../app/editor/commits';
import type { EditorBridge } from '../bridge/bridge';

export function App({ bridge }: { bridge: EditorBridge }) {
  const loaded = useSyncExternalStore(bridge.subscribe, bridge.snapshot);
  const preferences = usePreferences();
  const state = useWorkspace();
  const [addingProperty, setAddingProperty] = useState(false);
  const [touch] = useState(() => window.matchMedia('(pointer: coarse)').matches);
  // the editor of the loaded page, which the outline reads its headings from
  const [editor, setEditor] = useState<Editor | null>(null);
  const [filledPage, setFilledPage] = useState<string | null>(null);
  // the pages whose "Start with a template" was dismissed: typing in the page, Return in the title, or a choice
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(new Set());
  const dismiss = useCallback((id: string) => setDismissed((current) => (current.has(id) ? current : new Set(current).add(id))), []);
  const titleInput = useRef<HTMLTextAreaElement>(null);
  // the body hands the caret up: it goes to the end of the title, which keeps its text
  const focusTitle = () => {
    const input = titleInput.current;
    if (!input) return;
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
  };
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.key.toLowerCase() !== 'z') return;
      const direction = event.shiftKey ? 'redo' : 'undo';
      if (!ownsUndo(event.target, direction) && stepProperties(direction)) event.preventDefault();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);
  if (!loaded) return <div className="view" aria-busy="true" />;
  const meta = state.pages[loaded.pageId];
  // Use the database definition and page records supplied by the mirror.
  const parent = meta?.parentId ? state.pages[meta.parentId] : undefined;
  const rowOf = parent?.kind === 'database' && parent.database
    ? { id: parent.id, database: parent.database }
    : null;
  // a database's template has that database's properties, its values being those a row made from it starts with
  const templateOf = meta && !rowOf ? templateTarget(state, meta) : null;
  const database = rowOf ?? templateOf;
  const editable = !loaded.readOnly && !preferences.readingMode;
  // Notion's new page: the host marks a page it just made (`loaded.fresh`); while its body is empty and nothing was
  // typed, its templates are offered right under the title
  const liveEditor = filledPage === loaded.pageId ? editor : null;
  // the core fills only a page that says nothing yet (`is_blank_page`): no body, no icon, no cover, no tags, no properties,
  // no other frontmatter key. a page that has any of them would refuse every choice with `not_empty`, so it offers none
  const offersTemplates = !!meta && loaded.fresh === true && editable && meta.kind === 'page' && !database && !dismissed.has(meta.id)
    && !meta.icon && !meta.cover && meta.tags.length === 0 && Object.keys(meta.properties).length === 0
    && Object.keys(meta.extra).length === 0
    && (liveEditor ? liveEditor.isEmpty : isEmptyDoc(loaded.doc));
  return (
    <div className="view">
      <div className="page-scroll">
        {meta && <CoverBanner key={`cover-${meta.id}`} page={meta} editable={editable} />}
        <article className={`page font-${preferences.font} width-${preferences.width}${meta?.kind === 'database' ? ' page-database' : ''}`}>
          {meta && <PageTitle key={`title-${meta.id}`} page={meta} editable={editable} onEnter={bridge.focusStart} inputRef={titleInput}
            mobileTools={touch && editable && <UnlinkedMentions pageId={meta.id} bridge={bridge} />}
            onReturn={() => dismiss(meta.id)}
            canAddProperty={meta.kind === 'page' && !database && Object.keys(meta.extra).length === 0 && !addingProperty}
            onAddProperty={() => setAddingProperty(true)} />}
          {meta && offersTemplates && <TemplateStrip key={`strip-${meta.id}`} page={meta} editor={liveEditor} bridge={bridge} onDismiss={dismiss} />}
          {meta && templateOf && <TemplateBanner key={`template-${meta.id}`} database={templateOf} />}
          {meta && isTemplatePage(state, meta) && <RepeatBar key={`repeat-${meta.id}`} page={meta} editable={editable} />}
          {meta?.kind === 'database' && (
            <DatabaseDescription key={`description-${meta.id}`} dbId={meta.id} text={meta.database?.description ?? ''} editable={editable} />
          )}
          {meta && (
            <PageProperties
              page={meta}
              database={database}
              editable={editable}
              adding={addingProperty}
              onAdded={() => setAddingProperty(false)}
            />
          )}
          <PageEditor
            key={loaded.pageId}
            pageId={loaded.pageId}
            doc={loaded.doc}
            editable={editable}
            find={loaded.find ?? null}
            anchor={loaded.anchor ?? null}
            session={loaded.session}
            onExitTop={focusTitle}
            onFilled={(filled) => {
              bridge.filled(filled);
              setEditor(filled);
              setFilledPage(loaded.pageId);
            }}
          />
          {meta?.kind === 'database' && <DatabaseView key={`database-${meta.id}`} page={meta} editable={editable} />}
          {filledPage === loaded.pageId && <LinkedFrom key={`linked-${loaded.pageId}`} pageId={loaded.pageId} bridge={bridge} />}
          {!touch && filledPage === loaded.pageId && <UnlinkedMentions key={`mentions-${loaded.pageId}`} pageId={loaded.pageId} bridge={bridge} />}
        </article>
      </div>
      <TableOfContents editor={editor} width={preferences.width} />
    </div>
  );
}

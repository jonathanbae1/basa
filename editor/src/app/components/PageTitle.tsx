import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ReactNode, RefObject } from 'react';
import type { PageMeta } from '../../core/model';
import { getHost } from '../../host/EditorHost';
import { run } from '../../host/workspace';
import { registerBeforeFlush } from '../editor/commits';
import { t } from '../i18n';
import { Emoji } from './Emoji';
import { EmojiPicker } from './EmojiPicker';
import { ownIcon } from './ownIcon';
import { CoverPicker } from './Cover';
import { Popover } from './Popover';
import { ImageIcon, ListPlus, SlidersHorizontal, Smile } from 'lucide-react';

function onLastVisualLine(input: HTMLTextAreaElement): boolean {
  if (input.selectionStart === input.value.length) return true;
  const style = getComputedStyle(input);
  const mirror = document.createElement('div');
  for (const property of ['font', 'letter-spacing', 'word-spacing', 'text-transform', 'text-indent',
    'padding', 'border', 'box-sizing', 'overflow-wrap', 'word-break', 'tab-size']) {
    mirror.style.setProperty(property, style.getPropertyValue(property));
  }
  Object.assign(mirror.style, {
    position: 'fixed', visibility: 'hidden', whiteSpace: 'pre-wrap', width: `${input.offsetWidth}px`,
    overflow: 'hidden', top: '0', left: '0',
  });
  const caret = document.createElement('span');
  const end = document.createElement('span');
  mirror.append(document.createTextNode(input.value.slice(0, input.selectionStart)), caret,
    document.createTextNode(input.value.slice(input.selectionStart)), end);
  document.body.append(mirror);
  const lastLine = caret.getBoundingClientRect().top === end.getBoundingClientRect().top;
  mirror.remove();
  return lastLine;
}

// the title of the open page, above its properties: a single line. Every change of the field is
// reported to the host as a draft, so the sidebar row and the window title follow the typing. The rename
// itself rewrites the file and the links to it, so it is sent once: on enter, when the field loses
// focus, or when the page is left with a change still uncommitted. Enter then moves on to the body through
// onEnter; inputRef lets the body hand the caret back up (titleHandoff). onReturn is Return alone, which the arrow keys
// that also leave the field for the body are not.
export function PageTitle({
  page,
  editable,
  onEnter,
  onReturn,
  inputRef,
  canAddProperty = false,
  mobileTools,
  onAddProperty,
}: {
  page: PageMeta;
  editable: boolean;
  onEnter: () => void;
  onReturn?: () => void;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  canAddProperty?: boolean;
  mobileTools?: ReactNode;
  onAddProperty?: () => void;
}) {
  const [text, setText] = useState(page.title);
  const [iconAnchor, setIconAnchor] = useState<HTMLElement | null>(null);
  const [coverAnchor, setCoverAnchor] = useState<HTMLElement | null>(null);
  const iconTrigger = useRef<HTMLButtonElement>(null);
  const [toolsAnchor, setToolsAnchor] = useState<HTMLElement | null>(null);
  useLayoutEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    const resize = () => {
      input.style.height = '0px';
      input.style.height = `${input.scrollHeight}px`;
    };
    resize();
    return undefined;
  }, [inputRef, text]);
  useEffect(() => {
    const input = inputRef.current;
    if (!input) return;
    const resize = () => {
      input.style.height = '0px';
      input.style.height = `${input.scrollHeight}px`;
    };
    let width = input.offsetWidth;
    const observer = new ResizeObserver(() => {
      if (input.offsetWidth !== width) {
        width = input.offsetWidth;
        resize();
      }
    });
    observer.observe(input);
    window.addEventListener('resize', resize);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', resize);
    };
  }, [inputRef]);
  useEffect(() => {
    const open = (event: Event) => {
      if (editable && (event as CustomEvent<string>).detail === page.id && iconTrigger.current)
        setIconAnchor(iconTrigger.current);
    };
    window.addEventListener('basa:openIconPicker', open);
    return () => window.removeEventListener('basa:openIconPicker', open);
  }, [page.id, editable]);
  // the field as it is now, for the commit that runs when the component unmounts
  const latest = useRef(page.title);
  // the title last saved or shown by the mirror, so the blur that follows enter does not rename a second time
  const sent = useRef(page.title);
  useEffect(() => {
    latest.current = page.title;
    setText(page.title);
    sent.current = page.title;
    // the mirror's title is now the one shown, also when the core stored the rename in another form than typed
    getHost().titleDraft(page.id, page.title);
  }, [page.id, page.title]);

  // a change made here, which the host shows at once as the page's title
  const edit = (value: string) => {
    latest.current = value;
    setText(value);
    getHost().titleDraft(page.id, value);
  };

  const commit = () => {
    const title = latest.current.trim();
    if (title !== latest.current) edit(title);
    if (title === sent.current) return;
    sent.current = title;
    if (!run({ type: 'page.rename', id: page.id, title, now: Date.now() }).ok) {
      sent.current = page.title;
      edit(page.title);
    }
  };

  // leaving the page with the field changed commits it, as a blur would; the field may be gone before one fires.
  // The host's flush (page switch, window close, quit) runs every registered commit first, so the rename is
  // posted before the flush answers and the leave waits for it like any other command batch; quitting runs no
  // React cleanup, so the unmount alone would lose it
  const leaving = useRef(() => {});
  useEffect(() => {
    leaving.current = () => {
      if (editable) commit();
    };
  });
  useEffect(() => {
    const unregister = registerBeforeFlush(() => leaving.current());
    return () => {
      unregister();
      leaving.current();
    };
  }, []);

  // the icon the page chose; the document emoji of an imported page is shown as no icon (the file keeps it)
  const icon = ownIcon(page.icon);
  const actions = editable && (!icon || !page.cover || canAddProperty) && <div className="page-header-actions">
    {!icon && <button ref={mobileTools ? undefined : iconTrigger} type="button" className="add-icon" onClick={(event) => {
      setIconAnchor(toolsAnchor ?? event.currentTarget);
      setToolsAnchor(null);
    }}><Smile size={14} /> {t('page.addIcon')}</button>}
    {!page.cover && <button type="button" className="add-icon" onClick={(event) => {
      setCoverAnchor(toolsAnchor ?? event.currentTarget);
      setToolsAnchor(null);
    }}><ImageIcon size={14} /> {t('page.addCover')}</button>}
    {canAddProperty && <button type="button" className="add-icon" onClick={() => {
      setToolsAnchor(null);
      onAddProperty?.();
    }}><ListPlus size={14} /> {t('page.addPropertyShort')}</button>}
  </div>;
  return (
    <>
      {icon && (
        <div className="page-icon-row">
          <button ref={iconTrigger} type="button" className="page-icon" aria-label={t('editor.changeIcon')} disabled={!editable}
            onClick={(event) => setIconAnchor(event.currentTarget)}><Emoji emoji={icon} /></button>
        </div>
      )}
      {mobileTools ? <>
        <button ref={icon ? undefined : iconTrigger} type="button" className="icon-button page-tools-trigger"
          aria-label={t('slash.sections.more')} aria-expanded={!!toolsAnchor} aria-haspopup="dialog"
          onClick={(event) => setToolsAnchor(toolsAnchor ? null : event.currentTarget)}><SlidersHorizontal size={18} /></button>
        {toolsAnchor && <Popover anchor={toolsAnchor} placement="bottom-end" className="page-tools"
          label={t('slash.sections.more')} onClose={() => setToolsAnchor(null)}>
          {actions}
          {mobileTools}
        </Popover>}
      </> : actions}
      {iconAnchor && editable && <EmojiPicker anchor={iconAnchor} current={page.icon}
        onClose={() => setIconAnchor(null)} onPick={(icon) => run({ type: 'page.setIcon', id: page.id, icon, now: Date.now() })} />}
      {coverAnchor && editable && <CoverPicker page={page} anchor={coverAnchor} onClose={() => setCoverAnchor(null)} />}
      <h1 className="page-title-heading">
        <textarea
          ref={inputRef}
          rows={1}
          className="page-title"
          aria-label={t('page.titleAria')}
          placeholder={t('page.untitled')}
          value={text}
          readOnly={!editable}
          spellCheck={false}
          onChange={(event) => edit(event.target.value.replace(/[\r\n]+/g, ' '))}
          onBlur={() => {
            if (editable) commit();
          }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === 'Enter') {
              event.preventDefault();
              if (!editable || event.shiftKey) return;
              commit();
              onReturn?.();
              onEnter();
            } else if (!event.shiftKey && !event.altKey && !event.metaKey && !event.ctrlKey &&
              event.currentTarget.selectionStart === event.currentTarget.selectionEnd &&
              ((event.key === 'ArrowRight' && event.currentTarget.selectionEnd === text.length) ||
                (event.key === 'ArrowDown' && onLastVisualLine(event.currentTarget)))) {
              event.preventDefault();
              onEnter();
            }
          }}
        />
      </h1>
    </>
  );
}

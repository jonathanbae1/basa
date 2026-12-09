import type { Editor } from '@tiptap/core';
import { ArrowDown, ArrowUp, ChevronDown, ChevronRight, Regex, X } from 'lucide-react';
import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { toast } from '../../host/ui';
import { t } from '../i18n';
import { getFindState, replaceAll, replaceCurrent, setFindQuery, stepFind } from './Blocks';

interface FindProps {
  editor: Editor;
  seed: { text: string; n: number };
  onClose: () => void;
}

export function FindBar({ editor, seed, onClose }: FindProps) {
  const input = useRef<HTMLInputElement>(null);
  const replaceInput = useRef<HTMLInputElement>(null);
  const frame = useRef<number | null>(null);
  const [find, setFind] = useState(() => getFindState(editor.state));
  const [replaceOpen, setReplaceOpen] = useState(false);
  const [replacement, setReplacement] = useState('');

  const cancelScroll = useCallback(() => {
    if (frame.current === null) return;
    cancelAnimationFrame(frame.current);
    frame.current = null;
  }, []);

  const scheduleScroll = useCallback(() => {
    cancelScroll();
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      if (editor.isDestroyed) return;
      editor.view.dom.querySelector('.find-match.is-current')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
  }, [cancelScroll, editor]);

  useLayoutEffect(() => {
    const sync = () => setFind(getFindState(editor.state));
    editor.on('transaction', sync);
    editor.on('destroy', cancelScroll);
    return () => {
      cancelScroll();
      editor.off('transaction', sync);
      editor.off('destroy', cancelScroll);
      if (editor.isDestroyed) return;
      const view = editor.view;
      setFindQuery(view.state, view.dispatch, '', false);
    };
  }, [editor, cancelScroll]);

  const search = useCallback((query: string, regex?: boolean) => {
    if (editor.isDestroyed) return;
    const view = editor.view;
    setFindQuery(view.state, view.dispatch, query, regex);
    scheduleScroll();
  }, [editor, scheduleScroll]);

  useLayoutEffect(() => {
    search(seed.text);
    input.current?.focus();
    input.current?.select();
  }, [search, seed.n, seed.text]);

  function step(direction: 1 | -1) {
    const view = editor.view;
    stepFind(view.state, view.dispatch, direction);
    scheduleScroll();
  }

  function close() {
    cancelScroll();
    if (!editor.isDestroyed) editor.view.focus();
    onClose();
  }

  function replace(all: boolean) {
    const view = editor.view;
    const before = view.state.doc;
    if (!getFindState(view.state).matches.length) return;
    let count = 1;
    if (all) count = replaceAll(view.state, view.dispatch, replacement);
    else replaceCurrent(view.state, view.dispatch, replacement);
    if (!count || view.state.doc.eq(before)) return;
    scheduleScroll();
    toast(count === 1 ? t('toasts.replacedMatchesSingle') : t('toasts.replacedMatchesPlural', { count }), {
      action: { label: t('toasts.undo'), run: () => { if (!editor.isDestroyed) editor.commands.undo(); } },
    });
  }

  const count = find.matches.length;
  const Expand = replaceOpen ? ChevronDown : ChevronRight;
  return (
    <div className="find-bar popover" role="search" aria-label={t('editor.findAndReplace')} onKeyDown={(event) => {
      if (event.nativeEvent.isComposing) return;
      const escape = event.key === 'Escape';
      const field = event.target;
      if (!escape && (event.key !== 'Enter' || (field !== input.current && field !== replaceInput.current))) return;
      event.preventDefault();
      if (escape) {
        event.stopPropagation();
        close();
      } else if (field === replaceInput.current) {
        replace(false);
      } else step(event.shiftKey ? -1 : 1);
    }}>
      <div className="find-row">
        <button type="button" className="tool-button" aria-label={t('editor.replace')} title={t('editor.replace')}
          aria-expanded={replaceOpen} onClick={() => setReplaceOpen(!replaceOpen)}><Expand aria-hidden="true" /></button>
        <input className="find-input" aria-label={t('editor.findInPage')} placeholder={t('editor.findInPage')} ref={input}
          value={find.query} onChange={(event) => search(event.target.value)} />
        <span className="find-count" aria-live="polite">{count ? `${find.current + 1} of ${count}` : find.query ? t('editor.noResults') : ''}</span>
        <button type="button" className={`tool-button${find.regex ? ' is-active' : ''}`} aria-label={t('editor.useRegex')}
          title={t('editor.useRegex')} aria-pressed={find.regex} onClick={() => search(find.query, !find.regex)}><Regex aria-hidden="true" /></button>
        <button type="button" className="tool-button" aria-label={t('editor.previousMatch')} title={t('editor.previousMatch')}
          disabled={!count} onMouseDown={(event) => event.preventDefault()} onClick={() => step(-1)}><ArrowUp aria-hidden="true" /></button>
        <button type="button" className="tool-button" aria-label={t('editor.nextMatch')} title={t('editor.nextMatch')}
          disabled={!count} onMouseDown={(event) => event.preventDefault()} onClick={() => step(1)}><ArrowDown aria-hidden="true" /></button>
        <button type="button" className="tool-button" aria-label={t('editor.closeFind')} title={t('editor.closeFind')} onClick={close}><X aria-hidden="true" /></button>
      </div>
      {replaceOpen && <div className="find-row">
        <input className="find-input" aria-label={t('editor.replaceWith')} placeholder={t('editor.replaceWith')}
          ref={replaceInput} value={replacement} onChange={(event) => setReplacement(event.target.value)} />
        <button type="button" className="tool-button" disabled={!count} onClick={() => replace(false)}>{t('editor.replace')}</button>
        <button type="button" className="tool-button" disabled={!count} onClick={() => replace(true)}>{t('editor.replaceAll')}</button>
      </div>}
    </div>
  );
}

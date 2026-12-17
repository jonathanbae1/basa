import { ChevronRight, FileText } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { EditorBridge } from '../../bridge/bridge';
import type { UnlinkedMentionsReply } from '../../bridge/protocol';
import { t } from '../i18n';
import { Emoji } from './Emoji';
import { ownIcon } from './ownIcon';

type Mention = UnlinkedMentionsReply['items'][number];

// The pages that name this page without linking to it. Finding them reads every page of the vault, so the host is asked
// when the section is opened, and again after a link is made, never when the page is loaded.
export function UnlinkedMentions({ pageId, bridge }: { pageId: string; bridge: EditorBridge }) {
  const [open, setOpen] = useState(false);
  const [items, setItems] = useState<Mention[] | null>(null);
  const [busy, setBusy] = useState(false);
  const sequence = useRef(0);
  const active = useRef(true);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);

  const load = useCallback(() => {
    const request = ++sequence.current;
    const current = () => active.current && request === sequence.current && bridge.snapshot()?.pageId === pageId;
    return bridge.host.ctx.transport.request({ type: 'unlinkedMentions', pageId }).then((reply) => {
      if (current()) setItems((reply as UnlinkedMentionsReply).items);
    }).catch((error: unknown) => {
      if (current()) {
        setItems([]);
        bridge.host.log('error', `unlinkedMentions failed: ${error instanceof Error ? error.message : String(error)}`);
      }
    });
  }, [bridge, pageId]);

  const toggle = () => {
    if (!open) void load();
    setOpen(!open);
  };

  const link = async (mention: Mention) => {
    setBusy(true);
    // a refusal is toasted by the host layer; the list is read again either way, as the page may have changed
    await bridge.host.executeAcknowledged([{
      type: 'page.linkMention', pageId: mention.pageId, targetId: pageId,
      block: mention.block, from: mention.from, to: mention.to, text: mention.text, now: Date.now(),
    }]);
    await load();
    if (active.current) setBusy(false);
  };

  return <section className="linked-from unlinked-mentions" aria-label={t('linkedFrom.mentions')}>
    <h2>
      <button type="button" className="unlinked-mentions-toggle" aria-expanded={open} onClick={toggle}>
        <ChevronRight size={14} strokeWidth={1.75} className={open ? 'is-open' : undefined} />
        {t('linkedFrom.mentions')}
        {items !== null && items.length > 0 && <span className="unlinked-mentions-count">{items.length}</span>}
      </button>
    </h2>
    {open && items !== null && (items.length === 0
      ? <p className="unlinked-mentions-empty">{t('linkedFrom.noMentions')}</p>
      : items.map((item) => <div className="linked-from-row unlinked-mentions-row" key={item.pageId}>
        <button type="button" className="unlinked-mentions-open" onClick={() => bridge.host.openPage(item.pageId, null, null)}>
          <span className="linked-from-icon">{item.icon && ownIcon(item.icon) !== null ? <Emoji emoji={item.icon} /> : <FileText size={15} strokeWidth={1.75} />}</span>
          <span className="linked-from-title">{item.title}</span>
          <span className="linked-from-context">{item.snippet}</span>
        </button>
        <button type="button" className="unlinked-mentions-link" disabled={busy}
          aria-label={t('linkedFrom.linkAria', { title: item.title })} onClick={() => void link(item)}>{t('linkedFrom.link')}</button>
      </div>))}
  </section>;
}

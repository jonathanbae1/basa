import { FileText } from 'lucide-react';
import { useEffect, useState } from 'react';
import type { EditorBridge } from '../../bridge/bridge';
import type { BacklinksReply } from '../../bridge/protocol';
import { subscribeMirror } from '../../host/mirror';
import { t } from '../i18n';
import { Emoji } from './Emoji';
import { ownIcon } from './ownIcon';
import { UnlinkedMentions } from './UnlinkedMentions';

export function LinkedFrom({ pageId, bridge }: { pageId: string; bridge: EditorBridge }) {
  const [items, setItems] = useState<BacklinksReply['items']>([]);

  useEffect(() => {
    let sequence = 0;
    let active = true;
    const refresh = () => {
      const request = ++sequence;
      bridge.host.ctx.transport.request({ type: 'backlinks', pageId }).then((reply) => {
        if (active && request === sequence && bridge.snapshot()?.pageId === pageId)
          setItems((reply as BacklinksReply).items);
      }).catch((error: unknown) => {
        if (active && request === sequence && bridge.snapshot()?.pageId === pageId) {
          setItems([]);
          bridge.host.log('error', `backlinks failed: ${error instanceof Error ? error.message : String(error)}`);
        }
      });
    };
    refresh();
    const unsubscribe = subscribeMirror(refresh);
    window.addEventListener('focus', refresh);
    return () => { active = false; unsubscribe(); window.removeEventListener('focus', refresh); };
  }, [bridge, pageId]);

  return <>
    {items.length > 0 && <section className="linked-from" aria-label={t('linkedFrom.title')}>
      <h2>{t('linkedFrom.title')}</h2>
      {items.map((item) => <button type="button" className="linked-from-row" key={item.pageId}
        onClick={() => bridge.host.openPage(item.pageId, null, null)}>
        <span className="linked-from-icon">{item.icon && ownIcon(item.icon) !== null ? <Emoji emoji={item.icon} /> : <FileText size={15} strokeWidth={1.75} />}</span>
        <span className="linked-from-title">{item.title}</span>
        {item.contexts[0] && <span className="linked-from-context">{item.contexts[0]}</span>}
      </button>)}
    </section>}
    <UnlinkedMentions pageId={pageId} bridge={bridge} />
  </>;
}

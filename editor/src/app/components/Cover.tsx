import { useState } from 'react';
import type { PageMeta } from '../../core/model';
import { getHost } from '../../host/EditorHost';
import { toast } from '../../host/ui';
import { run } from '../../host/workspace';
import { t } from '../i18n';
import { Popover } from './Popover';

const GRADIENTS = Array.from({ length: 12 }, (_, index) => index + 1);

const setCover = (page: PageMeta, cover: string | null) => run({ type: 'page.setCover', id: page.id, cover, now: Date.now() });

// The choices for the banner above a page's title: a gradient, an image from the computer, or none.
export function CoverPicker({ page, anchor, onClose }: { page: PageMeta; anchor: HTMLElement; onClose: () => void }) {
  const choose = (cover: string | null) => {
    setCover(page, cover);
    onClose();
  };

  // the image goes to the vault through the host, which decides what it accepts
  const useImage = async () => {
    const [file] = await getHost().pickFiles('image/*', false);
    if (!file) return;
    const stored = await getHost().storeFiles([file]);
    if (!stored.ok) {
      toast(stored.error, { tone: 'error' });
      getHost().settlePickedFiles([file], 'failed');
    } else if (stored.value[0]) {
      choose(stored.value[0].id);
      getHost().settlePickedFiles([file], 'inserted');
    } else {
      getHost().settlePickedFiles([file], 'failed');
    }
  };

  return (
    <Popover anchor={anchor} onClose={onClose} label={t('cover.choose')} className="cover-picker">
      <div className="cover-grid">
        {GRADIENTS.map((n) => (
          <button
            key={n}
            type="button"
            className={page.cover === `gradient-${n}` ? `cover-choice cover-gradient-${n} is-active` : `cover-choice cover-gradient-${n}`}
            aria-label={t('cover.gradient', { n })}
            onClick={() => choose(`gradient-${n}`)}
          />
        ))}
      </div>
      <div className="popover-actions">
        <button type="button" className="button small" onClick={() => void useImage()}>
          {t('cover.useImage')}
        </button>
        {page.cover ? (
          <button type="button" className="button small" onClick={() => choose(null)}>
            {t('cover.remove')}
          </button>
        ) : null}
      </div>
    </Popover>
  );
}

// The banner above the title. A gradient is a class; anything else names an image in the vault.
export function CoverBanner({ page, editable }: { page: PageMeta; editable: boolean }) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const cover = page.cover;
  if (!cover) return null;

  const gradient = cover.startsWith('gradient-');
  const url = gradient || cover.trim() === '' ? null : getHost().fileUrl(cover);
  return (
    <div
      className={gradient ? `page-cover cover-${cover}` : 'page-cover cover-image'}
      style={typeof url === 'string' ? { backgroundImage: `url(${JSON.stringify(url)})` } : undefined}
    >
      {editable && (
        <>
          <button type="button" className="page-cover-tap" aria-label={t('cover.choose')} onClick={(e) => setAnchor(e.currentTarget)} />
          <div className="page-cover-actions">
            <button type="button" className="button small" onClick={(e) => setAnchor(e.currentTarget)}>
              {t('cover.change')}
            </button>
            <button type="button" className="button small" onClick={() => setCover(page, null)}>
              {t('cover.remove')}
            </button>
          </div>
          {anchor && <CoverPicker page={page} anchor={anchor} onClose={() => setAnchor(null)} />}
        </>
      )}
    </div>
  );
}

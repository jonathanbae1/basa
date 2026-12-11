import { createTransport } from '../../bridge/bridge';
import { t } from '../i18n';

const YOUTUBE =
  /^https?:\/\/(?:www\.|m\.)?(?:youtube\.com\/(?:watch\?(?:[^#]*&)?v=|embed\/|shorts\/|live\/)|youtu\.be\/)([\w-]{11})(?=$|[?&#/])/i;

export function youtubeId(src: string): string | null {
  return YOUTUBE.exec(src)?.[1] ?? null;
}

let nextEmbedId = 0;

export function youtubeEmbed(dom: HTMLElement, id: string): HTMLElement {
  dom.className = 'image-block media-block media-youtube';
  dom.replaceChildren();
  // the video's own frame stands in for the player until it is played: the thumbnail fills the block and the
  // label and the two buttons sit on a bar under it. Offline the bar stays on the plain block.
  const box = document.createElement('div');
  box.className = 'youtube-card';
  const thumbnail = document.createElement('img');
  thumbnail.className = 'youtube-thumbnail';
  thumbnail.alt = '';
  thumbnail.draggable = false;
  thumbnail.decoding = 'async';
  thumbnail.src = `https://i.ytimg.com/vi/${id}/hqdefault.jpg`;
  thumbnail.addEventListener('error', () => thumbnail.remove());
  const bar = document.createElement('div');
  bar.className = 'youtube-bar';
  const label = document.createElement('span');
  label.textContent = t('editor.videoFrom', { host: 'YouTube' });
  const play = document.createElement('button');
  play.type = 'button';
  play.className = 'button small';
  play.textContent = t('editor.playVideo');
  const open = document.createElement('button');
  open.type = 'button';
  open.className = 'button small';
  open.textContent = t('editor.openInBrowser');
  const transport = createTransport();
  const embedId = `youtube-${++nextEmbedId}`;
  const href = `https://www.youtube.com/watch?v=${id}`;
  open.addEventListener('click', (event) => {
    event.preventDefault();
    transport.post({ type: 'openLink', href });
  });
  let playing = false;
  let frame = 0;
  const post = (rect: { x: number; y: number; width: number; height: number } | null) =>
    transport.post({ type: 'embedFrame', embedId, kind: 'youtube', videoId: id, rect, playing: rect !== null });
  const stop = () => {
    if (!playing) return;
    playing = false;
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    window.removeEventListener('scroll', schedule, true);
    window.removeEventListener('resize', schedule);
    resize.disconnect();
    mutations.disconnect();
    post(null);
  };
  const update = () => {
    frame = 0;
    const bounds = dom.getBoundingClientRect();
    if (!dom.isConnected || bounds.width <= 0 || bounds.height <= 0 || bounds.bottom <= 0 || bounds.right <= 0 || bounds.top >= window.innerHeight || bounds.left >= window.innerWidth) {
      stop();
      return;
    }
    post({ x: bounds.x, y: bounds.y, width: bounds.width, height: bounds.height });
  };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(update);
  };
  const resize = new ResizeObserver(schedule);
  const mutations = new MutationObserver(() => { if (!dom.isConnected) stop(); });
  play.addEventListener('click', (event) => {
    event.preventDefault();
    if (playing) return;
    playing = true;
    resize.observe(dom);
    mutations.observe(document, { childList: true, subtree: true });
    window.addEventListener('scroll', schedule, true);
    window.addEventListener('resize', schedule);
    update();
  });
  bar.append(label, play, open);
  box.append(thumbnail, bar);
  dom.append(box);
  return dom;
}

// The controls of an audio player: play or pause, the waveform that is also the seek bar, and the elapsed and total
// time. They only show and drive the <audio> element; the document never changes. The canvas is drawn when the sound
// plays or seeks, the player changes size or the theme changes, and at no other time.
import { onThemeChange } from '../charts/theme';
import { t } from '../i18n';
import { CELL, loadWave, peaksToCells, ROWS, SHAPES, type Peaks } from './audioWave';
import './audioControls.css';

const HEIGHT = (2 * ROWS + 1) * CELL;
const PLAY = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M5 3l8 5-8 5z"/></svg>';
const PAUSE = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 3h3v10H4zM9 3h3v10H9z"/></svg>';

function clock(seconds: number): string {
  if (!Number.isFinite(seconds)) return '-:--';
  const whole = Math.floor(seconds);
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  const rest = String(whole % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${rest}` : `${minutes}:${rest}`;
}

/** Adds the controls of `audio` to `dom`; returns what stops the sound and lets go of the page. */
export function mountAudioControls(dom: HTMLElement, audio: HTMLAudioElement): () => void {
  const toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'audio-toggle';
  const seek = document.createElement('div');
  seek.className = 'audio-seek';
  seek.tabIndex = 0;
  seek.setAttribute('role', 'slider');
  seek.setAttribute('aria-label', t('editor.audioPosition'));
  seek.setAttribute('aria-valuemin', '0');
  const canvas = document.createElement('canvas');
  seek.append(canvas);
  const time = document.createElement('span');
  time.className = 'audio-time';
  dom.append(toggle, seek, time);

  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let peaks: Peaks | null = null;
  // the source whose waveform has been asked for
  let asked: string | undefined;
  let columns = 0;
  let cells = peaksToCells(null, 0);
  let played = 0;
  let shown: boolean | undefined;
  let visible = false;
  let revision = 0;
  let frame = 0;
  let dead = false;

  const duration = () => (Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : Number.NaN);
  const playedColumns = () => {
    const total = duration();
    return total > 0 ? Math.round(audio.currentTime / total * columns) : 0;
  };

  function paint() {
    played = playedColumns();
    const context = canvas.getContext('2d');
    if (!context || columns === 0) return;
    const styles = getComputedStyle(canvas);
    const before = styles.getPropertyValue('--accent');
    const after = styles.getPropertyValue('--text-3');
    const scale = devicePixelRatio || 1;
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, columns * CELL, HEIGHT);
    for (let column = 0; column < columns; column++) {
      context.fillStyle = column < played ? before : after;
      for (let row = -ROWS; row <= ROWS; row++) {
        for (const [x, y, width, height] of SHAPES[cells[column * (ROWS + 1) + Math.abs(row)]!]!) {
          context.fillRect(column * CELL + x, (ROWS + row) * CELL + y, width, height);
        }
      }
    }
  }

  function redraw() {
    cells = peaksToCells(peaks, columns);
    paint();
  }

  function update() {
    if (dead) return;
    const total = duration();
    const broken = audio.error !== null;
    const elapsed = clock(audio.currentTime);
    const length = clock(total);
    if (shown !== audio.paused) {
      shown = audio.paused;
      toggle.innerHTML = shown ? PLAY : PAUSE;
      toggle.setAttribute('aria-label', t(shown ? 'editor.audioPlay' : 'editor.audioPause'));
    }
    toggle.disabled = broken;
    seek.setAttribute('aria-disabled', String(broken || !(total > 0)));
    seek.setAttribute('aria-valuemax', String(total > 0 ? Math.floor(total) : 0));
    seek.setAttribute('aria-valuenow', String(Math.floor(audio.currentTime)));
    seek.setAttribute('aria-valuetext', t('editor.audioTime', { elapsed, total: length }));
    const text = `${elapsed} / ${length}`;
    if (time.textContent !== text) time.textContent = text;
    if (playedColumns() !== played) paint();
    // while the sound plays the played part follows it frame by frame; with reduced motion, only as often as the
    // player reports the time
    if (!audio.paused && !still.matches && !frame) frame = requestAnimationFrame(() => { frame = 0; update(); });
  }

  function seekTo(seconds: number) {
    const total = duration();
    if (!(total > 0) || audio.error !== null) return;
    audio.currentTime = Math.min(total, Math.max(0, seconds));
    update();
  }

  function seekToPointer(event: PointerEvent) {
    const box = canvas.getBoundingClientRect();
    if (box.width > 0) seekTo((event.clientX - box.left) / box.width * duration());
  }

  toggle.addEventListener('click', () => {
    // a refusal is a file that cannot play, which the element's `error` event shows, or a pause that came first
    if (audio.paused) void audio.play().catch(() => {});
    else audio.pause();
  });
  seek.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return;
    // no text selection and no drag of the block
    event.preventDefault();
    // the keys work after a click, without the ring a keyboard would show
    seek.focus({ preventScroll: true, focusVisible: false });
    seek.setPointerCapture(event.pointerId);
    // a finger may be starting to scroll the page: it seeks once it moves along the bar or lifts
    if (event.pointerType !== 'touch') seekToPointer(event);
  });
  for (const type of ['pointermove', 'pointerup'] as const) {
    seek.addEventListener(type, (event) => { if (seek.hasPointerCapture(event.pointerId)) seekToPointer(event); });
  }
  seek.addEventListener('keydown', (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const total = duration();
    const step = Math.min(5, total / 10);
    let to: number;
    if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') to = audio.currentTime - step;
    else if (event.key === 'ArrowRight' || event.key === 'ArrowUp') to = audio.currentTime + step;
    else if (event.key === 'Home') to = 0;
    else if (event.key === 'End') to = total;
    else return;
    event.preventDefault();
    seekTo(to);
  });

  for (const type of ['play', 'pause', 'ended', 'timeupdate', 'seeked', 'loadedmetadata', 'durationchange', 'emptied', 'error']) {
    audio.addEventListener(type, update);
  }

  function load() {
    const url = audio.getAttribute('src');
    // Wait for the duration so streamed samples can be placed on the timeline.
    if (!visible || !url || url === asked || !(duration() > 0)) return;
    asked = url;
    const token = ++revision;
    const show = (next: Peaks | null) => {
      if (dead || token !== revision || !next) return;
      peaks = next;
      redraw();
    };
    void loadWave(url, duration(), () => !dead && token === revision, show).then(show);
  }
  audio.addEventListener('durationchange', load);
  const source = new MutationObserver(() => {
    peaks = null;
    asked = undefined;
    revision++;
    redraw();
    update();
    load();
  });
  source.observe(audio, { attributes: true, attributeFilter: ['src'] });
  const sight = new IntersectionObserver((entries) => {
    if (!entries.some((entry) => entry.isIntersecting)) return;
    sight.disconnect();
    visible = true;
    load();
  });
  sight.observe(dom);
  const size = new ResizeObserver(() => {
    const next = Math.floor(seek.clientWidth / CELL);
    if (next === columns) return;
    columns = next;
    const scale = devicePixelRatio || 1;
    canvas.width = columns * CELL * scale;
    canvas.height = HEIGHT * scale;
    canvas.style.width = `${columns * CELL}px`;
    canvas.style.height = `${HEIGHT}px`;
    redraw();
  });
  size.observe(seek);
  const stopThemes = onThemeChange(paint);
  update();

  return () => {
    dead = true;
    cancelAnimationFrame(frame);
    source.disconnect();
    sight.disconnect();
    size.disconnect();
    stopThemes();
    audio.pause();
  };
}

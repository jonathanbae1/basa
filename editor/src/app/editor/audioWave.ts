// The waveform of an audio file in the brand's pixel cells (brand/BRAND.md, "Pixel artwork"): the peaks of the decoded
// sound, and from them a column of cells for every 6 px, solid in the core of the sound and characters out to its
// peak, mirrored about a centre row. The shapes and the look are those of the recording waveform of the Linux app
// (gpui/src/pixels.rs and gpui/src/meetings/waveform.rs).
import { onFilesChanged } from '../../host/attachments';

/** Side of a cell in CSS pixels; its last pixel is the gap to the next one. */
export const CELL = 6;
/** Rows of cells above the centre row, and below it. */
export const ROWS = 4;
/** The level of a solid pixel. The levels below it are the characters · : - = + #, and 0 is empty. */
export const SOLID = 7;

/** The squares of each level: x, y, width and height in pixels of the cell. */
export const SHAPES: ReadonlyArray<ReadonlyArray<readonly [number, number, number, number]>> = [
  [],
  [[2, 2, 1, 1]],
  [[2, 1, 1, 1], [2, 3, 1, 1]],
  [[1, 2, 3, 1]],
  [[1, 1, 3, 1], [1, 3, 3, 1]],
  [[1, 2, 3, 1], [2, 1, 1, 1], [2, 3, 1, 1]],
  [[1, 0, 1, 5], [3, 0, 1, 5], [0, 1, 1, 1], [2, 1, 1, 1], [4, 1, 1, 1], [0, 3, 1, 1], [2, 3, 1, 1], [4, 3, 1, 1]],
  [[0, 0, 5, 5]],
];

/** Sound this many decibels below full scale, or less, lies flat. */
const FLOOR = 54;
/** Stretches of a file whose peaks are kept; a player a thousand pixels wide has about 160 columns. */
const BUCKETS = 4096;
/** A larger file is not read: its player keeps the row of dots. */
export const MAX_DECODE_BYTES = 50 * 1024 * 1024;
/**
 * A longer sound is not decoded. Decoding costs memory by the length, whatever the file's size: Chromium (the Windows
 * host) first decodes at the file's own rate, and ten minutes of 48 kHz sound took 500 MB in mono and 800 MB in stereo.
 */
export const MAX_DECODE_SECONDS = 10 * 60;
/** Waveforms kept for another look, about 32 kB each; beyond this the one asked for longest ago goes. */
export const MAX_KEPT_WAVES = 32;
/** Samples a second the sound is decoded to: enough for its loudness, and a sixth of the memory of 48 kHz. */
const DECODE_RATE = 8000;

/** The largest and the root mean square amplitude of each stretch of a sound, 0 to 1. */
export type Peaks = { peak: Float32Array; rms: Float32Array };

export function peaksOf(channels: readonly Float32Array[]): Peaks {
  const length = channels[0]?.length ?? 0;
  const count = Math.min(BUCKETS, length);
  const peak = new Float32Array(count);
  const rms = new Float32Array(count);
  for (let bucket = 0; bucket < count; bucket++) {
    const from = Math.floor(bucket * length / count);
    const to = Math.floor((bucket + 1) * length / count);
    let most = 0;
    let power = 0;
    for (const samples of channels) {
      for (let index = from; index < to; index++) {
        const sample = samples[index]!;
        most = Math.max(most, Math.abs(sample));
        power += sample * sample;
      }
    }
    peak[bucket] = most;
    rms[bucket] = Math.sqrt(power / ((to - from) * channels.length));
  }
  return { peak, rms };
}

// an amplitude as a share of the height above the centre row, on a decibel scale
const height = (amplitude: number) => Math.min(1, Math.max(0, (20 * Math.log10(amplitude) + FLOOR) / FLOOR));

/**
 * The levels of `columns` columns of cells: `ROWS + 1` for each, from the centre row outwards. Without peaks, and where
 * the sound is silent, a column is the dot of the centre row alone.
 */
export function peaksToCells(peaks: Peaks | null, columns: number): Uint8Array {
  const cells = new Uint8Array(columns * (ROWS + 1));
  const buckets = peaks?.peak.length ?? 0;
  for (let column = 0; column < columns; column++) {
    let most = 0;
    let loudness = 0;
    if (peaks && buckets > 0) {
      const from = Math.floor(column * buckets / columns);
      const to = Math.max(from + 1, Math.floor((column + 1) * buckets / columns));
      let power = 0;
      for (let bucket = from; bucket < to; bucket++) {
        most = Math.max(most, peaks.peak[bucket]!);
        power += peaks.rms[bucket]! ** 2;
      }
      loudness = Math.sqrt(power / (to - from));
    }
    const reach = height(most) * (ROWS + 1);
    // Half the loudness is solid, which leaves room for the characters in steady speech.
    const core = height(loudness) * (ROWS + 1) * 0.5;
    for (let row = 0; row <= ROWS; row++) {
      cells[column * (ROWS + 1) + row] = row < core ? SOLID
        : row < reach ? 1 + Math.floor(Math.min(5, (reach - row) / Math.max(reach - core, 1) * 5))
          : row === 0 ? 1 : 0;
    }
  }
  return cells;
}

// The bytes of the file at `url`, or `null` when it is over the limit. Its size is asked for first, because the iPhone
// host reads a whole file before it answers a GET, and Linux and Windows name no length on a GET. No more than that
// size is taken from the answer.
async function read(url: string): Promise<ArrayBuffer | null> {
  const head = await fetch(url, { method: 'HEAD' });
  if (!head.ok) throw new Error(`status ${head.status}`);
  const length = head.headers.get('Content-Length');
  const size = Number(length);
  if (length === null || !(size <= MAX_DECODE_BYTES)) return null;
  const response = await fetch(url);
  if (!response.ok || !response.body) throw new Error(`status ${response.status}`);
  const bytes = new Uint8Array(size);
  const reader = response.body.getReader();
  let filled = 0;
  for (let part = await reader.read(); !part.done; part = await reader.read()) {
    if (filled + part.value.length > size) {
      await reader.cancel();
      throw new Error('the file grew while it was read');
    }
    bytes.set(part.value, filled);
    filled += part.value.length;
  }
  if (filled < size) throw new Error('the file shrank while it was read');
  return bytes.buffer;
}

// `undefined` is no answer to keep: nobody waits for one any more, or the file could not be read this time.
async function decode(url: string, wanted: () => boolean): Promise<Peaks | null | undefined> {
  if (!wanted()) return undefined;
  let data: ArrayBuffer | null;
  try {
    data = await read(url);
  } catch (error) {
    console.warn(`no waveform: ${url} could not be read`, error);
    return undefined;
  }
  if (!data) return null;
  if (!wanted()) return undefined;
  try {
    const buffer = await new OfflineAudioContext(1, 1, DECODE_RATE).decodeAudioData(data);
    return peaksOf(Array.from({ length: buffer.numberOfChannels }, (_, channel) => buffer.getChannelData(channel)));
  } catch (error) {
    console.warn(`no waveform: ${url} could not be decoded`, error);
    return null;
  }
}

type Job = { peaks: Promise<Peaks | null>; wanted: Array<() => boolean> };
// in the order they were last asked for
const waves = new Map<string, Job>();
// one file is decoded at a time, so a page of long recordings does not hold all their samples at once
let queue: Promise<unknown> = Promise.resolve();

// a changed file has another waveform: the next player to ask reads it again
onFilesChanged((paths) => {
  for (const url of waves.keys()) {
    if (paths.has(decodeURIComponent(url.replace(/^basa:\/\/files\//, '')))) waves.delete(url);
  }
});

/**
 * The waveform of the file at `url`, which plays for `seconds`; `null` when there is none to draw. It is decoded once
 * and kept until the file changes. `wanted` says whether the player that asks is still there: a file no player waits
 * for by its turn is left alone.
 */
export function loadWave(url: string, seconds: number, wanted: () => boolean): Promise<Peaks | null> {
  if (!(seconds <= MAX_DECODE_SECONDS)) return Promise.resolve(null);
  let job = waves.get(url);
  if (job) {
    job.wanted.push(wanted);
    waves.delete(url);
  } else {
    const waiting = [wanted];
    const peaks: Promise<Peaks | null> = queue.then(async () => {
      const result = await decode(url, () => waiting.some((still) => still()));
      if (result === undefined && waves.get(url)?.peaks === peaks) waves.delete(url);
      return result ?? null;
    });
    queue = peaks;
    job = { peaks, wanted: waiting };
  }
  waves.set(url, job);
  if (waves.size > MAX_KEPT_WAVES) waves.delete(waves.keys().next().value!);
  return job.peaks;
}

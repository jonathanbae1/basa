import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { notifyFilesChanged } from '../../host/attachments';
import { loadWave, MAX_DECODE_BYTES, MAX_DECODE_SECONDS, MAX_KEPT_WAVES, peaksOf, peaksToCells, ROWS, SOLID } from './audioWave';

describe('cells of a waveform', () => {
  const column = (cells: Uint8Array, at: number) => [...cells.slice(at * (ROWS + 1), (at + 1) * (ROWS + 1))];
  const flat = [1, ...Array<number>(ROWS).fill(0)];

  it('is solid in the core of a loud stretch, thins out to the peak, and leaves silence as a row of dots', () => {
    // half a second of speech-like sound, then half a second of nothing
    const samples = new Float32Array(8000);
    for (let index = 0; index < 4000; index++) samples[index] = index % 100 === 0 ? 0.9 : 0.1;
    const cells = peaksToCells(peaksOf([samples]), 2);
    const [centre, ...outwards] = column(cells, 0);
    expect(centre).toBe(SOLID);
    const characters = outwards.filter((level) => level !== SOLID && level !== 0);
    expect(characters.length).toBeGreaterThan(0);
    expect(characters).toEqual([...characters].sort((a, b) => b - a));
    expect(column(cells, 1)).toEqual(flat);
  });

  it('draws only the dots when there is no sound to show', () => {
    const cells = peaksToCells(null, 3);
    expect([0, 1, 2].map((at) => column(cells, at))).toEqual([flat, flat, flat]);
  });
});

describe('reading a file for its waveform', () => {
  // the host: what HEAD says the size is, and how many bytes a GET then sends
  let named = 4;
  let sent = 4;
  let asked: string[] = [];
  const wanted = () => true;

  beforeEach(() => {
    named = 4;
    sent = 4;
    asked = [];
    vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
      const method = init?.method ?? 'GET';
      asked.push(`${method} ${url}`);
      return method === 'HEAD'
        ? new Response(null, { headers: { 'Content-Length': String(named) } })
        : new Response(new Uint8Array(sent));
    });
    vi.stubGlobal('OfflineAudioContext', class {
      async decodeAudioData() {
        return { numberOfChannels: 1, getChannelData: () => new Float32Array([0.5, -0.5]) };
      }
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
  });
  afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

  it('streams a long stereo WAV in bounded ranges, including a split frame and a padded chunk', async () => {
    const frames = 14 * 1024 * 1024;
    const size = 54 + frames * 4;
    const header = new DataView(new ArrayBuffer(54));
    header.setUint32(0, 0x52494646);
    header.setUint32(4, size - 8, true);
    header.setUint32(8, 0x57415645);
    header.setUint32(12, 0x4a554e4b); // JUNK, one byte and a pad byte
    header.setUint32(16, 1, true);
    header.setUint32(22, 0x666d7420);
    header.setUint32(26, 16, true);
    header.setUint16(30, 1, true);
    header.setUint16(32, 2, true);
    header.setUint32(34, 16000, true);
    header.setUint32(38, 64000, true);
    header.setUint16(42, 4, true);
    header.setUint16(44, 16, true);
    header.setUint32(46, 0x64617461);
    header.setUint32(50, frames * 4, true);
    let read = 0;
    vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
      if (init.method === 'HEAD') return new Response(null, { headers: { 'Content-Length': String(size) } });
      const range = /^bytes=(\d+)-(\d+)$/.exec(new Headers(init.headers).get('Range')!)!;
      const start = Number(range[1]);
      const length = Number(range[2]) + 1 - start;
      expect(start).toBe(read);
      expect(length).toBeLessThanOrEqual(1024 * 1024);
      const bytes = new Uint8Array(length);
      if (!start) bytes.set(new Uint8Array(header.buffer));
      read += length;
      if (read === size) bytes[length - 1] = 0x80; // only the right channel of the last frame
      return new Response(bytes, { status: 206 });
    });
    const decode = vi.spyOn(OfflineAudioContext.prototype, 'decodeAudioData');
    const wave = await loadWave('basa://files/huge.wav', frames / 16000, wanted);
    expect(read).toBe(size);
    expect(size).toBeGreaterThan(MAX_DECODE_BYTES);
    expect(wave?.peak[0]).toBe(0);
    expect(wave?.peak.at(-1)).toBe(1);
    expect(wave?.rms.at(-1)).toBeCloseTo(1 / Math.sqrt(2 * frames / wave!.peak.length), 6);
    expect(decode).not.toHaveBeenCalled();
  });

  it('takes no more than the size it was told', async () => {
    named = 4;
    sent = 5;
    expect(await loadWave('basa://files/growing.wav', 60, wanted)).toBeNull();
    // the file is whole the next time, so it is read again
    sent = 4;
    expect(await loadWave('basa://files/growing.wav', 60, wanted)).not.toBeNull();
  });

  it('waits for a finite duration', async () => {
    for (const seconds of [Number.POSITIVE_INFINITY, Number.NaN]) {
      expect(await loadWave('basa://files/long.m4a', seconds, wanted)).toBeNull();
    }
    expect(asked).toEqual([]);
    expect(await loadWave('basa://files/long.m4a', MAX_DECODE_SECONDS, wanted)).not.toBeNull();
  });

  it('reads nothing for a player that is gone by its turn', async () => {
    expect(await loadWave('basa://files/gone.wav', 60, () => false)).toBeNull();
    expect(asked).toEqual([]);
    expect(await loadWave('basa://files/gone.wav', 60, wanted)).not.toBeNull();
  });

  it('decodes a file once, until it changes or too many others are kept', async () => {
    const reads = (name: string) => asked.filter((request) => request === `GET basa://files/${name}`).length;
    const load = (name: string) => loadWave(`basa://files/${name}`, 60, wanted);
    await load('Meeting%20notes/a.wav');
    await load('Meeting%20notes/a.wav');
    expect(reads('Meeting%20notes/a.wav')).toBe(1);
    notifyFilesChanged(['Meeting notes/a.wav']);
    await load('Meeting%20notes/a.wav');
    expect(reads('Meeting%20notes/a.wav')).toBe(2);
    for (let other = 0; other < MAX_KEPT_WAVES; other++) await load(`other-${other}.wav`);
    await load('Meeting%20notes/a.wav');
    expect(reads('Meeting%20notes/a.wav')).toBe(3);
  });
});

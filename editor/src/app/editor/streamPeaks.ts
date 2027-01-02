import type { Peaks } from './audioWave';

const CHUNK = 512 * 1024;

// Keep a single reader on hosts which stream a 200 response. A range-aware host may
// buffer the entire response before handing it to the web view, so cap each request.
export async function* fileChunks(url: string, size: number, wanted: () => boolean) {
  for (let start = 0; start < size && wanted();) {
    const end = Math.min(start + CHUNK, size);
    const response = await fetch(url, { headers: { Range: `bytes=${start}-${end - 1}` } });
    const partial = response.status === 206;
    if ((!partial && (response.status !== 200 || start !== 0)) || !response.body) throw new Error(`status ${response.status}`);
    const reader = response.body.getReader();
    const limit = partial ? end : size;
    try {
      while (wanted()) {
        const { value, done } = await reader.read();
        if (done) break;
        start += value.length;
        if (start > limit) throw new Error('audio response exceeds requested size');
        for (let i = 0; i < value.length; i += CHUNK) yield value.subarray(i, i + CHUNK);
      }
      if (wanted() && start !== limit) throw new Error('incomplete audio response');
    } finally {
      await reader.cancel();
    }
  }
}

// Data views returned by take() are valid until the next call. Most PCM runs can
// be read directly; only headers and frames spanning two reads need copying.
export class AudioBytes {
  private bytes: Uint8Array = new Uint8Array(0);
  private offset = 0;
  private scratch = new Uint8Array(40);
  constructor(private readonly chunks: AsyncIterator<Uint8Array>, public remaining: number) {}

  private async refill() {
    const part = await this.chunks.next();
    if (part.done) throw new Error('unexpected end of audio');
    this.bytes = part.value;
    this.offset = 0;
  }

  async copy(length: number, target?: Uint8Array, at = 0) {
    if (length > this.remaining) throw new Error('truncated audio');
    this.remaining -= length;
    while (length > 0) {
      if (this.offset === this.bytes.length) await this.refill();
      const n = Math.min(length, this.bytes.length - this.offset);
      target?.set(this.bytes.subarray(this.offset, this.offset + n), at);
      this.offset += n;
      at += n;
      length -= n;
    }
  }

  async take(length: number) {
    if (length > this.scratch.length) this.scratch = new Uint8Array(length);
    await this.copy(length, this.scratch);
    return new DataView(this.scratch.buffer, 0, length);
  }

  async frames(length: number, stride: number) {
    if (this.offset === this.bytes.length) await this.refill();
    const available = Math.min(length, this.bytes.length - this.offset);
    const n = available - available % stride;
    if (!n) return this.take(stride);
    const data = new DataView(this.bytes.buffer, this.bytes.byteOffset + this.offset, n);
    this.offset += n;
    this.remaining -= n;
    return data;
  }
}

function sampleReader(format: number, bits: number) {
  if (format === 1) {
    switch (bits) {
      case 8: return (data: DataView, i: number) => (data.getUint8(i) - 128) / 128;
      case 16: return (data: DataView, i: number) => data.getInt16(i, true) / 32768;
      case 24: return (data: DataView, i: number) => (data.getUint16(i, true) + data.getInt8(i + 2) * 65536) / 8388608;
      case 32: return (data: DataView, i: number) => data.getInt32(i, true) / 2147483648;
    }
  }
  if (format === 3 && bits === 32) return (data: DataView, i: number) => data.getFloat32(i, true);
  if (format === 3 && bits === 64) return (data: DataView, i: number) => data.getFloat64(i, true);
  return null;
}

// The RIFF/WAVE signature has already been consumed. Skip unrelated chunks,
// including their even-byte padding, without buffering artwork or metadata.
export async function wavPeaks(input: AudioBytes, buckets: number): Promise<Peaks | null> {
  let stride = 0;
  let width = 0;
  let sample: ((data: DataView, offset: number) => number) | null = null;
  while (input.remaining >= 8) {
    const header = await input.take(8);
    const id = header.getUint32(0);
    const size = header.getUint32(4, true);
    if (id === 0x666d7420 && size >= 16) { // fmt
      const length = Math.min(40, size);
      const fmt = await input.take(length);
      let format = fmt.getUint16(0, true);
      if (format === 0xfffe && length === 40) format = fmt.getUint16(24, true);
      const bits = fmt.getUint16(14, true);
      sample = sampleReader(format, bits);
      width = bits / 8;
      stride = fmt.getUint16(12, true);
      if (!sample || !stride || stride !== width * fmt.getUint16(2, true)) return null;
      await input.copy(size - length + size % 2);
    } else if (id === 0x64617461 && sample) { // data
      const frames = Math.floor(Math.min(size, input.remaining) / stride);
      const count = Math.min(buckets, frames);
      const peak = new Float32Array(count);
      const rms = new Float32Array(count);
      let frame = 0;
      let bucket = 0;
      let power = 0;
      let most = 0;
      while (frame < frames) {
        const data = await input.frames((frames - frame) * stride, stride);
        let offset = 0;
        while (offset < data.byteLength) {
          const end = Math.floor((bucket + 1) * frames / count);
          const stop = Math.min(data.byteLength, offset + (end - frame) * stride);
          frame += (stop - offset) / stride;
          for (; offset < stop; offset += width) {
            const value = sample(data, offset);
            power += value * value;
            most = Math.max(most, Math.abs(value));
          }
          if (frame === end) {
            const samples = (end - Math.floor(bucket * frames / count)) * stride / width;
            peak[bucket] = most;
            rms[bucket++] = Math.sqrt(power / samples);
            most = power = 0;
          }
        }
      }
      return { peak, rms };
    } else await input.copy(size + size % 2);
  }
  throw new Error('missing WAV data');
}

// Random byte ranges are not independently decodable in containers such as M4A.
// Let the media engine demux and stream them, sampling overlapping windows at 4x
// speed. Analyser nodes need no output connection: nothing reaches the speakers.
export async function mediaPeaks(url: string, seconds: number, buckets: number, wanted: () => boolean, progress: (peaks: Peaks) => void): Promise<Peaks | undefined> {
  const audio = new Audio();
  const context = new AudioContext();
  try {
    audio.crossOrigin = 'anonymous';
    audio.src = url;
    audio.preservesPitch = false;
    audio.playbackRate = 4;
    const source = context.createMediaElementSource(audio);
    const splitter = context.createChannelSplitter(2);
    source.connect(splitter);
    const channels = [0, 1].map((index) => {
      const analyser = context.createAnalyser();
      analyser.fftSize = 2048;
      splitter.connect(analyser, index);
      return analyser;
    });
    const samples = new Float32Array(2048);
    const count = Math.min(buckets, Math.ceil(seconds * context.sampleRate / (samples.length * audio.playbackRate)));
    const peaks = { peak: new Float32Array(count), rms: new Float32Array(count) };
    const weights = new Uint32Array(count);
    await audio.play();
    if (context.state !== 'running') throw new Error('audio analysis is suspended');
    return await new Promise<Peaks | undefined>((resolve, reject) => {
      let last = 0;
      let drawn = 0;
      const timer = setInterval(() => {
        if (!wanted() || audio.error || audio.ended || context.state !== 'running') {
          clearInterval(timer);
          if (audio.error) reject(audio.error);
          else resolve(audio.ended ? peaks : undefined);
          return;
        }
        const time = audio.currentTime;
        if (time <= last) return;
        let maximum = 0;
        let power = 0;
        for (const channel of channels) {
          channel.getFloatTimeDomainData(samples);
          let sum = 0;
          for (const sample of samples) {
            maximum = Math.max(maximum, Math.abs(sample));
            sum += sample * sample;
          }
          power = Math.max(power, sum / samples.length);
        }
        const index = Math.min(count - 1, Math.floor((time + last) / 2 / seconds * count));
        peaks.peak[index] = Math.max(peaks.peak[index]!, maximum);
        const n = weights[index]!;
        peaks.rms[index] = Math.sqrt((peaks.rms[index]! ** 2 * n + power) / (n + 1));
        weights[index] = n + 1;
        last = time;
        if (time - drawn >= 1) { progress(peaks); drawn = time; }
      }, 16);
    });
  } finally {
    audio.pause();
    audio.removeAttribute('src');
    audio.load();
    await context.close();
  }
}

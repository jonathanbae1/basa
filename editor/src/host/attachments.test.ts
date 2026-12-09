import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StoredFile } from './EditorHost';
import { getHost, setHost } from './EditorHost';
import type { EditorHost } from './EditorHost';
import { MAX_FILE_BYTES, copyImageFile, downloadFile, fileUrl, fileUrlNow, formatBytes, notifyFilesChanged, onFilesChanged, storeFiles } from './attachments';

const original = getHost();
const host = {
  fileUrl: vi.fn(),
  getFile: vi.fn(),
  storeFiles: vi.fn(),
  saveFile: vi.fn(),
  copyImage: vi.fn(),
  toast: vi.fn(),
};

beforeEach(() => {
  for (const method of Object.values(host)) method.mockReset();
  setHost(host as unknown as EditorHost);
});

afterEach(() => setHost(original));

// a file of the size asked, without the memory for its bytes
const file = (name: string, size: number): File => Object.defineProperty(new File([], name), 'size', { value: size });
const toasts = () => host.toast.mock.calls;
const meta = (name: string) => ({ id: name, name, type: 'text/plain', size: 1, createdAt: 0 });

describe('file urls', () => {
  it('give what the host answers, now and as a promise', async () => {
    host.fileUrl.mockReturnValue('basa://files/a/b c.png');
    expect(fileUrlNow('a/b c.png')).toBe('basa://files/a/b c.png');
    expect(await fileUrl('a/b c.png')).toBe('basa://files/a/b c.png');
    host.fileUrl.mockReturnValue(null);
    expect(await fileUrl('x')).toBeNull();
  });
});

describe('onFilesChanged and notifyFilesChanged', () => {
  it('give every listener one set of the paths, duplicates collapsed, until it is removed', () => {
    const first = vi.fn();
    const second = vi.fn();
    const stopFirst = onFilesChanged(first);
    onFilesChanged(second);
    notifyFilesChanged(['a.png', 'b.png', 'a.png']);
    expect(first).toHaveBeenCalledWith(new Set(['a.png', 'b.png']));
    expect(second.mock.calls[0]![0]).toBe(first.mock.calls[0]![0]);
    stopFirst();
    notifyFilesChanged(['c.png']);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).toHaveBeenCalledTimes(2);
  });

  it('tells the listeners of an empty list too', () => {
    const listener = vi.fn();
    const stop = onFilesChanged(listener);
    notifyFilesChanged([]);
    expect(listener).toHaveBeenCalledWith(new Set());
    stop();
  });

  it('stops at a listener that throws and lets the error out', () => {
    const later = vi.fn();
    const stops = [
      onFilesChanged(() => {
        throw new Error('bad listener');
      }),
      onFilesChanged(later),
    ];
    expect(() => notifyFilesChanged(['a'])).toThrow('bad listener');
    expect(later).not.toHaveBeenCalled();
    stops.forEach((stop) => stop());
  });
});

describe('storeFiles', () => {
  it('keeps a file of exactly the cap and drops one byte more, with one error before the host is asked', async () => {
    host.storeFiles.mockResolvedValue({ ok: true, value: [meta('kept')] });
    const kept = [file('under', MAX_FILE_BYTES - 1), file('exact', MAX_FILE_BYTES)];
    expect(await storeFiles(kept)).toEqual([meta('kept')]);
    expect(host.storeFiles).toHaveBeenCalledWith(kept);
    expect(toasts()).toEqual([]);

    await storeFiles([file('over', MAX_FILE_BYTES + 1), file('small', 1)]);
    expect(host.storeFiles.mock.calls[1]![0].map((item: File) => item.name)).toEqual(['small']);
    expect(toasts()).toEqual([['Files larger than 100 MB were not added.', { tone: 'error' }]]);
  });

  it('answers an empty list without the host when nothing is left, and reports only what it dropped', async () => {
    expect(await storeFiles([])).toEqual([]);
    expect(await storeFiles([file('over', MAX_FILE_BYTES + 1)])).toEqual([]);
    expect(host.storeFiles).not.toHaveBeenCalled();
    expect(toasts()).toHaveLength(1);
  });

  it('reports a refusal of the host and answers an empty list', async () => {
    host.storeFiles.mockResolvedValue({ ok: false, error: 'disk full' });
    expect(await storeFiles([file('a', 1)])).toEqual([]);
    expect(toasts()).toEqual([['disk full', { tone: 'error' }]]);
    host.storeFiles.mockResolvedValue({ ok: true, value: [] });
    expect(await storeFiles([file('a', 1)])).toEqual([]);
    expect(toasts()).toHaveLength(1);
  });
});

describe('downloadFile', () => {
  it('saves the stored file under its own name and type', async () => {
    const stored: StoredFile = { meta: meta('a b.txt'), data: new ArrayBuffer(3) };
    host.getFile.mockResolvedValue(stored);
    await downloadFile('f1');
    expect(host.saveFile).toHaveBeenCalledWith('a b.txt', stored.data, 'text/plain');
    expect(toasts()).toEqual([]);
  });

  it('says so when the file is missing', async () => {
    host.getFile.mockResolvedValue(null);
    await downloadFile('f1');
    expect(host.saveFile).not.toHaveBeenCalled();
    expect(toasts()).toEqual([['This file is missing from your workspace.', { tone: 'error' }]]);
  });
});

describe('copyImageFile', () => {
  it('says the image was copied, or that it could not be, whether the host says no or fails', async () => {
    host.copyImage.mockResolvedValueOnce(true);
    await copyImageFile('f1');
    host.copyImage.mockResolvedValueOnce(false);
    await copyImageFile('f1');
    host.copyImage.mockRejectedValueOnce(new Error('no clipboard'));
    await copyImageFile('f1');
    expect(toasts()).toEqual([
      ['Image copied.', {}],
      ['Could not copy the image.', { tone: 'error' }],
      ['Could not copy the image.', { tone: 'error' }],
    ]);
  });
});

describe('formatBytes', () => {
  it.each([
    [0, '0 B'],
    [999, '999 B'],
    [1.5, '1.5 B'],
    [-5, '-5 B'],
    [1023, '1023 B'],
    [1024, '1 KB'],
    [1536, '2 KB'],
    [102400, '100 KB'],
    [1048575, '1024 KB'],
    [1048576, '1.0 MB'],
    [104857600, '100.0 MB'],
    [1073741823, '1024.0 MB'],
    [1073741824, '1.00 GB'],
    [5497558138880, '5120.00 GB'],
    [Number.NaN, 'NaN GB'],
    [Number.POSITIVE_INFINITY, 'Infinity GB'],
  ])('writes %s as %s', (bytes, text) => {
    expect(formatBytes(bytes)).toBe(text);
  });
});

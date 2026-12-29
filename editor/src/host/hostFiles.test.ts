// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Dispatch } from '../bridge/dispatch';
import { hostContext } from './hostContext';
import { HostFiles } from './hostFiles';

const meta = { id: 'f1', name: 'a.bin', type: 'application/octet-stream', size: 4, createdAt: 1 };
const bytes = () => new Uint8Array([0, 127, 128, 255]).buffer;

function setup(reply: unknown) {
  const request = vi.fn().mockResolvedValue(reply);
  return { host: new HostFiles(hostContext({ request, post: vi.fn() }, new Dispatch(() => {}))), request };
}

afterEach(() => {
  Reflect.deleteProperty(window, 'basaResourceBases');
  vi.restoreAllMocks();
});

describe('HostFiles bridge', () => {
  it('serves a file under the default base and an injected files base', () => {
    const { host } = setup(null);
    expect(host.fileUrl('attachments/my #1%한.pdf')).toBe('basa://files/attachments/my%20%231%25%ED%95%9C.pdf');
    expect(host.fileUrl('a/b/c')).toBe('basa://files/a/b/c');
    const files = 'https://files.test/내 파일 #%/dir/';
    Object.defineProperty(window, 'basaResourceBases', { value: Object.freeze({ files, embed: 'https://embed.test/' }), configurable: true });
    expect(host.fileUrl('attachments/my #1%한.pdf')).toBe(`${files}attachments/my%20%231%25%ED%95%9C.pdf`);
  });

  it('stores files as base64 and returns the host result, including refusal', async () => {
    const { host, request } = setup({ ok: true, value: [meta] });
    const file = new File([bytes()], 'a.bin', { type: meta.type });
    expect(await host.storeFiles([file])).toEqual({ ok: true, value: [meta] });
    expect(request).toHaveBeenCalledWith({ type: 'storeFiles', files: [{ name: 'a.bin', type: meta.type, data: 'AH+A/w==' }] });
    request.mockResolvedValueOnce({ ok: false, error: 'denied' });
    expect(await host.storeFiles([])).toEqual({ ok: false, error: 'denied' });
    request.mockRejectedValueOnce(new Error('bridge failed'));
    expect(await host.storeFiles([])).toEqual({ ok: false, error: 'bridge failed' });
  });

  it('encodes files larger than a conversion chunk and empty files', async () => {
    const { host, request } = setup({ ok: true, value: [] });
    const data = new Uint8Array(0x8001).fill(255);
    await host.storeFiles([new File([data], 'large'), new File([], 'empty')]);
    expect(request).toHaveBeenCalledWith({
      type: 'storeFiles',
      files: [
        { name: 'large', type: '', data: btoa('\xff'.repeat(data.length)) },
        { name: 'empty', type: '', data: '' },
      ],
    });
  });

  it('gets file bytes and preserves missing files', async () => {
    const { host, request } = setup({ meta, data: 'AH+A/w==' });
    expect(await host.getFile('f1')).toEqual({ meta, data: bytes() });
    expect(request).toHaveBeenCalledWith({ type: 'getFile', fileId: 'f1' });
    request.mockResolvedValueOnce(null);
    expect(await host.getFile('missing')).toBeNull();
  });

  it('sends save bytes and reports a rejected request', async () => {
    const { host, request } = setup(null);
    host.saveFile('a.bin', bytes(), meta.type);
    expect(request).toHaveBeenCalledWith({ type: 'saveFile', name: 'a.bin', data: 'AH+A/w==', mimeType: meta.type });
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    const error = new Error('disk full');
    request.mockRejectedValueOnce(error);
    host.saveFile('a.bin', bytes(), meta.type);
    await Promise.resolve();
    expect(log).toHaveBeenCalledWith('Failed to save file:', error);
  });

  it('copies an image and returns the host result', async () => {
    const { host, request } = setup(false);
    expect(await host.copyImage('f1')).toBe(false);
    expect(request).toHaveBeenCalledWith({ type: 'copyImage', fileId: 'f1' });
    request.mockResolvedValueOnce(true);
    expect(await host.copyImage('f1')).toBe(true);
  });

  it('fetches image bytes and preserves a missing image', async () => {
    const { host, request } = setup({ type: 'image/png', data: 'AH+A/w==' });
    expect(await host.fetchImage('https://example.com/a')).toEqual({ type: 'image/png', data: bytes() });
    expect(request).toHaveBeenCalledWith({ type: 'fetchImage', url: 'https://example.com/a' });
    request.mockResolvedValueOnce(null);
    expect(await host.fetchImage('https://example.com/missing')).toBeNull();
  });

  it('asks for a link preview and preserves an unreadable page', async () => {
    const { host, request } = setup({ title: 'T', description: null });
    expect(await host.fetchLinkPreview('https://example.com/a')).toEqual({ title: 'T', description: null });
    expect(request).toHaveBeenCalledWith({ type: 'fetchLinkPreview', url: 'https://example.com/a' });
    request.mockResolvedValueOnce(null);
    expect(await host.fetchLinkPreview('https://example.com/missing')).toBeNull();
  });

  it('forwards the link and page path and returns the host result', async () => {
    const { host, request } = setup(true);
    expect(await host.openVaultLink('./a.pdf', 'P.md')).toBe(true);
    expect(request).toHaveBeenCalledWith({ type: 'openVaultLink', href: './a.pdf', pagePath: 'P.md' });
    request.mockResolvedValueOnce(false);
    expect(await host.openVaultLink('bad', null)).toBe(false);
  });

  it.each(['getFile', 'copyImage', 'fetchImage', 'fetchLinkPreview', 'openVaultLink'] as const)('propagates %s transport errors', async (method) => {
    const { host, request } = setup(null);
    const error = new Error('bridge failed');
    request.mockRejectedValueOnce(error);
    const calls = {
      getFile: () => host.getFile('f'),
      copyImage: () => host.copyImage('f'), fetchImage: () => host.fetchImage('url'),
      fetchLinkPreview: () => host.fetchLinkPreview('url'),
      openVaultLink: () => host.openVaultLink('href', null),
    };
    await expect(calls[method]()).rejects.toBe(error);
  });

  it('opens the file picker with its options and returns selected files or cancellation', async () => {
    const { host } = setup(null);
    const click = vi.spyOn(HTMLInputElement.prototype, 'click').mockImplementation(() => {});
    const picked = host.pickFiles('image/*', true);
    const input = document.querySelector('input')!;
    expect(click).toHaveBeenCalledOnce();
    expect(input.accept).toBe('image/*');
    expect(input.multiple).toBe(true);
    const file = new File(['a'], 'a.png');
    Object.defineProperty(input, 'files', { value: [file] });
    input.dispatchEvent(new Event('change'));
    expect(await picked).toEqual([file]);
    expect(document.querySelector('input')).toBeNull();
    const cancelled = host.pickFiles('', false);
    document.querySelector('input')!.dispatchEvent(new Event('cancel'));
    expect(await cancelled).toEqual([]);
    expect(document.querySelector('input')).toBeNull();
  });
});

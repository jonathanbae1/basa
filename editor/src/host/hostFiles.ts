import type { FileMeta } from '../core/model';
import type { LinkPreview, Result, StoredFile } from './EditorHost';
import type { HostContext } from './hostContext';
import { resourceBase } from './resourceBases';

function encodeBytes(data: ArrayBuffer): string {
  const bytes = new Uint8Array(data);
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

function decodeBytes(data: string): ArrayBuffer {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes.buffer;
}

const pickedImportIds = new WeakMap<File, string>();
const settledImports = new Set<string>();

export type PickedFilesOutcome = 'inserted' | 'cancelled' | 'failed';

export class HostFiles {
  constructor(private readonly ctx: HostContext) {}

  fileUrl(fileId: string): string | null {
    return `${resourceBase('files')}${fileId.split('/').map(encodeURIComponent).join('/')}`;
  }

  copyText(text: string): Promise<boolean> {
    return navigator.clipboard.writeText(text).then(
      () => true,
      () => false,
    );
  }

  copyRich(_text: string, _html: string): Promise<boolean> {
    return Promise.resolve(false);
  }

  private finishImport(importId: string, outcome: PickedFilesOutcome): void {
    if (!importId || settledImports.has(importId)) return;
    settledImports.add(importId);
    this.ctx.transport.post({ type: 'importDone', importId, outcome });
  }

  settlePickedFiles(files: File[], outcome: PickedFilesOutcome): void {
    const seen = new Set<string>();
    for (const file of files) {
      const importId = pickedImportIds.get(file);
      if (!importId || seen.has(importId)) continue;
      seen.add(importId);
      this.finishImport(importId, outcome);
    }
  }

  pickFiles(accept: string, multiple: boolean): Promise<File[]> {
    return new Promise((resolve) => {
      const input = document.createElement('input');
      input.type = 'file';
      input.accept = accept;
      input.multiple = multiple;
      input.style.display = 'none';
      input.addEventListener('change', () => {
        const files = Array.from(input.files ?? []);
        const importId = input.dataset.basaImportId ?? '';
        if (importId) {
          if (!files.length) this.finishImport(importId, 'cancelled');
          else for (const file of files) pickedImportIds.set(file, importId);
        }
        resolve(files);
        input.remove();
      });
      input.addEventListener('cancel', () => {
        const importId = input.dataset.basaImportId ?? '';
        if (importId) this.finishImport(importId, 'cancelled');
        resolve([]);
        input.remove();
      });
      document.body.appendChild(input);
      input.click();
    });
  }

  async openVaultLink(href: string, pagePath: string | null): Promise<boolean> {
    return await this.ctx.transport.request({ type: 'openVaultLink', href, pagePath }) as boolean;
  }

  async getFile(fileId: string): Promise<StoredFile | null> {
    const reply = await this.ctx.transport.request({ type: 'getFile', fileId }) as { meta: FileMeta; data: string } | null;
    return reply === null ? null : { meta: reply.meta, data: decodeBytes(reply.data) };
  }

  async storeFiles(files: File[]): Promise<Result<FileMeta[]>> {
    try {
      const payload = await Promise.all(files.map(async (file) => ({
        name: file.name, type: file.type, data: encodeBytes(await file.arrayBuffer()),
      })));
      return await this.ctx.transport.request({ type: 'storeFiles', files: payload }) as Result<FileMeta[]>;
    } catch (error) {
      return { ok: false, error: error instanceof Error ? error.message : String(error) };
    }
  }

  saveFile(name: string, data: ArrayBuffer, mimeType: string): void {
    void this.ctx.transport.request({ type: 'saveFile', name, data: encodeBytes(data), mimeType }).catch((error) => {
      console.error('Failed to save file:', error);
    });
  }

  async copyImage(fileId: string): Promise<boolean> {
    return await this.ctx.transport.request({ type: 'copyImage', fileId }) as boolean;
  }

  async fetchImage(url: string): Promise<{ type: string; data: ArrayBuffer } | null> {
    const reply = await this.ctx.transport.request({ type: 'fetchImage', url }) as { type: string; data: string } | null;
    return reply === null ? null : { type: reply.type, data: decodeBytes(reply.data) };
  }

  async fetchLinkPreview(url: string): Promise<LinkPreview | null> {
    return await this.ctx.transport.request({ type: 'fetchLinkPreview', url }) as LinkPreview | null;
  }
}

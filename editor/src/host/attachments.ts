import { t } from '../app/i18n';
import { toast } from './ui';
import { getHost } from './EditorHost';
import type { StoredFile } from './EditorHost';
import type { FileId, FileMeta } from '../core/model';

// the way the toasts here say that something went wrong
const FAILURE = { tone: 'error' } as const;

// a file bigger than this is not stored
export const MAX_FILE_BYTES = 1024 * 1024 * 100;

export function fileUrlNow(id: FileId): string | null {
  return getHost().fileUrl(id);
}

export async function fileUrl(id: FileId): Promise<string | null> {
  return fileUrlNow(id);
}

export function getFile(id: FileId): Promise<StoredFile | null> {
  return getHost().getFile(id);
}

const filesListeners = new Set<(paths: ReadonlySet<string>) => void>();

// `listener` hears which vault paths the host says changed under the open vault; the returned function stops it
export function onFilesChanged(listener: (paths: ReadonlySet<string>) => void): () => void {
  filesListeners.add(listener);
  return () => {
    filesListeners.delete(listener);
  };
}

export function notifyFilesChanged(paths: readonly string[]): void {
  const changed = new Set(paths);
  for (const listener of filesListeners) listener(changed);
}

// stores the files that fit under the cap and answers with what the vault made of them. Files over the cap are
// reported once and left out; a refusal of the host is reported too. The answer is empty in both cases, never an error.
export async function storeFiles(files: File[]): Promise<FileMeta[]> {
  const fitting = files.filter((file) => file.size <= MAX_FILE_BYTES);
  if (fitting.length < files.length) toast(t('toasts.filesTooLarge'), FAILURE);
  if (fitting.length === 0) return [];
  const stored = await getHost().storeFiles(fitting);
  if (stored.ok) return stored.value;
  toast(stored.error, FAILURE);
  return [];
}

// hands a stored file to the system's save dialog, under the name and type it was stored with
export async function downloadFile(id: FileId): Promise<void> {
  const stored = await getHost().getFile(id);
  if (stored === null) {
    toast(t('toasts.fileMissing'), FAILURE);
    return;
  }
  const { meta, data } = stored;
  getHost().saveFile(meta.name, data, meta.type);
}

export async function copyImageFile(id: FileId): Promise<void> {
  const copied = await getHost().copyImage(id).catch(() => false);
  toast(t(copied ? 'toasts.imageCopied' : 'toasts.couldNotCopyTheImage'), copied ? undefined : FAILURE);
}

const KIB = 1024;
const MIB = KIB * 1024;
const GIB = MIB * 1024;

// the size of a file for display. The units are binary although they are written KB, MB and GB
export function formatBytes(bytes: number): string {
  if (bytes < KIB) return `${bytes} B`;
  if (bytes < MIB) return `${Math.round(bytes / KIB)} KB`;
  if (bytes < GIB) return `${(bytes / MIB).toFixed(1)} MB`;
  return `${(bytes / GIB).toFixed(2)} GB`;
}

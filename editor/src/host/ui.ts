// The editor requests toasts and dialogs from the host (BRIDGE native UI).
import { getHost } from './EditorHost';
import type { Dialog, ToastOptions } from './EditorHost';

export type { Dialog };

export function openDialog(dialog: Dialog): void {
  getHost().openDialog(dialog);
}

export function toast(message: string, options: ToastOptions = {}): void {
  getHost().toast(message, options);
}

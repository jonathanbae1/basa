import type { Dialog, ToastOptions } from './EditorHost';
import type { HostContext } from './hostContext';

export class HostDialogs {
  constructor(private readonly ctx: HostContext) {}

  toast(message: string, options: ToastOptions): void {
    for (const tap of this.ctx.toastTaps) tap(message);
    const { action } = options;
    void this.ctx.transport.request({
      type: 'toast',
      message,
      tone: options.tone ?? 'info',
      ...(action ? { actionLabel: action.label } : {}),
    }).then((reply) => {
      if (!reply || typeof reply !== 'object' || !('action' in reply) || typeof reply.action !== 'boolean') {
        throw new Error('Invalid toast reply');
      }
      if (reply.action) action?.run();
    });
  }

  openDialog(dialog: Dialog): void {
    switch (dialog.kind) {
      case 'emoji': {
        const { kind, title, current, onPick } = dialog;
        void this.ctx.transport.request({ type: 'dialog', dialog: { kind, title, current } })
          .then((value) => {
            if (value !== null && typeof value !== 'string') throw new Error('Invalid emoji reply');
            onPick(value);
          });
        break;
      }
      case 'source': {
        const { kind, title, value, language, displayMode, onSave } = dialog;
        void this.ctx.transport.request({
          type: 'dialog',
          dialog: { kind, title, value, language, ...(displayMode === undefined ? {} : { displayMode }) },
        }).then((result) => {
          if (result !== null && typeof result !== 'string') throw new Error('Invalid source reply');
          if (result !== null) onSave(result);
        });
        break;
      }
      case 'math': {
        const { kind, value, block, onSave, onCancel } = dialog;
        void this.ctx.transport.request({ type: 'dialog', dialog: { kind, value, block } })
          .then((result) => {
            if (result === null) onCancel?.();
            else if (typeof result === 'string') onSave(result);
            else throw new Error('Invalid math reply');
          });
        break;
      }
      case 'confirm': {
        const { kind, title, body, confirmLabel, danger, onConfirm } = dialog;
        void this.ctx.transport.request({
          type: 'dialog',
          dialog: { kind, title, body, confirmLabel, ...(danger === undefined ? {} : { danger }) },
        }).then((result) => {
          if (result !== null && typeof result !== 'boolean') throw new Error('Invalid confirm reply');
          if (result === true) onConfirm();
        });
        break;
      }
    }
  }
}

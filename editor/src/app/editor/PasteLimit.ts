import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { MAX_INPUT_BYTES } from '../../core/loader';
import { toast } from '../../host/ui';

function refuseOversize(data: DataTransfer | null): boolean {
  if (!data) return false;
  const encoder = new TextEncoder();
  for (const type of ['text/plain', 'text/html']) {
    if (encoder.encode(data.getData(type)).byteLength > MAX_INPUT_BYTES) {
      toast(`Paste or drop exceeds the ${MAX_INPUT_BYTES} byte limit.`, { tone: 'error' });
      return true;
    }
  }
  return false;
}

export const pasteLimit = [Extension.create({
  name: 'pasteLimit',
  priority: 1000,
  addProseMirrorPlugins() {
    return [new Plugin({
      key: new PluginKey('pasteLimit'),
      props: {
        // DOM handlers run before ProseMirror parses clipboard or drop HTML into a slice.
        handleDOMEvents: {
          paste(_view, event) {
            if (!refuseOversize(event.clipboardData)) return false;
            event.preventDefault();
            return true;
          },
          drop(_view, event) {
            if (!refuseOversize(event.dataTransfer)) return false;
            event.preventDefault();
            return true;
          },
        },
        handlePaste(_view, event) { return refuseOversize(event.clipboardData); },
        handleDrop(_view, event) { return refuseOversize(event.dataTransfer); },
      },
    })];
  },
})];

import { Extension, InputRule } from '@tiptap/core';
import { getPreferences } from '../../host/preferences';

// Arrows, dashes and ellipses as they are typed. Smart quotes stay off: they change what Markdown and
// code paste back as. The input-rule plugin skips code blocks, inline code and open compositions, and
// Backspace right after a replacement restores what was typed. The preference is read on each rule
// so turning it off takes effect without a reload.
const rules: readonly (readonly [RegExp, string])[] = [
  // `<-` has already become `←` by the time `>` is typed, so the last stroke completes the pair
  [/←>$/, '↔'],
  [/->$/, '→'],
  [/<-$/, '←'],
  [/=>$/, '⇒'],
  [/\.\.\.$/, '…'],
  [/(?<!-)-- $/, '— '],
];

export const Typography = Extension.create({
  name: 'typography',
  addInputRules() {
    return rules.map(([find, replace]) => new InputRule({
      find,
      handler({ state, range }) {
        if (!getPreferences().typography) return null;
        state.tr.insertText(replace, range.from, range.to);
      },
    }));
  },
});

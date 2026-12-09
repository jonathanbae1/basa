// @vitest-environment happy-dom
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { describe, expect, it, vi } from 'vitest';
import { setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';
import { Button } from './Button';

describe('button node', () => {
  it('renders its label and never executes in read-only mode', () => {
    const executeAcknowledged = vi.fn();
    setHost({ executeAcknowledged, getPreferences: () => ({ locale: 'en' }) } as unknown as EditorHost);
    const element = document.createElement('div');
    const editor = new Editor({ element, editable: false, extensions: [StarterKit, Button], content: { type: 'doc', content: [{ type: 'button', attrs: { json: '{"label":"Go","actions":[{"do":"open","page":"[[P]]"}]}', valid: true } }] } });
    expect(element.textContent).toContain('Go');
    element.querySelector('button')!.click();
    expect(executeAcknowledged).not.toHaveBeenCalled();
    editor.destroy();
  });
});

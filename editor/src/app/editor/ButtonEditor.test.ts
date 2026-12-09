// @vitest-environment happy-dom
import { describe, expect, it, vi } from 'vitest';

const data = vi.hoisted(() => {
  const pages: Record<string, { id: string; kind?: string; title?: string; parentId: string | null; trashedAt: null; database?: object }> = {
    root: { id: 'root', kind: 'templates', parentId: null, trashedAt: null },
    db: { id: 'db', title: 'DB', parentId: null, trashedAt: null, database: {} },
    otherDb: { id: 'otherDb', title: 'Other', parentId: null, trashedAt: null, database: {} },
    page: { id: 'page', title: 'Page', parentId: null, trashedAt: null },
    pageTemplate: { id: 'pageTemplate', title: 'Page template', parentId: 'root', trashedAt: null },
    dbTemplate: { id: 'dbTemplate', title: 'DB template', parentId: 'root', trashedAt: null },
    otherTemplate: { id: 'otherTemplate', title: 'Other template', parentId: 'root', trashedAt: null },
    outside: { id: 'outside', title: 'Outside', parentId: null, trashedAt: null },
  };
  const paths: Record<string, string> = { db: 'DB.md', otherDb: 'Other.md', page: 'Page.md', pageTemplate: 'Templates/Page template.md', dbTemplate: 'Templates/DB template.md', otherTemplate: 'Templates/Other template.md', outside: 'Outside.md' };
  return { pages, paths };
});
vi.mock('../../host/workspace', () => ({ getState: () => ({ pages: data.pages }), pathOf: (id: string) => data.paths[id] ?? null }));
vi.mock('../components/TemplateStrip', () => ({ vaultPageTemplates: () => [data.pages.pageTemplate] }));
vi.mock('../../core/database', () => ({
  templateTitle: (page: { title: string }) => page.title,
  templatesOf: (_state: unknown, id: string) => id === 'db' ? [data.pages.dbTemplate, data.pages.outside] : [data.pages.otherTemplate],
}));
import { buttonEditor } from './ButtonEditor';

describe('button template picker', () => {
  it('offers page templates and only the selected database templates under Templates', () => {
    const pages = ['db', 'otherDb', 'page'].map(id => ({ id, title: data.pages[id]!.title ?? '', path: data.paths[id]! }));
    const panel = buttonEditor({ label: 'Go', actions: [{ do: 'add', into: '[[DB]]' }] }, () => pages, vi.fn());
    const options = () => [...panel.querySelector<HTMLSelectElement>('[aria-label="Template"]')!.options].map(option => option.textContent);
    expect(options()).toEqual(['None', 'Page template', 'DB template']);
    const destination = panel.querySelector<HTMLSelectElement>('[aria-label="Destination"]')!;
    destination.value = '[[Other]]'; destination.dispatchEvent(new Event('change'));
    expect(options()).toEqual(['None', 'Page template', 'Other template']);
    const next = panel.querySelector<HTMLSelectElement>('[aria-label="Destination"]')!;
    next.value = '[[Page]]'; next.dispatchEvent(new Event('change'));
    expect(options()).toEqual(['None', 'Page template']);
  });
});

// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { DatabaseDef } from '../../core/model';
import { openPage } from '../../host/router';
import { TemplateBanner } from './TemplateBanner';
import { byLabel, cleanup, click, createElement, mountDatabase, render } from './database/testkit';

vi.mock('../../host/router', () => ({ openPage: vi.fn() }));

afterEach(cleanup);

const database: DatabaseDef = { properties: [], views: [] };

describe('the template banner', () => {
  it('names the database as a link to it, and says what the template does', async () => {
    mountDatabase(database);
    const container = await render(createElement(TemplateBanner, { database: { id: 'db', database } }));
    const banner = byLabel('Template').textContent;
    expect(banner).toContain('Template in Jobs');
    expect(banner).toContain('New rows made from it get this page’s body and property values.');
    const link = container.querySelector<HTMLButtonElement>('.link-button')!;
    expect(link.textContent).toBe('Jobs');
    await click(link);
    expect(openPage).toHaveBeenCalledWith('db');
  });
});

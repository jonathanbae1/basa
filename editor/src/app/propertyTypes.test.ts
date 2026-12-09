import { act, createElement, useReducer } from 'react';
import { createRoot } from 'react-dom/client';
import type { Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EditorHost } from '../host/EditorHost';

// @vitest-environment happy-dom
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
let roots: Root[] = [];

// the module keeps one store for the life of the page, so each test loads a fresh one with its own host module
async function freshModule() {
  vi.resetModules();
  const { setHost: install } = await import('../host/EditorHost');
  const module = await import('./propertyTypes');
  const hostWith = (read: () => Promise<Record<string, string>>, write: (types: Record<string, string>) => Promise<void> = vi.fn(async () => {})) => {
    const host = { readPropertyTypes: vi.fn(read), writePropertyTypes: write };
    install(host as unknown as EditorHost);
    return host;
  };
  return { ...module, hostWith };
}

async function mount(usePropertyTypes: () => unknown, seen: unknown[]) {
  function Reader() {
    seen.push(usePropertyTypes());
    return null;
  }
  const root = createRoot(document.createElement('div'));
  roots.push(root);
  await act(async () => root.render(createElement(Reader)));
}

beforeEach(() => {
  roots = [];
});

afterEach(() => {
  for (const root of roots) act(() => root.unmount());
});

describe('usePropertyTypes', () => {
  it('starts empty, then holds what the host has, without the entries that are not one of the three types', async () => {
    const { usePropertyTypes, hostWith } = await freshModule();
    const host = hostWith(async () => ({ Status: 'select', Site: 'url', Notes: 'text', Odd: 'number', Worse: 'Select' }));
    const seen: unknown[] = [];
    await mount(usePropertyTypes, seen);
    expect(seen[0]).toEqual({});
    expect(seen.at(-1)).toEqual({ Status: 'select', Site: 'url', Notes: 'text' });
    // a second component reuses the read
    await mount(usePropertyTypes, []);
    expect(host.readPropertyTypes).toHaveBeenCalledTimes(1);
  });

  it('keeps one object until something changes', async () => {
    const { usePropertyTypes, hostWith } = await freshModule();
    hostWith(async () => ({ A: 'select' }));
    const seen: unknown[] = [];
    let rerender = () => {};
    function Reader() {
      const [, bump] = useReducer((count: number) => count + 1, 0);
      rerender = bump as () => void;
      seen.push(usePropertyTypes());
      return null;
    }
    const root = createRoot(document.createElement('div'));
    roots.push(root);
    await act(async () => root.render(createElement(Reader)));
    const settled = seen.at(-1);
    await act(async () => rerender());
    expect(seen.length).toBeGreaterThan(2);
    expect(seen.at(-1)).toBe(settled);
  });

  it('stays empty and says nothing when the read fails', async () => {
    const { usePropertyTypes, hostWith } = await freshModule();
    hostWith(async () => {
      throw new Error('no store');
    });
    const seen: unknown[] = [];
    await mount(usePropertyTypes, seen);
    expect(seen.at(-1)).toEqual({});
  });
});

describe('setPropertyType', () => {
  it('writes the whole map with the key set, and shows it to every component', async () => {
    const { setPropertyType, usePropertyTypes, hostWith } = await freshModule();
    const write = vi.fn(async () => {});
    hostWith(async () => ({ Status: 'select', Site: 'url' }), write);
    const seen: unknown[] = [];
    await mount(usePropertyTypes, seen);
    await act(async () => setPropertyType('Notes', 'text'));
    expect(write).toHaveBeenLastCalledWith({ Status: 'select', Site: 'url', Notes: 'text' });
    expect(seen.at(-1)).toEqual({ Status: 'select', Site: 'url', Notes: 'text' });
    await act(async () => setPropertyType('Status', null));
    expect(write).toHaveBeenLastCalledWith({ Site: 'url', Notes: 'text' });
  });

  it('writes also when nothing changes', async () => {
    const { setPropertyType, hostWith } = await freshModule();
    const write = vi.fn(async () => {});
    hostWith(async () => ({ Site: 'url' }), write);
    await setPropertyType('Site', 'url');
    await setPropertyType('Absent', null);
    expect(write).toHaveBeenCalledTimes(2);
    expect(write).toHaveBeenLastCalledWith({ Site: 'url' });
  });

  it('reads first when no component has, and a component that comes later sees the merged map', async () => {
    const { setPropertyType, usePropertyTypes, hostWith } = await freshModule();
    const write = vi.fn(async () => {});
    hostWith(async () => ({ A: 'select' }), write);
    await setPropertyType('B', 'url');
    expect(write).toHaveBeenCalledWith({ A: 'select', B: 'url' });
    const seen: unknown[] = [];
    await mount(usePropertyTypes, seen);
    expect(seen[0]).toEqual({ A: 'select', B: 'url' });
  });

  it('rejects with the error of a failed read and changes nothing', async () => {
    const { setPropertyType, hostWith } = await freshModule();
    const write = vi.fn(async () => {});
    hostWith(async () => {
      throw new Error('no store');
    }, write);
    await expect(setPropertyType('A', 'url')).rejects.toThrow('no store');
    expect(write).not.toHaveBeenCalled();
  });

  it('keeps the change when the write fails, and rejects', async () => {
    const { setPropertyType, usePropertyTypes, hostWith } = await freshModule();
    hostWith(
      async () => ({}),
      async () => {
        throw new Error('disk full');
      },
    );
    const seen: unknown[] = [];
    await mount(usePropertyTypes, seen);
    await act(async () => {
      await expect(setPropertyType('A', 'url')).rejects.toThrow('disk full');
    });
    expect(seen.at(-1)).toEqual({ A: 'url' });
  });
});

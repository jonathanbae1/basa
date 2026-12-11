import { describe, expect, it, vi } from 'vitest';
import { HostPrefs } from './hostPrefs';
import { DEFAULT_PREFERENCES } from './preferences';
import { hostContext } from './hostContext';
import { Dispatch } from '../bridge/dispatch';

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

describe('HostPrefs', () => {
  it('loads once, preserves edits made during loading, notifies and writes through', async () => {
    const preferences = deferred<unknown>();
    const request = vi.fn((message: Record<string, unknown>): Promise<unknown> => {
      if (message.type === 'preferences' && message.operation === 'get') return preferences.promise;
      if (message.type === 'propertyTypes') return Promise.resolve({ Status: 'select' });
      return Promise.resolve(null);
    });
    const host = new HostPrefs(hostContext({ request, post: vi.fn() }, new Dispatch(() => {})));
    const listener = vi.fn();
    const unsubscribe = host.subscribePreferences(listener);
    host.setPreferences({ theme: 'dark' });
    expect(host.getPreferences().theme).toBe('dark');
    preferences.resolve({ ...DEFAULT_PREFERENCES, font: 'serif', theme: 'light' });
    await preferences.promise;
    await Promise.resolve();
    expect(host.getPreferences()).toMatchObject({ font: 'serif', theme: 'dark' });
    expect(listener).toHaveBeenCalledTimes(2);
    expect(request).toHaveBeenCalledWith({ type: 'preferences', operation: 'set', patch: { theme: 'dark' } });
    unsubscribe();
    host.setPreferences({ font: 'mono' });
    expect(listener).toHaveBeenCalledTimes(2);
    expect(request.mock.calls.filter(([message]) => message.type === 'preferences' && message.operation === 'get')).toHaveLength(1);
  });

  it('reads property types once and writes through after loading', async () => {
    const types = deferred<unknown>();
    const request = vi.fn((message: Record<string, unknown>): Promise<unknown> => {
      if (message.type === 'propertyTypes' && message.operation === 'read') return types.promise;
      if (message.type === 'preferences') return Promise.resolve(DEFAULT_PREFERENCES);
      return Promise.resolve(null);
    });
    const host = new HostPrefs(hostContext({ request, post: vi.fn() }, new Dispatch(() => {})));
    const writing = host.writePropertyTypes({ Link: 'url' });
    types.resolve({ Status: 'select' });
    await writing;
    expect(await host.readPropertyTypes()).toEqual({ Link: 'url' });
    expect(request).toHaveBeenCalledWith({ type: 'propertyTypes', operation: 'write', types: { Link: 'url' } });
    expect(request.mock.calls.filter(([message]) => message.type === 'propertyTypes' && message.operation === 'read')).toHaveLength(1);
  });

  it('replaces the preferences with the values the shell pushes, over the defaults, and notifies', async () => {
    const request = vi.fn((message: Record<string, unknown>): Promise<unknown> => {
      if (message.type === 'preferences') return Promise.resolve({ ...DEFAULT_PREFERENCES, font: 'mono' });
      return Promise.resolve({});
    });
    const dispatch = new Dispatch(() => {});
    const host = new HostPrefs(hostContext({ request, post: vi.fn() }, dispatch));
    await Promise.resolve();
    await Promise.resolve();
    expect(host.getPreferences().font).toBe('mono');
    const listener = vi.fn();
    host.subscribePreferences(listener);
    dispatch.dispatch({ type: 'preferencesChanged', values: { theme: 'dark', accent: 'rose' } });
    // a key the shell does not store falls back to the default, it does not keep the earlier value
    expect(host.getPreferences()).toEqual({ ...DEFAULT_PREFERENCES, theme: 'dark', accent: 'rose' });
    expect(listener).toHaveBeenCalledTimes(1);
    expect(request.mock.calls.filter(([message]) => message.type === 'preferences' && message.operation === 'set')).toHaveLength(0);
  });

  it('keeps pushed values over a load that is still in flight', async () => {
    const preferences = deferred<unknown>();
    const request = vi.fn((message: Record<string, unknown>): Promise<unknown> =>
      message.type === 'preferences' ? preferences.promise : Promise.resolve({}));
    const dispatch = new Dispatch(() => {});
    const host = new HostPrefs(hostContext({ request, post: vi.fn() }, dispatch));
    dispatch.dispatch({ type: 'preferencesChanged', values: { ...DEFAULT_PREFERENCES, theme: 'dark' } });
    preferences.resolve({ ...DEFAULT_PREFERENCES, theme: 'light', font: 'serif' });
    await preferences.promise;
    await Promise.resolve();
    expect(host.getPreferences()).toMatchObject({ theme: 'dark', font: 'sans' });
  });
});

// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { youtubeEmbed, youtubeId } from './MediaEmbeds';
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import { audioSource, audioUrl, RawBlock } from './Extras';
import { getHost, setHost } from '../../host/EditorHost';
import type { EditorHost } from '../../host/EditorHost';


afterEach(() => {
  document.body.replaceChildren();
  vi.unstubAllGlobals();
  delete window.webkit;
});

it('posts play, geometry, open link, and removal messages', async () => {
  const postMessage = vi.fn();
  window.webkit = { messageHandlers: { basa: { postMessage } } };
  vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} });
  let callback: FrameRequestCallback | undefined;
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => { callback = cb; return 1; });
  vi.stubGlobal('cancelAnimationFrame', () => {});
  const dom = youtubeEmbed(document.createElement('div'), 'abcdefghijk');
  document.body.append(dom);
  let x = 10;
  dom.getBoundingClientRect = () => ({ x, y: 20, width: 300, height: 150, top: 20, left: x, right: x + 300, bottom: 170, toJSON: () => ({}) });
  const buttons = dom.querySelectorAll('button');
  buttons[0]!.click();
  expect(postMessage).toHaveBeenCalledWith({ type: 'embedFrame', embedId: expect.any(String), kind: 'youtube', videoId: 'abcdefghijk', rect: { x: 10, y: 20, width: 300, height: 150 }, playing: true });
  x = 30;
  window.dispatchEvent(new Event('scroll'));
  callback?.(0);
  expect(postMessage).toHaveBeenLastCalledWith(expect.objectContaining({ rect: { x: 30, y: 20, width: 300, height: 150 }, playing: true }));
  buttons[1]!.click();
  expect(postMessage).toHaveBeenLastCalledWith({ type: 'openLink', href: 'https://www.youtube.com/watch?v=abcdefghijk' });
  dom.remove();
  await Promise.resolve();
  expect(postMessage).toHaveBeenLastCalledWith(expect.objectContaining({ rect: null, playing: false }));
});
describe('media parsing', () => {
  it('recognises YouTube watch, shorts and short links', () => {
    for (const url of ['https://www.youtube.com/watch?v=abcdefghijk', 'https://youtube.com/shorts/abcdefghijk', 'https://youtu.be/abcdefghijk']) expect(youtubeId(url)).toBe('abcdefghijk');
  });
  it('accepts only a single audio element', () => {
    expect(audioSource('<audio src="./song.mp3"></audio>')).toBe('./song.mp3');
    expect(audioSource('<audio src="./song.mp3"></audio><p>other</p>')).toBeNull();
    expect(audioSource('<video src="./song.mp3"></video>')).toBeNull();
  });
});

describe('audio player of a raw block with a relative path', () => {
  const original = getHost();
  afterEach(() => setHost(original));
  const host = (page: string | null) => setHost(Object.assign(Object.create(original) as EditorHost, {
    fileUrl: (id: string) => `basa://files/${id}`,
    currentPageId: () => page,
  }));

  it('resolves bare, ./ and ../ vault paths and refuses URLs and absolute paths', () => {
    host(null);
    expect(audioUrl('test-audio.m4a')).toBe('basa://files/test-audio.m4a');
    expect(audioUrl('./sounds/a.mp3')).toBe('basa://files/sounds/a.mp3');
    expect(audioUrl('../a.mp3')).toBeNull();
    for (const src of ['', 'https://example.com/a.mp3', 'file:///a.mp3', 'data:audio/mp3;base64,AA', '//example.com/a.mp3', '/etc/a.mp3', 'C:/a.mp3']) {
      expect(audioUrl(src), src).toBeNull();
    }
  });

  it('shows a metadata-preloading player for the fixture line and plain text for a remote one', () => {
    host(null);
    const editor = new Editor({
      element: document.createElement('div'),
      extensions: [StarterKit, RawBlock],
      content: { type: 'doc', content: [
        { type: 'rawBlock', attrs: { text: '<audio controls src="test-audio.m4a"></audio>' } },
        { type: 'rawBlock', attrs: { text: '<audio controls src="https://example.com/a.mp3"></audio>' } },
      ] },
    });
    const players = editor.view.dom.querySelectorAll('audio');
    expect(players).toHaveLength(1);
    expect(players[0]!.getAttribute('src')).toBe('basa://files/test-audio.m4a');
    expect(players[0]!.preload).toBe('metadata');
    expect(editor.view.dom.querySelectorAll('.raw-block pre')).toHaveLength(1);
    editor.destroy();
  });
});

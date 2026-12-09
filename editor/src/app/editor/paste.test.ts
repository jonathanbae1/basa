import { describe, expect, it } from 'vitest';
import { pastedKind } from './PasteMenu';

type Kind = 'link' | 'local' | 'picture' | 'youtube' | null;

// every address of a group has to be told apart in the same way; the failing address is named in the message
const groups: [Kind, string[]][] = [
  ['youtube', [
    'https://youtu.be/abcdefghijk',
    'https://www.youtube.com/watch?v=abcdefghijk',
  ]],
  ['picture', [
    'https://ex.test/a.png', 'https://ex.test/a.JPG', 'https://ex.test/dir/a.jpeg', 'https://ex.test/a.gif',
    'https://ex.test/a.webp', 'https://ex.test/a.svg', 'https://ex.test/a.avif', 'https://ex.test/a.bmp',
    'http://ex.test/a.png?width=40',
  ]],
  ['link', [
    'https://ex.test', 'https://ex.test/page', 'https://ex.test/a.png#frag', 'https://ex.test/a.ico',
    'https://ex.test/a.heic', 'https://', 'HTTP://EX.TEST/page',
  ]],
  ['local', [
    '/home/me/Videos/talk.mp4', 'C:\\Users\\me\\Music\\song.mp3', 'c:/Users/me/clip.webm', 'file:///home/me/clip.webm',
    '/a.png',
  ]],
  [null, [
    '', ' https://ex.test/a.png ', 'https://ex.test/a b.png', 'mailto:me@ex.test', 'ftp://ex.test/a.png',
    'www.ex.test', 'two words', 'plain', 'C:a.mp4', './a.mp3', '\\\\host\\a.mp4', '/my movie.mp4',
    '/a.pdf', '/a.html', '/home/me/notes.txt', '//ex.test/a.png',
  ]],
];

describe('pasting a link', () => {
  it('knows what a pasted address could be', () => {
    for (const [kind, addresses] of groups) {
      for (const address of addresses) expect(pastedKind(address), JSON.stringify(address)).toBe(kind);
    }
  });
});

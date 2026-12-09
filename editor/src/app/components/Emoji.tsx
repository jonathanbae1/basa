import { EMOJI_FILES } from 'virtual:basa-emoji';

// the file of an emoji image, named after the code points of the emoji in lower case hexadecimal; null when the build
// has no image for it, and the system's own glyph is drawn instead
export function emojiSrc(emoji: string): string | null {
  const name = Array.from(emoji, (character) => character.codePointAt(0)!.toString(16)).join('-');
  return EMOJI_FILES.has(name) ? `./emoji/${name}.webp` : null;
}

// an emoji, or any text a page uses as its icon, as an image when there is one
export function Emoji({ emoji, className }: { emoji: string; className?: string }) {
  const image = emojiSrc(emoji);
  if (image === null) return <span className={className ? `emoji-text ${className}` : 'emoji-text'}>{emoji}</span>;
  return (
    <img
      className={className ? `emoji-img ${className}` : 'emoji-img'}
      alt={emoji}
      draggable={false}
      loading="lazy"
      decoding="async"
      src={image}
    />
  );
}

// the same drawing as a DOM element, for the node views of the editor that are not React components
export function emojiElement(emoji: string): HTMLElement {
  const file = emojiSrc(emoji);
  if (file === null) {
    const text = document.createElement('span');
    text.className = 'emoji-text';
    text.textContent = emoji;
    return text;
  }
  const picture = document.createElement('img');
  picture.className = 'emoji-img';
  picture.src = file;
  picture.alt = emoji;
  picture.draggable = false;
  return picture;
}

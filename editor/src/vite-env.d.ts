/// <reference types="vite/client" />

declare module 'virtual:basa-emoji' {
  // file names of the bundled emoji images, lower case code points joined by dashes
  export const EMOJI_FILES: Set<string>;
}

declare module 'virtual:basa-code-languages' {
  // the languages lowlight's `common` set highlights, sorted
  export const CODE_LANGUAGES: string[];
}

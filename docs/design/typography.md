# Basa typography · 글꼴 비교

[Open the specimen](typography.html) from a local HTTP server, not a `file:` URL. From the repository root, with the editor dependencies installed (`cd editor && npm ci` in a separate shell):

```sh
python3 -m http.server 8176 --bind 127.0.0.1
```

Visit <http://127.0.0.1:8176/docs/design/typography.html>. The page reads the editor’s [tokens](../../editor/src/app/styles/tokens.css) and local font files. No app build, workspace or external font service is needed. Compare the same walk in daylight and dark mode. At 760 px and below the samples stack. Check the line endings around **잠수교 북단**, the weight of `Vol. 2` next to Hangul, and the times in the table. Toggle a task to compare the strike against each face. Changes last only until reload.

## Pairings

**A (default): Inter Variable + Pretendard.** Keep the Latin face already used by the editor. The Hangul subset of [Pretendard Variable 1.3.9](https://github.com/orioncactus/pretendard/tree/v1.3.9) is named Basa Sans KR. For code, [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) pairs with Basa Mono KR, a subset of [D2Coding 1.4.0](https://github.com/naver/d2-coding-font/releases/tag/VER1.4.0). [Inter](https://github.com/rsms/inter) and JetBrains Mono use the editor’s Fontsource variable Latin files. Serif pages retain Libron and RIDI Batang.

**B (comparison only): Noto Sans + Noto Sans KR.** Both scripts come from the Noto family. The [Latin source](https://github.com/google/fonts/tree/main/ofl/notosans) is limited to basic Latin, Latin-1 and punctuation here. The [Korean source](https://github.com/google/fonts/tree/main/ofl/notosanskr) supplies syllables and jamo. The specimen files stay outside the app; their SIL Open Font License 1.1 notices are [Noto Sans](specimen/NotoSans.txt) and [Noto Sans KR](specimen/NotoSansKR.txt). The default stacks also use a separate small jamo subset of Noto Sans KR, named Basa Jamo. See the [editor notices](../../editor/public/licenses/) for bundled fonts.

## Reading scale

| Role | Size / line height | Weight |
| --- | --- | --- |
| Home greeting | 24 px / 1.45 | 600 |
| Pane heading | 20 px / 1.45 | 600 |
| Card value and section heading | 17 px / 1.45 | 600 |
| Pane content, menus and board | 14 px / 1.45 | 400; labels 500 |
| Sidebar, tabs and secondary labels | 13 px / 1.45 | 400; selected 600 |
| Compact hints and counters | 12 px / 1.45 | 500 |
| Sans paragraph | 16 px / 1.72 | 400; strong 650 |
| Page title | 32 px / 1.25 (28–32 px on narrow screens) | 600 |
| Headings 1–6 | 1.72, 1.36, 1.13, 1, 0.92, 0.85 × page size / 1.36 | 700 in sans |
| Table body | 14.4 px / 1.5 | 400 |

Keep mixed lines and Korean at normal tracking, including titles. Use `word-break: keep-all` for Korean and `overflow-wrap: anywhere` when a single token exceeds the measure. The sample includes compatibility jamo, decomposed text and a precomposed syllable. Rendering those strings is not an IME test: in the editor, compose `한글`, accept it once, and check the candidate underline and caret in both themes.

The desktop shell also ships Medium, SemiBold and Bold instances of the bundled Inter variable face. This lets native family matching select a real weight rather than drawing every label at Regular. The editor uses the variable face directly. The same [Inter OFL notice](../../editor/public/licenses/inter.txt) covers the instances.

## WOFF2 file sizes

The Korean subsets keep all 11,172 modern Hangul syllables in the sans and mono faces without bundling full CJK fonts. Basa Jamo covers conjoining, compatibility and extended jamo plus tone marks.

| Files | Bytes |
| --- | ---: |
| Existing Inter + JetBrains Mono Latin | 48,256 + 40,404 |
| Pretendard + D2Coding + Jamo | 1,703,544 + 265,584 + 101,128 |
| **Added editor font assets** | **2,070,256** |
| Noto Sans + Noto Sans KR (docs only) | 86,776 + 1,168,008 |

These are compressed font file sizes, not an installer delta or a first-paint transfer measurement. Existing editor serif files are unchanged. The desktop Settings preview also registers Libron Regular (249,372 bytes) and RIDI Batang (1,453,424 bytes) as native faces from those same sources.

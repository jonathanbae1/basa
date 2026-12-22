# Basa interface audit

The baseline uses a disposable desktop workspace and the built editor with the fixture host. No personal documents, credentials or live calendars appear in the captures. The Mac app owns navigation, Tasks, Calendar, Settings, search and review. The React and TipTap editor owns the document, page heading and database views. AppKit hosts the editor and forwards input. The web captures at 390 × 844 test narrow layout, not the iPhone client. No current Swift application target was present for a simulator build.

## Baseline evidence

Each sheet pairs light and dark. The editor run produced 42 scenes per size per theme, including both populated and empty databases. The fixture host returned an invalid toast acknowledgement twice per size. That is a harness failure, not evidence of a production error. Initial editor output: 11,267,789 bytes total, 1,340,592 bytes of first-paint scripts and styles, 2,489,959 bytes of WebAssembly.

| Editor | Narrow | Wide |
|---|---|---|
| Text, composition, focus, table and board | [390](before/editor-390-1.webp) | [1400](before/editor-1400-1.webp) |
| List, gallery, calendar, chart, timeline and properties | [390](before/editor-390-2.webp) | [1400](before/editor-1400-2.webp) |
| Pickers, slash commands, Find, block menu and new page | [390](before/editor-390-3.webp) | [1400](before/editor-1400-3.webp) |

The desktop run produced 32 captures per size and appearance. Editor and local HTML content are captured as separate web-view layers; black regions in the shell layer are transparent cutouts. The baseline `calendar-day` is navigation to a date, not a time-grid day view. A single Korean input sequence in the Mac web view committed `한글` without duplication.

| Desktop | 920 × 620 | 1440 × 900 |
|---|---|---|
| Date navigation, Calendar, Files, Graph, History, Home | [Small](before/desktop-small-1.webp) | [Large](before/desktop-large-1.webp) |
| HTML document, Inbox, review and personal tasks | [Small](before/desktop-small-2.webp) | [Large](before/desktop-large-2.webp) |
| Document, commands, search, About and Agents | [Small](before/desktop-small-3.webp) | [Large](before/desktop-large-3.webp) |
| Appearance, Calendar, Editor, Files, General, Hotkeys | [Small](before/desktop-small-4.webp) | [Large](before/desktop-large-4.webp) |
| Sync, Templates, tags, page tasks and gallery | [Small](before/desktop-small-5.webp) | [Large](before/desktop-large-5.webp) |
| Trash and onboarding | [Small](before/desktop-small-6.webp) | [Large](before/desktop-large-6.webp) |

[Foundation comparisons](foundation/) use the same sizes and appearances. Opaque strips cover local folder paths in Welcome, Agents and Files. They are redactions, not controls. The development host now acknowledges toast actions; the second web run captured all 168 scenes without the earlier reply error.

## Findings and acceptance criteria

P1 prevents a task or risks a mistaken action. P2 adds avoidable work or obscures state. P3 is a consistency issue. Observations below combine the rendered screens with source inspection. Keyboard paths marked for testing are not claims that a device was tested.

| Priority | Surface | Problem and expected behavior |
|---|---|---|
| P1 | Typography and input | The sans and code stacks have no bundled Korean face. Headings tighten Hangul along with Latin. At narrow widths the mixed title splits mid-word. Use script-specific fallback, neutral tracking and Korean word boundaries, with an escape for long tokens. The desktop composition probe committed 한글 once; Chromium preedit was pale on yellow in dark mode. Do not intercept composition keys or replace the live editor on a theme change. |
| P2 | Shared surfaces | Native dark content uses a different ground and secondary text from the editor. Menu elevation, radius and accents drift across the boundary. Source the same roles in both and preserve custom theme overrides. |
| P2 | Motion | Editor tokens currently span 100–420 ms and the page-task check holds for 600 ms. Keep interactive feedback within 120–240 ms, never delay a write, and finish immediately under reduced motion. |
| P1 | My tasks | At compact size the empty pane shows two inputs with no groups or dates. The title opens details but there is no keyboard row cursor, drop target, schedule gesture or saved database query. Separate capture and filter, show counts and dates, support arrow navigation, completion, scheduling and opening without a pointer. Preserve selection by task ID. |
| P2 | Page tasks | A second Tasks title repeats the parent title. Long task names compete with tags and dates. Keep source navigation, priority and status in context; distinguish no results from no indexed tasks. |
| P1 | Calendar | Month cells truncate event titles. A day with many entries needs an accessible overflow action. Week and Agenda do not offer a timed day. Expose today, current time and separately switchable sources. Do not confuse hidden calendars, failed access and a genuinely empty day. Shift+Tab currently wraps to the first control in the event panel. |
| P1 | Sync | The panel assumes a remote server and does not distinguish a local-only workspace from this computer serving it. Testing a URL currently means saving it. Show the active mode, last successful transfer and what is safe locally. Require confirmation for changes, never expose secrets in status or logs, and keep the local workspace. |
| P2 | Home and sidebar | Summary tiles wrap unevenly; recent titles lose parent context. Sidebar labels and tabs truncate. Make a first action visible when there are no recents and expose full path and keyboard focus. Preserve existing tree shortcuts and the full-width workspace switcher. |
| P2 | Search and command palette | A pending query and an empty result are hard to distinguish. Give failures Retry and empty queries a clear action. Enter during Korean composition must not activate the first result. |
| P2 | Inbox, history and diffs | The empty Inbox has no next action; cleared and never-used need different guidance. Long source paths truncate before comparison. Preserve revision selection on retry and make the file identity available before recovery. |
| P2 | Welcome, import, files, source | Long recent paths and short heights compete with the primary action. A source read error leaves no retry. Keep destination visible, show a useful empty state, put Retry next to the failure, and clear filters in place. |
| P2 | Tags, trash, templates and graph | An empty graph resembles a rendering failure. No tags does not explain how to create one. A truncated trash path can hide which duplicate will be removed. Distinguish empty and failed loads and preserve safe confirmation. Keep template starters available. |
| P2 | Settings: General, Editor, Appearance | A fixed rail squeezes horizontal choices. The selected theme name truncates, and the font setting lacks a mixed-script comparison. Stack narrow controls and show active appearance overrides. |
| P2 | Settings: Files & links, Templates, Calendar | Unavailable actions look like disabled choices. A pending schedule looks off; full paths and calendar names truncate. Distinguish loading from unavailable and expose the recovery action without hiding local sources. |
| P2 | Settings: Agents, Hotkeys, About | A grants-path failure can look like no workspace. Long key chords and expanded notices compete with the rail. Distinguish the error, wrap shortcuts, and preserve keyboard focus on disclosure. |
| P1 | Editor overlays and attachments | At 390 px the emoji panel clips Remove and the last column; the slash footer crowds its options. Remote images show a broken icon over alt text. Fit menus to the viewport, keep keyboard selection visible and give failed media a single action. |
| P2 | Page heading and properties | Title dominates the first heading, placeholder text is very faint, and narrow property labels truncate. Reduce the competing whitespace and provide full labels without losing the existing page font and width controls. |
| P2 | Table and board | The fixture table spans 6,416 px in 1,165 px. Board content spans 1,398 px, and metadata overwhelms the title. Preserve horizontal scrolling while keeping identifying columns and focus discoverable. |
| P2 | List and gallery | The list exceeds its container by 8 px. Long titles collapse among unlabelled metadata; absent covers leave blank rectangles. Give names a dedicated row, and omit missing previews. |
| P1 | Database calendar, chart and timeline | Six same-day items expand a week. A 590 px chart in 315 px hides counts; a 772 px timeline in 313 px loses its bars behind the title rail. Fit labels and counts, collapse overflow, and expose full dates on focus. Empty views need a visible create action. |

## Results and evidence

The [type specimen](typography.md), [task groups](tasks/after.webp), [calendar navigation](calendar/navigation.webp),
[sync choices](sync/choices.webp) and [display blocks](rich-blocks/after-narrow.webp) show the main changes.
The desktop keeps page checkboxes separate from personal tasks. Calendar uses local wall time, leaves daily note
identities alone and preserves the length of date ranges on moves. Sync distinguishes a stopped client from a
local listener; enabling the host explicitly discloses Git and missing page IDs. The editor loads charts and
timelines on demand rather than charging every plain-text page for those layouts.

The sheets below pair light and dark before and after the final pass. Each desktop group includes 920 × 620 and
1440 × 900 captures, each browser group 390 × 844 and 1400 × 900. Inactive native web-view cutouts are black;
the separately captured web view shows the content. The Agents comparison uses the earlier baseline because
an accessibility request immediately following a modal dismissal initially captured the preceding Sync frame.
Local paths are masked. The [font preview](sweep/type-preview.webp) shows all three choices in Settings.

| Surface | Before | After |
|---|---|---|
| Home, welcome, commands, search and Inbox | [small](sweep/before/desktop-small-1.webp) · [large](sweep/before/desktop-large-1.webp) | [small](sweep/after/desktop-small-1.webp) · [large](sweep/after/desktop-large-1.webp) |
| History, files, templates, graph, tags and trash | [small](sweep/before/desktop-small-2.webp) · [large](sweep/before/desktop-large-2.webp) | [small](sweep/after/desktop-small-2.webp) · [large](sweep/after/desktop-large-2.webp) |
| General, editor, appearance, calendar, files and templates | [small](sweep/before/desktop-small-3.webp) · [large](sweep/before/desktop-large-3.webp) | [small](sweep/after/desktop-small-3.webp) · [large](sweep/after/desktop-large-3.webp) |
| Agents, hotkeys, About, Sync and both task lists | [small](sweep/before/desktop-small-4.webp) · [large](sweep/before/desktop-large-4.webp) | [small](sweep/after/desktop-small-4.webp) · [large](sweep/after/desktop-large-4.webp) |
| Month, week, day, page and run review | [small](sweep/before/desktop-small-5.webp) · [large](sweep/before/desktop-large-5.webp) | [small](sweep/after/desktop-small-5.webp) · [large](sweep/after/desktop-large-5.webp) |
| Date navigation, HTML, task form, tag and mini-month | [small](sweep/before/desktop-small-6.webp) · [large](sweep/before/desktop-large-6.webp) | [small](sweep/after/desktop-small-6.webp) · [large](sweep/after/desktop-large-6.webp) |
| Header, properties, long text, input, blank and focus | [390](sweep/before/editor-390-1.webp) · [1400](sweep/before/editor-1400-1.webp) | [390](sweep/after/editor-390-1.webp) · [1400](sweep/after/editor-1400-1.webp) |
| Emoji, Find, slash, block menu, property picker and remote images | [390](sweep/before/editor-390-2.webp) · [1400](sweep/before/editor-1400-2.webp) | [390](sweep/after/editor-390-2.webp) · [1400](sweep/after/editor-1400-2.webp) |
| Table, board, list, gallery, calendar and timeline | [390](sweep/before/editor-390-3.webp) · [1400](sweep/before/editor-1400-3.webp) | [390](sweep/after/editor-390-3.webp) · [1400](sweep/after/editor-1400-3.webp) |
| Chart and empty layouts | [390](sweep/before/editor-390-4.webp) · [1400](sweep/before/editor-1400-4.webp) | [390](sweep/after/editor-390-4.webp) · [1400](sweep/after/editor-1400-4.webp) |
| Callouts, columns, details, code and rule | [390](sweep/before/editor-390-5.webp) · [1400](sweep/before/editor-1400-5.webp) | [390](sweep/after/editor-390-5.webp) · [1400](sweep/after/editor-1400-5.webp) |
| Footnote, image, links, video, tasks and import | [390](sweep/before/editor-390-6.webp) · [1400](sweep/before/editor-1400-6.webp) | [390](sweep/after/editor-390-6.webp) · [1400](sweep/after/editor-1400-6.webp) |
| Quote, table, links, date menu, empty gallery and list | [390](sweep/before/editor-390-7.webp) · [1400](sweep/before/editor-1400-7.webp) | [390](sweep/after/editor-390-7.webp) · [1400](sweep/after/editor-1400-7.webp) |

### Verified scope and remaining checks

- [WebKit marked text](sweep/composition.webp) shows the actual Mac editor while AppKit is composing Hangul.
  A selected syllable pair was replaced and committed once, with the same surrounding document. The formatting
  toolbar no longer covers the title while composing. The native palette also kept its marked text through Tab
  and Enter. Chromium's synthetic input still paints a yellow composition background in dark mode; it is not
  the underline observed in the Mac app. Check native input and font fallback on Windows and Linux separately.
- A reduced-motion pass checked the sidebar transition and the embedded editor's computed transition duration.
  The screen sheets capture settled states, not a proof of animation timing or of every error branch.
- Empty collections have separate fixtures. The transfer and review probes exercise conflict recovery, undo,
  blocked calendar access, and a stale file. A live Apple account, an external HTTPS proxy and physical phone
  pairing were not used. The iPhone client still needs a build target before Dynamic Type, raw-block display,
  or QR import can be checked. The QR payload is local JSON containing `url` and `token`.
- The release decision is whether timed child pages need first-class time metadata. Today a timed page is a
  normal child of a daily note with the time in its title. Database date ranges remain civil days; daily-note
  identity never moves. An agent run is matched by exact writer and time window, not a stored run identifier.
- Total editor output is 13,426,147 bytes, including 2,523,249 bytes of WebAssembly. First-paint JavaScript and
  CSS total 1,341,526 bytes, 934 bytes above the initial baseline. Chart and timeline styles travel with those
  layouts. No size limit was relaxed for the final pass.

## Checks for each change

Use the same fixture, dimensions and appearance for comparisons. Check initial, populated, filtered-empty and failed reads separately; static controls do not need artificial loading spinners. Check Tab and Shift+Tab, Escape and focus return, pointer hover, keyboard-only activation, reduced motion, a long unbroken title, and Korean composition without double submission. For data changes verify the reopened file and competing edits as well as the visible result.

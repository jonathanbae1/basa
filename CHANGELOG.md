# Changelog

What changes in each release of Basa. Versions follow [Semantic Versioning](https://semver.org); while the version
is below 1.0, a minor version may change the agent tools or the workspace format, and its notes say how older workspaces and
agents keep working.

## [0.3.5]

Auto-numbered database IDs, agent database tools, Windows background sync and CLI setup, and editor and assistant hardening.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.3.5.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.3.5.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Quit Basa before updating. Run `chmod +x Basa-Linux-0.3.5-x86_64.AppImage`
  and launch the AppImage. For an application menu entry, extract `Basa-Linux-0.3.5-x86_64.tar.gz` and run
  `./install.sh` inside the extracted folder.
- **Command line:** The three `basa-v0.3.5-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all seven downloads.

### New

- **Database ID properties and Roadmap starter.** Add an `ID` property with an optional prefix (such as `BASA-1`) that
  auto-numbers new rows, duplicated rows and template instances. A new **Roadmap** starter ships with Board, Timeline,
  Table and List views.
- **Windows background sync and CLI setup.** Closing the window on Windows can keep Basa running in the system tray,
  start at sign-in and focus the existing window on relaunch. **Settings → Agents** now installs the `basa` command-line
  tool and connects Claude Code, Codex, Claude Desktop and Cursor on Windows.
- **Desktop Inbox block summaries.** Changes to status, source, stats, timeline, chart and agent-run blocks show a
  one-line summary in Inbox diffs instead of raw block settings.
- **CLI version command.** `basa --version`, `basa -V` and `basa version` print the installed version.

### Better and fixed

- **Repeating tasks and reminders.** Monthly and yearly tasks scheduled on the 29th–31st return to their original day
  after shorter months, and "1 day before" reminders keep the same local clock time across daylight-saving changes.
- **Assistant safety and stability.** Direct-save mode now requires review if a proposed edit echoes JSON from a page
  or lookup result. Short-window local models (4,096 tokens) fit requests within budget, and stopping mid-stream halts
  delivery and cleans up agent subprocesses.
- **Editor polish.** Right-clicking anywhere in the editor no longer opens the web engine's native menu, `↔` renders as
  a monochrome text glyph, the remaining database select menus use Basa's own `Select`, US "Color" spelling is used
  throughout, and long WAV recordings over 10 minutes or 50 MB draw waveforms via bounded streaming reads.
- **Compact search index.** The local search index uses compressed manifests and binary postings so 10,000-page
  workspaces stay under the 2 MiB budget.

### Format and compatibility

- Devices running Basa 0.3.4 or earlier cannot load **My Tasks** while a task file carries `repeat_day` (written only
  when a 29th–31st monthly or yearly date is shortened for a shorter month) and do not recognize the new `id` property
  type. Update all devices to 0.3.5 before using those features across synced workspaces.
- The iPhone and Android apps are available **from source only** in this release. There are no mobile installers in
  0.3.5.

### For agents

- New `create_database` tool (`basa db create`).
- `add_property` now creates `id`, `relation`, `subItems` and `dependencies` properties.
- `save_view` accepts `sub_group` for board lanes.

## [0.3.4]

An early Android app, and an assistant that shows what it read and lets you undo what it changed.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.3.4.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.3.4.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Quit Basa before updating. Run `chmod +x Basa-Linux-0.3.4-x86_64.AppImage`
  and launch the AppImage. For an application menu entry, extract `Basa-Linux-0.3.4-x86_64.tar.gz` and run
  `./install.sh` inside the extracted folder.
- **Android 12 or later (64-bit ARM), early version:** Open `Basa-Android-0.3.4.apk` on the phone and allow the
  installation. It installs over the 0.3.3 prototype. Back up your notes or start with a test workspace. For an
  x86_64 emulator, use `Basa-Android-0.3.4-x86_64.apk`.
- **Command line:** The three `basa-v0.3.4-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all nine downloads.

### New

- **Android app, early version.** Write and edit pages, use databases, tasks, reminders, calendar and search, sync with your
  hub, ask the assistant, and turn meetings into notes on the phone. The hub needs an HTTPS address. Tell us what breaks,
  with your phone model and Android version, in [#156](https://github.com/jonathanbae1/basa/issues/156).
- **Assistant.** An answer shows what the assistant is doing while it works and which pages it read. You choose whether it
  may search the workspace, read the open page or use earlier conversations. Unsent messages are kept as drafts.
- **Move to Trash and restore.** The assistant can suggest moving a page to the Trash. Nothing moves until you accept, and
  you can restore the page from Inbox.
- **Dates on the desktop.** Tasks and events open a calendar with shortcuts, and read phrases such as "friday 3pm" or
  "in 10 minutes". A time at the end of a new task's title sets its time.

### Better and fixed

- **Meeting notes.** The start time in milliseconds no longer shows as a property of the page. The file keeps it.

### Format and compatibility

- The page file format and sync are unchanged. Devices on 0.3.3 and this version work together.
- Finished assistant conversations are carried over. They stay on the device and are not synced.
- The Android app is distributed under GPL-3.0-or-later because it includes TinyASR. The rest of Basa stays under Apache-2.0.
- The iPhone app is available **from source only** for iOS 26 or later. There is no iPhone installer in
  this release.

### For agents

- `basa page search-passages` takes `--ranking relevance`, which uses a local index. `basa doctor --search-index` shows,
  clears or rebuilds it. The default ranking is unchanged.

## [0.3.3]

Load the models of Codex and Claude Code, keep typing after a click beside the text, and sync and edit with fewer ways to lose work.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.3.3.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.3.3.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Quit Basa before updating. Run `chmod +x Basa-Linux-0.3.3-x86_64.AppImage`
  and launch the AppImage. For an application menu entry, extract `Basa-Linux-0.3.3-x86_64.tar.gz` and run
  `./install.sh` inside the extracted folder.
- **Command line:** The three `basa-v0.3.3-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all seven downloads.

### New

- **Model lists for Codex and Claude Code.** In **Settings → Assistant**, **Load Models** now lists the models your
  installed Codex or Claude Code offers. If a list cannot be loaded, Basa says why, and you can still type a model name.

### Better and fixed

- **Typing.** What you type after clicking between the title and the text, or on the page under the text, is no longer lost.
- **Input methods.** Pressing Escape while composing Korean or other text no longer closes the block form you are typing in.
- **Editor menus.** The up arrow moves up in the paste menu, and slash search follows a language change.
- **Sync.** A hub that is reset during a sync no longer causes pages on your device to be deleted. A hub address that
  carries credentials to disguise another server is refused, and a file name that ends in an emoji no longer stops the hub.
- **Attachments and imports.** A new file no longer replaces one whose name the disk treats as the same, such as another
  spelling of an accented or Korean name.
- **Trash.** A page and its subpages stay together in the trash, so restoring brings back both.
- **Databases.** Changing only the capitalization of a property's name keeps its values. Formulas compare a date with a
  time and a date without one by day, and report a date out of range.
- **Charts.** Radar charts draw negative values to scale.
- **Assistant.** The Claude API model list is no longer cut off after 20 models.
- **iPhone, from source.** Native navigation and tab bar, and folder pages with drawn covers. A meeting stays open when its
  file cannot be saved.

### Format and compatibility

- The page file format and sync are unchanged. Devices on 0.3.2 and this version work together.
- The iPhone app is available **from source only** for iOS 26 or later. There is no iPhone installer in
  this release.

### For agents

- `basa link` exits with code 4 when a page is not found, as documented. It returned 2 before, so check scripts that
  test for 2.
- A batch of `todays_note` calls whose notes already exist reports `noop: true`.
- A rename checks its base revision while it holds the workspace lock, so a change made in between is refused, not overwritten.

## [0.3.2]

Choose what the assistant may read and change, trace meeting notes to their source, and let agents read parts of a workspace.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.3.2.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.3.2.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Quit Basa before updating. Run `chmod +x Basa-Linux-0.3.2-x86_64.AppImage`
  and launch the AppImage. For an application menu entry, extract `Basa-Linux-0.3.2-x86_64.tar.gz` and run
  `./install.sh` inside the extracted folder.
- **Command line:** The three `basa-v0.3.2-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all seven downloads.

### New

- **An assistant that stays within what you choose.** New conversations start with answers only and without workspace
  search. Allow edits or workspace search when you want them. On desktop, you can also connect chosen pages with their
  subpages, and taking away a page or a permission stops a running question before anything more is sent. The
  assistant can also suggest moves and renames for you to review.
- **Home on desktop.** Planner, notebook and charts sit in a layout you arrange. Folder pages have drawn covers
  and their own layout.
- **Meeting notes that lead back to the transcript.** On desktop and iPhone, open the transcript line a point came from
  in notes made with this version. You can also correct a line's wording or speaker.
- **Two new desktop themes.** Banana Smoothie and Seoul Blossom, in **Settings → Appearance → Color theme**.
- **Editor.** A smoother caret, and database filter choices in the app's own menus.
- **Counts and parts of pages for command-line and MCP agents.** Five read-only tools answer with counts and
  parts of pages instead of whole pages, within a size limit.

### Better and fixed

- If a page's file is replaced by another page's while the assistant is working, the assistant no longer reads the wrong page.
- Undoing an assistant edit no longer removes other text when the page already contained the suggested change.

### Format and compatibility

- The page file format and sync are unchanged. Devices on 0.3.1 and this version work together.
- Each folder layout you customize is saved in its own file in the workspace's `Basa Workspace` folder and syncs with it.
  Version 0.3.1 and the iPhone app do not show these layouts, drawn covers or the new Home sections, but keep the files.
- A hosted assistant receives the conversation, selected text you include, and the pages and properties it reads. It
  reads only the pages you include, the subpages of pages you connect or, when you turn on workspace search, the
  pages and tasks of the workspace. On desktop, it receives calendar events only when you include them.
- The iPhone app is available **from source only** for iOS 26 or later. There is no iPhone installer in
  this release.

### For agents

- Five read-only tools, the same over the command line, MCP and the in-app assistant: `query_database`,
  `find_passages`, `outline_page`, `read_parts` and `workspace_map`. Counts cover every matching record the
  caller may see, and a reply says what it left out.
- Replies fit a size limit: `max_tokens` (approximate) and `max_bytes` (hard). A cut item says where to read on.
- Existing tools keep their contracts. Editing still takes a full `read_page`: a revision from the five new tools starts
  with `part-` and works only with `read_parts`. A write that uses it as its base is refused with `bad_revision`.
- Each caller sees only its own pages: a hidden row changes no count, order, name or cursor.

## [0.3.1]

A new look for the app: icon, colors and artwork now match basa.fyi.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.3.1.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.3.1.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Quit Basa before updating. Run `chmod +x Basa-Linux-0.3.1-x86_64.AppImage`
  and launch the AppImage. For an application menu entry, extract `Basa-Linux-0.3.1-x86_64.tar.gz` and run
  `./install.sh` inside the extracted folder.
- **Command line:** The three `basa-v0.3.1-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all seven downloads.

### New

- **A new look.** The app matches basa.fyi: a new icon, warm bone and basalt backgrounds, and a sage green accent. An
  accent color or theme you chose stays, and the previous violet is still in **Settings → Appearance → Accent color**.
- **Pixel waveforms.** Meeting recordings on desktop and iPhone are drawn in pixels and characters. Audio files in a page
  show their waveform too, up to 10 minutes and 50 MB: click or drag on it to move through the sound. Longer files play the
  same way beside a plain row of dots. Empty screens have matching artwork.
- **Meeting notes where you want them.** From Meetings, open, move, rename or delete a saved meeting. When a note is
  finished, choose where it goes. Basa saves the next one there too.
- **A more useful assistant.** On desktop, go back to earlier conversations, add pages to a question, see which pages the
  assistant read, ask again, edit your last question and insert an answer into the page. Conversations stay on this
  computer. The assistant also knows Basa's features and can tell you where to find them.
- **More for command-line and MCP agents.** Agents can list and search meetings, list the Trash and favorites, set up
  folders, and create a database when allowed. Personal tasks take a list, priority, tags, reminder and repeat.
- **A Basa skill for agent programs.** `basa skill install` teaches Claude Code how to use the `basa` command. Use
  `basa skill install --to agents` for Codex and other programs that read `~/.agents/skills`.

### Better and fixed

- What Basa called a vault is now a **workspace** in the apps, the command line and the docs.
- Double-clicking a page's arrow or its menu in the sidebar no longer opens Rename or a page underneath.
- **Linux:** Dragging to select text works after you move the window. Before, moving it by its title bar stopped selection
  and block dragging in pages until you clicked elsewhere in Basa.
- **Mac:** Tab and Shift+Tab move between the fields and buttons of the main window.
- Multi-line fields show their hint text on Mac and Windows.
- Text and buttons in the accent color are easier to read.

### Format and compatibility

- The files in a workspace and sync are unchanged. Devices on 0.3.0 and this version work together.
- `--vault` and `basa vault` still work beside `--workspace` and `basa workspace`. Replies to agents keep their `vault` fields.
- Meetings no longer lists a meeting whose parent page is in the Trash. Restore the parent and it is back.

## [0.3.0]

See personal tasks alongside checkboxes from your notes, turn a code block into a working form or calculator,
and search meeting transcripts without leaving Basa.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.3.0.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.3.0.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Quit Basa before updating. Run `chmod +x Basa-Linux-0.3.0-x86_64.AppImage`
  and launch the AppImage. For an application menu entry, extract `Basa-Linux-0.3.0-x86_64.tar.gz` and run
  `./install.sh` inside the extracted folder.
- **Command line:** The three `basa-v0.3.0-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all seven downloads.

### New

- **Tasks.** Home and Tasks now show personal tasks and page checkboxes together. Find both in Today,
  Upcoming, No date, Completed and search. On desktop, you can also set reminders on page tasks.
- **Assistant.** Choose a model in **Settings → Assistant**. On desktop, download a local model, use a model
  server or connect Codex, Claude Code, omp, pi, an agent offered by Orca, or a custom ACP or command-line
  program. You can undo a direct edit. Upkeep is off by default and its suggestions need your approval.
  A page button can prepare a question, but only you can send it.
- **Interactive notes.** Add a `ui` code block to put a calculator, form or quiz on a page. Basa saves your
  answers in the Markdown file.
- **Meetings.** Open **Meetings** below Calendar to search saved notes and transcripts. A live waveform shows
  incoming sound. Pause and resume recording, or use the timer to return from another page. On desktop,
  choose a local note model or **Use Assistant** in **Settings → Assistant → Meeting AI Models**.
- **iPhone.** Browse the graph, manage workspace folders, customize Home and see dated notes and tasks in
  Calendar. You can use personal tasks alongside page tasks without connecting Apple Calendar.

### Better and fixed

- If you check off a task by mistake, choose **Undo**. For a repeating task, this also restores the previous
  date and reminder. On desktop, you can use Cmd+Z or Ctrl+Z.
- Heading levels are easier to tell apart, and tables, callouts and tags are easier to read. Typing in a
  paragraph no longer scans the whole page for code blocks and column handles.
- Blank-page shortcuts use the bundled starters. Pasting a screenshot works even when the clipboard lists
  the image only among its items.
- On Linux, Settings opens at its own size. On macOS 26 and later, text stays aligned as the sidebar moves.
- Notion capture reports unreadable rows. Import keeps files with the same name separate and links captured
  covers and icons to their pages.

### Format and compatibility

- Older versions show the JSON source of a `ui` block. Widgets cannot run scripts or fetch content.
- A hosted assistant receives the conversation and the notes it reads. The iPhone assistant uses a model
  server rather than desktop command-line programs.
- Record meetings only with everyone's consent. Transcription stays on the device. Basa asks before sending
  the transcript to an external model or agent and never sends the audio. The transcript is part of the
  saved note and follows the vault's sync settings.
- The iPhone app is available **from source only** for iOS 26 or later. There is no iPhone installer in
  this release.

### For agents

- Inspect changes, revert an edit, duplicate pages, change page settings, complete tasks and create templates.
  Local clients can also read text attachments and manage personal tasks. Use `--format text` for a readable
  reply.
- Restoring a revision that changes a database schema requires the same permission as editing it.

## [0.2.3]

Organize notes in workspace folders, connect a project without moving its files, choose what appears on Home
and edit charts and cards directly on the page.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.2.3.dmg` and drag **Basa**
  to **Applications**. If you already use Basa, check **Settings → About** for the update.
- **Windows 11 (x64):** Run `Basa-Setup-0.2.3.exe`. It upgrades your installation in place and downloads
  Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen warns you, check that the file
  came from this release and its SHA-256 matches `SHA256SUMS` before choosing **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Run `chmod +x Basa-Linux-0.2.3-x86_64.AppImage` and launch the AppImage.
  For an application menu entry, extract `Basa-Linux-0.2.3-x86_64.tar.gz` and run `./install.sh` inside.
- **Command line:** The three `basa-v0.2.3-*.tar.gz` archives contain the CLI for Apple silicon, Intel Mac
  and x86_64 Linux. `SHA256SUMS` covers all seven downloads.

**Linux re-download:** Both v0.2.3 Linux desktop downloads were replaced after release to fix an empty Workspace
sidebar. They keep the same file names, and `SHA256SUMS` now lists the hashes of the replacements. If you
downloaded them earlier, download them again, quit Basa completely, then launch the new AppImage, or extract the new
archive and run `./install.sh` again. A running copy keeps the old executable until it is quit.


### New

- **Workspace folders.** Choose **Workspace → + → New Folder**, or right-click a note and choose **Turn into
  folder**. The note and its children stay in place. Click the name for an overview, **Open page** for the
  original note, or **Focus** to limit the tree, search and linked personal tasks to that folder.
- **Project connections.** Connect a repository, local directory or website from a folder. Names and ordinary
  web links sync, but local paths stay on each device. Use **Locate…** to choose the local copy elsewhere.
  Disconnecting a synced project removes the connection on all devices, not the project files.
- **Make it yours.** Change the workspace icon and color. Choose **Customize** on Home to hide or reorder
  sections. Hover over a folder picture to reveal **Change picture**, then fit, fill, zoom or reposition the
  image. Saving a picture leaves the original file untouched.
- **Charts and cards.** Insert charts and cards from the slash menu. Edit chart data, stats, comparisons and
  timelines in a table. Database charts support a second grouping and calendar heatmaps.
- **Paste and share.** Paste a spreadsheet or CSV as a table or database, turn a pasted web address into a
  bookmark, and link unlinked mentions from backlinks. Copy a page link from the editor or run
  `basa link Meeting.md --vault ~/Notes`. Add `--markdown` for a Markdown link.
- **Starter gallery.** The template gallery's **Starters** tab offers ten redesigned starters, including a daily
  journal, project brief, budget, job tracker, reading list and recipe book. Preview one from Home or the gallery
  before adding a copy. Only new copies change; pages already in the vault stay as they are.

### Better and fixed

- Opening pages and editing long documents does less work. Sync skips redundant writes when nothing changed.
- Home shows the source page once for consecutive undated tasks. The checkboxes stay aligned.
- Mac: hiding or showing the sidebar on a document no longer makes the app blink or resize the editor by the whole
  sidebar width in one frame.
- Linux: opening a vault fills the Workspace outline right away instead of leaving it empty until another update
  arrives. The rebuilt Linux downloads above include this fix.
- Sync setup distinguishes finding Tailscale from making the hub reachable. Set up Tailscale Serve or an HTTPS
  proxy and enter its HTTPS address.
- Pasting into code blocks keeps line breaks. Chart tooltips follow the pointer, and choosing a value immediately
  after typing in a table keeps the selection.
- `basa help` starts with examples. `basa help all` lists every command.

### Format and compatibility

- Folder notes use `basaFolder: true` in Markdown frontmatter. Connecting a directory-only folder creates a
  sibling Markdown note for its identity. Workspace settings and connections live under `Basa Workspace/`.
  Links with a query or fragment stay local. Keep secrets out of synced names and link paths.
- The iPhone app is available **from source only** for iOS 26 or later. It includes a local vault, optional
  hub sync, the shared editor and starters, Share and Control Center extensions. Folder notes have a folder
  icon. Tap a cover to change or remove it. There is no iPhone installer in this desktop release.

## [0.2.2]

Basa keeps syncing with its window closed, Settings installs the `basa` command and connects your agents, and
database views scroll and fill wide windows.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.2.2.dmg` and drag
  **Basa** to **Applications**.
- **Windows 11 (x64):** Run `Basa-Setup-0.2.2.exe`. It installs for your user account, upgrades earlier versions
  in place and downloads Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen shows
  **Windows protected your PC**, check that the file came from this release and its SHA-256 matches
  `SHA256SUMS`. If it matches, choose **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Make `Basa-Linux-0.2.2-x86_64.AppImage` executable with
  `chmod +x Basa-Linux-0.2.2-x86_64.AppImage`, then run it. For an application menu entry, extract
  `Basa-Linux-0.2.2-x86_64.tar.gz` instead and run `./install.sh` inside the extracted folder.

### New

- **Basa keeps syncing with its window closed** (Mac and Linux). Closing the window hides it, and sync goes on
  until you quit Basa. An item in the menu bar (Mac) or the system tray (Linux) shows the sync status, with
  **Open Basa**, **Sync Now** and **Quit Basa**. Both are on by default under **Settings → Sync → Background**;
  turn the first off and closing the window quits Basa as before. On Linux the tray item needs a panel that shows
  StatusNotifierItems, such as KDE Plasma; GNOME needs an extension. On Windows, closing the window still quits Basa.
- **Open at login** in **Settings → General** (Mac and Linux) starts Basa in the background when you log in, so
  your vault is in sync before you open it.
- **Settings → Agents installs the `basa` command and connects your agents** (Mac). **Install** puts `basa` in
  `/usr/local/bin`, pointing at the copy inside the app, so it updates with Basa. **Connect** adds Basa's MCP server
  to Claude Code, Codex, Claude Desktop or Cursor for the open vault, with its own writer name, and backs up each
  configuration file first. The page also lists the writer names that changed this vault, with **Show in Inbox**.
  On Windows and Linux the page shows the entry to copy.
- **Updates on the Mac.** **Settings → About** checks GitHub for a newer Basa once a day, downloads it, checks its
  signature and notarization, and installs it when you relaunch. Windows and Linux get a link to the download.
- **The Inbox's read state follows you between devices** that sync through a 0.2.2 hub: a change you read, keep
  or clear on one device is read on the others.
- **Settings → Sync walks you through setup.** Connecting to a server takes the hub address, then the access key
  (with the command that creates it), then the first sync. Making this computer the hub takes starting it, making
  it reachable (Tailscale or an HTTPS address) and adding a device with a key and a QR code. Once set up, the page
  shows the status with **Sync now** and **Pause**.

### Better

- **Database views.** A table wider than the window scrolls with arrow buttons, Shift + wheel and Left, Right,
  Home and End; the buttons show only when there is more to see. **Hidden groups** finds and shows hidden board
  groups. A database page's board fits the window and each column scrolls on its own; a board inside a page shows
  25 cards with **Show 25 more**, and columns collapse. Database pages and full-width pages fill wide windows.
- **The sidebar slides smoothly**, without dark strips, without a jump at the end, and without the page's
  scrollbar travelling across the window.
- **The caret is text height on wrapped lines** on Mac and Linux.
- **The Inbox shows each change as a diff**, with added and removed words highlighted, properties as chips and
  unchanged lines folded, and **Open page** and **Open in History** below it.
- **Settings** pages scroll with a thin scrollbar and sit in a centred column. **About** shows the version,
  commit, build date and architecture, with **Copy version info**.
- **Drag the window** by the empty sidebar header and the welcome screen (Mac).
- The Mac disk image opens on a styled install window.

### Fixed

- Mac: pressing Escape in the editor could quit Basa unexpectedly.
- Mac: Basa could stop responding soon after launch when macOS checked its menus.
- Sync: after you deleted a task or emptied the trash, the hub refused those changes on every sync ("is in the
  trash") and the device never finished a sync. A 0.2.2 hub accepts them.
- Linux: an open Inbox now updates when another device reads or clears a change.

### Format and compatibility

- The vault format is unchanged.
- Devices and hubs from 0.2.0 and 0.2.1 still sync with 0.2.2. Two things need the hub to run 0.2.2: deleted tasks
  and an emptied trash reaching it, and the Inbox's read state reaching other devices. Until then each device
  keeps its own read state.

### For agents

- `read_page` with a revision returns that version's properties, tags and other frontmatter, not the current ones.

## [0.2.1]

Tasks becomes a real to-do manager, Calendar gets day, week and month views, and Sync becomes a clear three-way
choice.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.2.1.dmg` and drag
  **Basa** to **Applications**.
- **Windows 11 (x64):** Run `Basa-Setup-0.2.1.exe`. It installs for your user account, upgrades 0.0.1 in
  place and downloads Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen shows
  **Windows protected your PC**, check that the file came from this release and its SHA-256 matches
  `SHA256SUMS`. If it matches, choose **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Make `Basa-Linux-0.2.1-x86_64.AppImage` executable with
  `chmod +x Basa-Linux-0.2.1-x86_64.AppImage`, then run it. For an application menu entry, extract
  `Basa-Linux-0.2.1-x86_64.tar.gz` instead and run `./install.sh` inside the extracted folder.

### New

- **Tasks is a to-do manager of its own.** It opens on **Today**, with overdue tasks included, and also offers
  Upcoming, No date, All and Completed, plus lists and saved views. A task can have a due date and time, a
  reminder, a repeat, a priority, tags, notes, subtasks and linked pages. Tasks no longer have to live in a page,
  and checkboxes from your pages are still collected under **Page tasks**. Tasks are stored as files in the vault
  (`Basa Tasks/`) and sync like pages.
- **Quick add reads dates in English and Korean.** Type `Review tomorrow 3pm` or `검토 내일 오후 3시` and the parsed
  date shows before you press Enter.
- **Keyboard and drag.** Arrow keys move, Space completes, D reschedules and Enter opens. Completing a task moves
  to the next one and offers Undo. Drag a task onto Today, Upcoming or No date to reschedule it.
- **Calendar in day, week and month views.** A current-time line, a today marker, an all-day row and "+N more" on
  busy days keep each view readable. Tasks and dated pages appear next to your calendar events, and you can show
  or hide each source. Drag to reschedule, or click an empty slot to create a task or page there. **Go to date**
  replaces the mini calendar. Choose the week start (Monday or Sunday) and the time zone in
  **Settings → Calendar**.
- **Apple Calendar accounts are grouped** under iCloud, Google, Subscribed and Other. Each group collapses, and
  you can show or hide all calendars at once.
- **Sync is a clear choice in Settings → Sync.** Every mode shows the last sync time, the current state and
  Pause or Resume. Switching modes asks first and never deletes your vault. Tokens stay in Keychain, Credential
  Manager or Secret Service.
  - **No sync** is the default. Everything stays on this computer, and nothing runs or listens.
  - **This device is the hub** runs `basa serve` for this vault on 127.0.0.1:7420 only. Add a device (the token
    appears once, with a QR code for your phone), see connected devices and revoke any of them. Basa explains how
    other devices reach the hub through Tailscale Serve or an HTTPS reverse proxy, and detects Tailscale. Sync
    works while this computer is awake and Basa is running. Starting the hub asks first, then sets up Git in the
    vault and adds missing page ids.
  - **A server or VPS** takes a hub URL, a device name and a token. **Test connection** reports the result in
    plain words, and a link leads to the README's self-hosting steps.
- **Rich blocks in the editor.** A status callout (`> [!status|state:on track]`, with on track, at risk, blocked
  and done) shows its fields as a grid and highlights **Needs you**. A source callout
  (`> [!source|url:https://…|kind:article]`) cites where something came from. Fenced `stats`, `timeline` and
  `chart` blocks show numbers, dates and bar, line, area or donut charts, with data from a table, a database view
  or the block itself. An `agent-run` block reports an agent's run and opens its changes in Inbox. An invalid
  block shows as code with a warning, and nothing runs when a page opens.
- **Review a saved conflict copy once.** **Review changes → Mark as reviewed** clears the notice for that exact
  copy on every synced device running 0.2.1. Both files stay in the vault and in
  **Version History → Saved copies**. A new or changed copy asks again, and a conflict that is still open keeps
  its choices. **Close comparison** only closes.

### Better

- **One type system everywhere.** Inter with Pretendard for Korean, and JetBrains Mono with D2Coding for code, so
  Hangul no longer depends on fonts your system happens to have. The sidebar, Home, panes and editor share one
  type scale, and the desktop draws real Medium, Semibold and Bold. Korean text keeps words together. The
  per-page Sans, Serif or Mono choice stays.
- **Database views switch faster and stay put.** The first screen of rows paints first: the widest test view
  reaches its first update in 156 ms instead of 508 ms. The page no longer jumps to the top when you switch
  views, open or close the ⋯ menu, or click a cell.
- **Tabs stay still.** Switching tabs changes only which one looks selected.
- **Menus follow your pointer.** Submenus (Go, Tabs, Page and Export) open beside the menu on hover, and moving
  between items no longer lags.
- **Create from template opens as a dialog** with a live preview.
- **Clearer empty, loading and error states,** each with one next action. Animations follow Reduce Motion.

### Fixed

- A page with two different kinds of list in a row, such as a bullet list followed by a checklist or a numbered
  list, could refuse to save with a `block_sequence` error. It saves now.
- Pasting formatted text from the web (numbered lines, links, bold at the start of a line) no longer breaks
  saving. Line breaks and links are kept.
- If a save is ever refused, you are no longer stuck on the page. Your edits are kept aside on this computer, and
  the page offers **Restore** or **Discard** next time. You can close the error banner.
- Apple Calendar no longer looks disconnected after a permission check. **Reconnect Apple Calendar** restores
  access without forgetting hidden calendars, and if access is denied it links to System Settings.
- The vault switcher no longer pops up repeatedly while a vault opens.

### Format and compatibility

- The new blocks are documented in `spec/FORMAT.md`. Older versions and other editors show them as ordinary
  callouts and code blocks, and existing pages are unchanged.
- Marking a copy as reviewed adds one small file per review in a synced `Basa Reviews/` folder. It holds no page
  text. Older versions ignore it and keep showing the notice.
- The sync protocol is unchanged: 0.2.0 and 0.2.1 devices and hubs sync with each other.

### For agents

- The block schema is shared by the app, the CLI and MCP. Run `basa blocks --schema` or read the MCP resource
  `basa://blocks/schema`. A write that contains an invalid block still succeeds and returns warnings.
- Reschedule a page task with a revision check:
  `basa task reschedule <page> --base-revision <rev> --index <n> --due <YYYY-MM-DD|clear> [--remind-at <HH:MM|clear>]`,
  or the MCP tool `reschedule_task`.
- List and reschedule personal tasks with `basa personal-tasks` and
  `basa personal-task reschedule <id> --base-revision <rev> --due <due> [--time <HH:MM>]`, or the MCP tools
  `list_personal_tasks` and `reschedule_personal_task`.

### Removed

- The SwiftUI Mac app, replaced by the GPUI desktop in 0.2.0, and the SwiftUI iPhone app have been removed from
  the source tree. The iPhone app is being rebuilt.

## [0.2.0]

Basa is now officially available on Windows and Linux. GPUI is the new desktop shell on Mac, Windows and Linux.

### Install Basa

- **Mac (Apple silicon, macOS 13 or later):** Open the signed and notarized `Basa-0.2.0.dmg` and drag
  **Basa** to **Applications**.
- **Windows 11 (x64):** Run `Basa-Setup-0.2.0.exe`. It installs for your user account, upgrades 0.0.1 in
  place and downloads Microsoft Edge WebView2 if needed. The installer is unsigned. If SmartScreen shows
  **Windows protected your PC**, check that the file came from this release and its SHA-256 matches
  `SHA256SUMS`. If it matches, choose **More info** → **Run anyway**.
- **Linux (x86_64, Wayland):** Make `Basa-Linux-0.2.0-x86_64.AppImage` executable with
  `chmod +x Basa-Linux-0.2.0-x86_64.AppImage`, then run it. For an application menu entry, extract
  `Basa-Linux-0.2.0-x86_64.tar.gz` instead and run `./install.sh` inside the extracted folder.

### Desktop

- **A shared workspace on Linux, Windows and Mac.** The GPUI desktop brings tabs, page search, tasks,
  databases and calendar views together around the same Markdown editor. On Mac, choose **Open Vault…**
  to use your existing folder of Markdown pages, or **New Vault…** to start with an empty folder.
- **Sync with your own hub.** On all three desktop platforms, open **Settings → Sync** and enter your
  hub URL and device token. Basa remembers the token in your operating system's credential store. If you
  change the scheme, host or port, enter a new token for that hub.
- **Themes change while you work.** Scroll the color themes without moving the rest of Settings.
  Choose a theme to see it in the open editor before closing Settings.
- **Menus stay above the page.** The main menu sits beside Search. Opening it or the page actions menu
  keeps the document visible underneath.
- **Calendar choices.** Connect a local `.ics` file and choose whether to allow edits. On Mac,
  Settings → Calendar also offers Apple Calendar. Changes to Apple events go to Apple Calendar, not the vault.

### Editor and imports

- Switch the desktop language without reloading the editor. Selecting text no longer interferes with
  editing a button.
- Import Notion exports into a new vault on Linux and Windows without replacing an existing folder.

## [0.1.2]

Bring a Notion export straight into Basa for Mac, preview linked pages without leaving your notes, and give an
agent just the tools it needs.

### New

- **Import from Notion on Mac.** Export as Markdown & CSV in Notion, then choose **Import from Notion…** in
  Basa. Select the ZIP or its extracted folder and choose a name for the new vault. Your existing vault stays
  separate.
- **Follow links without losing your place.** Preview a linked page and open it in another tab on Mac. Paste
  a copied Basa page link into a paragraph to link the page inline. You can also copy a link to a heading.
- **Find new subpages in the parent.** When you create a subpage, Basa adds a link to it on the parent page.

### Better

- **Page and block menus.** Hover over a sidebar page and click **…** for its actions. You can now change the
  type of a list item from its block menu.
- **Fewer previews in memory.** The Mac app waits for the first Back or Forward slide before it starts saving
  previews, then keeps only three. Older pages stay in your history and can slide in by title.
- **Lighter table setup.** The editor waits until you interact with a cell to create the row and column controls.

### Fixed

- The formatting toolbar waits until you finish dragging to select text.
- The block handle no longer covers list markers, and the selection outline fits the selected image.

### For agents

- Add `--compact` to `basa page read` or `basa page edit`, or pass `compact: true` to `read_page` or `edit_page`
  over MCP. Clean Markdown reads and whole-body edits keep the revision but omit extra metadata. Conflicts,
  warnings and other results that need attention still return the full reply.
- Start `basa mcp --vault ~/Notes --tools read_page,edit_page` to list and directly call just those tools over
  stdio. This reduces discovery traffic, not permissions. Omit `--tools` for the full catalogue.

Existing clients need no changes. The Markdown and vault formats are unchanged.

[한국어로 변경 내용 보기](https://basa.fyi/ko/changelog/0.1.2/)

## [0.1.1]

Files, Markdown import, Korean, and a calmer, faster day-to-day: tasks you can tick where you see them and an Inbox
that stays quick on a busy day.

### New

- **Bring your Markdown in by dragging it.** Drop `.md` files on the sidebar and each becomes a page, at the top
  level or under the page you drop it on. Basa is also listed under Finder's Open With for Markdown files (and can be
  made the default): a file in the open vault opens as its page, a file from elsewhere is imported into it.
- **Every attachment in one place.** A new Files screen (sidebar, or ⌃⌘8) lists the vault's files that are not
  pages, with previews, sizes, dates and the pages that link to each. Filter, sort, Quick Look, Reveal in Finder,
  or add files from there.
- **Attach a file by dropping it anywhere on a page.** PDFs, archives, audio, video or any other file dropped on
  the margin, the title or below the last block is stored and attached, not just a drop on the text.
- **Basa speaks Korean.** The Mac and iPhone apps and the editor follow your system or per-app language, with
  terms you know from Notion and Obsidian; English stays the fallback for anything untranslated. On the Mac,
  Settings > General > Language switches Basa alone between System, English and 한국어.
- **Checklists apart from to-dos.** `/checklist` makes boxes that never show up in Tasks (a packing list, the steps
  of a recipe); `/todo` stays tracked. Turn into converts between them, and Tab and Shift-Tab keep each item's kind.
- **Due dates and reminders right on the to-do.** A to-do's date shows as a chip (Today, Tomorrow, Dec 15) that
  opens a picker with a calendar and a reminder time, and warns when the task is due or overdue.

### Better

- **Tick tasks off from the Tasks screen.** Clicking the middle of an empty checkbox now completes the task (only
  its outline took clicks before), and finished tasks fade and close their gap instead of jumping out of the list.
- **A task counts once.** A page's tags no longer multiply its tasks across tag chips and groups; rows show the
  task's own tags and the page's tags appear once on its heading. Tags that differ only in case are one tag.
- **An Inbox that keeps up with your agents.** Changes are grouped by writer and time, with Keep all and Revert
  all per run. With 500 agent changes in a day the Inbox now settles in 6 ms instead of 5.9 s, and Keep takes 46 ms
  instead of 1.7 s. The arrow that unfolds a change is easier to hit.
- **The hidden sidebar is easier to reach.** With the sidebar collapsed, it slides in when the pointer rests within
  20 points of the window's left edge, not only at the very edge.
- **More room to read.** More space between lines, list items, sidebar rows and task rows, and at the top of a page;
  Settings shows its categories on a card over the pane.
- **iPhone editing.** Indent and Outdent on the format bar keep the caret where it was.
- **The emoji picker** has the Emoji 17.0 set.

### Fixed

- A page deleted on one device right after it was first synced no longer comes back on the next sync.
- Opening a vault that another Basa was opening at the same moment no longer reports a failed folder rename.

### Under the hood

- HTTPS to a hub uses rustls with aws-lc-rs, which adds the hybrid post-quantum key exchange; the `zip` update
  closes the advisories 0.1.0 listed as ignored.
- The README covers the CLI and MCP setup for Claude Desktop, Claude Code, Codex and Cursor, running your own hub
  (with a systemd unit, HTTPS and backups), agents through the hub, and how Basa compares with Notion. It is also
  available in Korean ([README.ko.md](README.ko.md)).

### Vaults and agents

- The vault format gains two lines, both written only when you use the new controls: a `+ [ ]` list is a checklist,
  and a date marker may carry a time (`📅 2026-12-15 09:00`) that sets a reminder. Basa 0.1.0 reads the first as
  to-dos and keeps the time as part of the task's text; it rewrites neither.
- Agents: `list_tasks` reports `remind_at` and leaves the time out of `text`; checklist items are not listed as tasks.
  The `tags` field is unchanged. Nothing was removed from the agent tools.

## [0.1.0]

The first public release: the Mac app for Apple silicon (a signed and notarized DMG) and the `basa` command-line
binary for macOS (Apple silicon and Intel) and Linux.

### What works

- **Pages and blocks**: a block editor over Markdown that rewrites only the block you changed, so files keep their
  formatting byte for byte.
- **Databases**: table, board, list, gallery, calendar, chart and timeline views; formulas, relations, rollups,
  sub-items and templates. A row is a page; the schema lives in the database page's frontmatter.
- **Tasks**: every `- [ ]` checkbox in the vault, with due dates and tags, in one list.
- **Search, backlinks and a graph** of how pages link.
- **Agent access**: the `basa` CLI and `basa mcp` share one set of tools. Concurrent edits are merged block by block;
  a real conflict keeps both versions. Every agent change shows up in the app's Inbox with a diff and a Revert
  button. See [spec/AGENT-API.md](spec/AGENT-API.md) and `basa guide`.
- **Notion import**: from a Notion export, or the whole workspace with databases, views and property types.
- **Sync** through a small server you run yourself (`basa serve`); the iPhone app syncs through it.
- **An example vault** in `examples/demo-vault` to try all of this without your own notes.

### Vaults written by earlier versions

Basa keeps what it stores inside a vault in a `.basa/` folder. A vault written before this release has an older
folder instead; opening it renames that folder to `.basa/` once, when it holds nothing but Basa's own files, and
reads it in place otherwise (a read-only vault, or one another app still uses). Page ids and sibling order recorded
by the older layout are imported once.

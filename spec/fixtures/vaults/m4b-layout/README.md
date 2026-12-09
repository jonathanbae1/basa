# Layout and embed isolation fixture

`Layout.md` contains columns, a figure, a table, video, audio, an HTML embed and an unrelated paragraph. The core `writeback_tree` integration test, app page-tree test and editor layout round-trip test read its layout. `test-image.png` and `test-audio.m4a` supply local media.

`Attack.md` exercises an isolated embed's requests, bridge messages and navigation; `secret.txt` is a known control value. `Links.md` contains an external link and an embed of `RawHTML.md`, which contains hostile HTML. The Apple embed isolation web tests exercise these cases. The CDN and video cases require network access.

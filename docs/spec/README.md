# Layout spec

How Mister Cleaner's window is measured and kept exact, in our own words. The reference screens
and the raw measurements are private and stay outside this repository.

- Everything is measured at 100 % display scale (96 DPI), in pixels from the client area's
  top-left. Sizes and positions live in `crates/app/src/metrics.rs` and in each page's file; colours in
  `crates/app/src/theme.rs`, whose light table is the measured one (the dark table is our own and
  has no reference screen).
- The interface font is Tahoma 8 pt (11 px) with ClearType; the product name is Tahoma Bold 18 px.
- System Info has no reference screen: it follows our own design, in the app's palette
  (`theme.rs`), its sub-page list and its egui font (Segoe UI 12 px, bold 16 px for a page's
  title), and is checked against that design (issue #77). Verdana is no longer used.
- Text positions are given as the text cell's top-left; `mistercleaner --measure <face> <px>
  <bold 0|1> <text>` tells where GDI puts a string's ink inside its cell.
- A visible change is checked with `tools/dev/shot.ps1` (an off-screen screenshot) and
  `tools/dev/compare.py` / `tools/dev/align.py` (pixel diffs against the reference screen).

## Pages

- [Bottom bar](bottom-bar.md): the update link, and the running version beside it, a deliberate
  difference from the reference.
- [Notice bar](notice-bar.md): what Mister Cleaner has to say about its own data, above the
  page; our own.
- [Custom Clean](custom-clean.md): its list, and its rows' own icons, a deliberate difference
  from the reference.
- [Registry](registry.md): its checks, list and buttons, what is looked for, and what starts ticked.
- [Run Cleaner and Past cleans](run-cleaner.md): the question, the result and the earlier cleans,
  our own design.
- [Startup](startup.md): its frame, tabs, table and buttons, and what is listed.
- [Uninstall](uninstall.md): its buttons and search box, and what is listed.
- [System Info's tables](system-info-tables.md): how they sort, our own design.
- [A larger window](resizing.md): what stays where it was measured, what keeps its distance
  from the bottom and the right, and what stretches.

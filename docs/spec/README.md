# Layout spec

How Mister Cleaner's window is measured and kept exact, in our own words. The reference screens
and the raw measurements are private and stay outside this repository.

- Everything is measured at 100 % display scale (96 DPI), in pixels from the client area's
  top-left. Sizes and positions live in `crates/app/src/metrics.rs` and in each page's file; colours in
  `crates/app/src/theme.rs`, whose light table is the measured one (the dark table is our own and
  has no reference screen).
- The interface font is Tahoma 8 pt (11 px) with ClearType; the product name is Tahoma Bold 18 px.
  System Info uses Verdana 11 px.
- Text positions are given as the text cell's top-left; `mistercleaner --measure <face> <px>
  <bold 0|1> <text>` tells where GDI puts a string's ink inside its cell.
- A visible change is checked with `tools/dev/shot.ps1` (an off-screen screenshot) and
  `tools/dev/compare.py` / `tools/dev/align.py` (pixel diffs against the reference screen).

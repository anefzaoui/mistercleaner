# Bottom bar

The band under the content area, right of the sidebar: 42 px high, in the header's colour, with
the size grip in its bottom-right corner (`crates/app/src/metrics.rs`, `crates/app/src/app.rs`).

## "Check for updates"

"Check for updates" is right-aligned: its pen ends 25 px left of the client area's right edge,
its text cell's top is 13 px below the bar's top. It is drawn underlined, in the link colour.
These are the measured values.

Today it is drawn text only: a click does nothing, and it has no hover or pressed look, no hand
cursor and no name for screen readers. Making it a real link is issue
[#125](https://github.com/anefzaoui/mistercleaner/issues/125).

## Deliberate difference: the running version

Our addition, not on the reference screen (issue
[#113](https://github.com/anefzaoui/mistercleaner/issues/113)): the running version stands left of
the link, so the bar reads `v0.1.0 (64-bit) · Check for updates`.

- The version is the header's version line, from the same function and the same source
  (`mcl-version`), so the two always agree, a pre-release's `-pre.N` included.
- `(64-bit)` or `(32-bit)` is the build's own bitness.
- It is plain text in the header's dim colour (the header's version line colour), Tahoma 11 px,
  not underlined. Only "Check for updates" is drawn as a link (and is to become one, #125): the
  version is something to read, and a click on it shouldn't start a check.
- That colour is the reference's measured one for the header's lines. In the light theme it is
  `#B6B6B6` on `#4D4D4D`, about 4.2:1, a little under the 4.5:1 that small text should have. It is
  kept so that the version reads the same in the header and in the bar, as on the reference. The
  dark theme's pair is our own and reaches 4.5:1 (`theme.rs` tests it).
- A middle dot with a space on each side separates the two; the version's pen ends where the
  link's pen starts, on the same text line.

## Checking it against the reference

The link and the bar are unchanged and are compared as before. The version's area is left out of
a pixel comparison with the reference screen (`tools/dev/compare.py --ignore x0,y0,x1,y1`), by
this rule:

- left: the version's pen less 2 px (ClearType's fringe left of its first letter);
- right: the link's pen, where "Check for updates" starts;
- top and bottom: the bar's text line, from 13 px to 27 px below the bar's top.

The pens are the client area's right edge less 25 px, less the link's advance width, less the
version text's advance width (`mistercleaner --measure Tahoma 11 0 <text>` gives a string's
advance). At a display scale above 100 % every number scales with it. For example, version
0.1.0 at 100 % in a window of the default size differs from the reference's bar only at x 814 to
890, y 724 to 734.

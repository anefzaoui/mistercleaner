# Bottom bar

The band under the content area, right of the sidebar: 42 px high, in the header's colour, with
the size grip in its bottom-right corner (`crates/app/src/metrics.rs`, `crates/app/src/app.rs`).

## The update link

"Check for updates" is right-aligned: its pen ends 25 px left of the client area's right edge,
its text cell's top is 13 px below the bar's top. It is underlined, in the link colour. These are
the measured values.

## Deliberate difference: the running version

Our addition, not on the reference screen (issue
[#113](https://github.com/anefzaoui/mistercleaner/issues/113)): the running version stands left of
the link, so the bar reads `v0.1.0 (64-bit) · Check for updates`.

- The version is the header's version line, from the same function and the same source
  (`mcl-version`), so the two always agree, a pre-release's `-pre.N` included.
- `(64-bit)` or `(32-bit)` is the build's own bitness.
- It is plain text in the header's dim colour (the header's version line colour), Tahoma 11 px,
  not underlined. Only "Check for updates" is the link: the version is something to read, and a
  click on it shouldn't start a check.
- A middle dot with a space on each side separates the two; the version's pen ends where the
  link's pen starts, on the same text line.

## Checking it against the reference

The link and the bar are unchanged and are compared as before. The version's area, left of the
link on the bar's text line, is left out of a pixel comparison with the reference screen
(`tools/dev/compare.py --ignore`).

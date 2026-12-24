# Bottom bar

The band under the content area, right of the sidebar: 42 px high, in the header's colour, with
the size grip in its bottom-right corner (`crates/app/src/metrics.rs`,
`crates/app/src/bottom_bar.rs`).

## "Check for updates"

"Check for updates" is right-aligned: its pen ends 25 px left of the client area's right edge,
its text cell's top is 13 px below the bar's top. It is drawn underlined, in the link colour.
These are the measured values.

It is a link ([#125](https://github.com/anefzaoui/mistercleaner/issues/125)). A click, Enter or
Space when it has the keyboard focus, or a screen reader's request starts the update check, one at
a time; a key held down counts once. The link reaches 2 px left and right of its text cell and
3 px above and below. It is the last stop of the Tab key, after the sidebar and the page. Screen
readers get a link named "Check for updates", marked busy while a check runs.

Only the link at rest was measured. Its other looks are ours (`theme.rs`):

| State | Light | Dark |
|---|---|---|
| At rest | `#FFFFFF` | `#FFFFFF` |
| Under the pointer, with the hand cursor | `#A9D1FF` | `#9CC7FF` |
| Held | `#A9D1FF` on a `#383838` box | `#9CC7FF` on a `#343434` box |
| Keyboard focus | the lists' dotted mark around it | the same |
| While a check runs, with the plain cursor | `#B6B6B6` | `#A8A8A8` |

## How the check goes

Our addition, not on the reference screen. A click has to show that something happens: one line of
text left of the version says it, from the first click on. The check that runs by itself, at start and
once a day, is switched off for now; it would only be heard of when there is a newer version
([#17](https://github.com/anefzaoui/mistercleaner/issues/17)).

| When | The line |
|---|---|
| A check runs | Checking for updates... |
| Nothing newer is published | No newer version found |
| A newer version is published | Version 0.2.0 is available |
| There was no answer | Couldn't check for updates. Try again later. |

The line is `#E6E6E6` (light) or `#E0E0E0` (dark), Tahoma 11 px, and ends with the same middle dot
as the version. Screen readers say it when it changes. The log says why a check failed.

"Version 0.2.0 is available" is a link, underlined and in the link colours, which opens the window with
what is new; the dot after it isn't part of it. A check the person asked for opens that window by
itself.

## Deliberate difference: the running version

Our addition, not on the reference screen (issue
[#113](https://github.com/anefzaoui/mistercleaner/issues/113)): the running version stands left of
the link, so the bar reads `v0.1.0 (64-bit) · Check for updates`.

- The version is the header's version line, from the same function and the same source
  (`mcl-version`), so the two always agree, a pre-release's `-pre.N` included.
- `(64-bit)` or `(32-bit)` is the build's own bitness.
- It is plain text in the header's dim colour (the header's version line colour), Tahoma 11 px,
  not underlined. Only "Check for updates" is a link (#125): the version is something to read, and
  a click on it doesn't start a check.
- That colour is the reference's measured one for the header's lines. In the light theme it is
  `#B6B6B6` on `#4D4D4D`, about 4.2:1, a little under the 4.5:1 that small text should have. It is
  kept so that the version reads the same in the header and in the bar, as on the reference. The
  dark theme's pair is our own and reaches 4.5:1 (`theme.rs` tests it).
- A middle dot with a space on each side separates the two; the version's pen ends where the
  link's pen starts, on the same text line.

## Checking it against the reference

The link at rest and the bar are unchanged and are compared as before. The version's area is left out of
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

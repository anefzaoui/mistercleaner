# A larger window

The pages are measured on the reference screen, whose client area is 1008 x 669 (its content
area, right of the sidebar and between the header and the bottom bar, is 902 x 567). Mister
Cleaner's window is taller by default (System Info's sidebar item adds 82 px) and can be made
larger. The pages then fill it as the reference app fills a resized window
(`crates/app/src/metrics.rs`, `Place`):

- **From the top and the left, positions stay.** Tabs, a list's first row, headings, check
  boxes and a column's left edge are where they were measured.
- **At the bottom and the right, distances stay.** What sits under a list (the Analyze, Run
  Cleaner, Scan for Issues and Fix buttons, the note beside them) keeps its measured distance from
  the bottom of the content area; what sits at the right (the right-hand buttons, a results
  table's number columns, the progress bar's end and its share) keeps its distance from the
  right edge.
- **Between the two, lists stretch.** A list, a tree, a results panel and their scroll bars run
  from their measured top to their measured distance from the bottom, and from their measured
  left to their measured distance from the right. They show more rows instead of an empty band.
- **Side columns reach the bottom bar.** The left column of Custom Clean and Registry, and the
  sub-page list of Tools, System Info and Options, fill the content area's whole height; their
  width stays the measured one.
- **Centred content stays centred** in what it is centred in (Custom Clean's message before any
  Analyze, in its panel; Health Check's, across the content area's width).

At the reference size every page is pixel for pixel what it was: nothing moves. The smallest
window stays the default size; the reference size is reached only by a test copy
(`tools/dev/shot.ps1 -Size 1008x669`, debug and `dev` builds), to compare with the reference
screen.

On a screen too small for the default window, the window opens inside the screen's free space (without
the taskbar) and can be made as small as that. Down to the reference size its lists show fewer rows;
below it everything is drawn smaller, by as much as the reference size needs to fit
(`crates/app/src/fit.rs`).

## Checking it

`tools/dev/shot.ps1 -Size WxH` shoots a page at a given client size (it refuses one that wouldn't
fit the test monitor, and one smaller than the reference screen, where content is cut off). At
`-Size 1008x669` a page matches its shot from before this rule, pixel for pixel. At the default
size and a larger one (`-Size 1400x900`), every list, tree, panel and scroll bar ends as far above
the bottom bar as at the reference size, and nothing is left empty below a list.

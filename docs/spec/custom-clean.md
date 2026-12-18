# Custom Clean

Custom Clean's left list, as `crates/app/src/pages/custom.rs` draws it. Pixels are client-area
pixels at 100 % display scale; at higher scales everything grows with the window.

## The list

- Rows are 18 px high, from y 102 to y 621; the scroll bar is 17 px wide at x 303.
- **A group heading:** its icon (16 x 16) at x 113, its bold name at x 135.
- **An item:** its check box (12 x 12, border included) at x 135, 3 px below the row's top; its
  name at x 155, 8 px right of the box.
- A long name is cut at the list's right edge (x 303).

## Deliberate difference: an item's own icon

The measured reference draws no icon on item rows. Mister Cleaner shows every program and
Windows item it lists with its own icon ([#87](https://github.com/anefzaoui/mistercleaner/issues/87)),
so an item that names one has its icon between its check box and its name:
`[check box] [icon] name`.

- The icon (16 x 16) sits where the name would start, at x 155.
- The name moves right by the icon and the gap the app's other lists with icons use (the
  sub-page lists of Tools, System Info and Options, measured: 8 px from the icon's right edge to
  the label's first ink). It starts at x 179, 24 px further right.
- An item without an icon of its own (a browser's parts: its caches, cookies and the others)
  keeps the reference's layout: check box, then name at x 155.
- Group headings keep the reference's layout: their icon stays in the left column, so the outline
  of headings and indented items reads as it does there.
- A click on the name or the icon selects the row; only the check box ticks it
  ([#112](https://github.com/anefzaoui/mistercleaner/issues/112), below).

## Checking it against the reference

`tools/dev/compare.py` compares a shot of the page with the reference screen. The difference
above is expected in the rows with an icon of their own only, from the check box's right edge
(x 147) to the row's end (x 303): leave those out with one `--ignore 147,<top>,303,<top + 18>`
per such row. Every other pixel of the list, its group headings and rows without an icon
included, is compared as before.

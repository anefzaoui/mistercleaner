# Custom Clean

Custom Clean's left list, as `crates/app/src/pages/custom.rs` draws it. Pixels are client-area
pixels at 100 % display scale; at higher scales everything grows with the window.

## The list

- Rows are 18 px high, from y 102 to y 621 at the reference size; the scroll bar is 17 px wide at
  x 303. In a larger window the tree and its scroll bar end as far above the bottom bar as there
  ([A larger window](resizing.md)).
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

## Deliberate difference: what starts ticked, and what an item loses

The reference starts with history, cookies, the Recycle Bin and others ticked. Mister Cleaner
ticks only what comes back by itself
([#149](https://github.com/anefzaoui/mistercleaner/issues/149)): on the Windows tab, Microsoft
Edge's Internet Cache, Thumbnail Cache, Temporary Files and (once it is built) DNS Cache; on the
Applications tab, Firefox's and Google Chrome's Internet Cache. Rows, order and layout stay the
reference's; an unticked row has its lighter text.

Resting the pointer on an item that loses something shows one sentence saying what goes, in the
tip a cut name has, 2 px under the row and in line with the item's name; so does moving the focus
onto it with the keys. A safe item can have one too, for what is good to know: Temporary Files
leaves the files of the last day. Screen readers read it as the row's description. The tip is
ours; at rest the page draws nothing for it.

Ticking several rows at once (a heading's icon, Space on a selection, Check all in group) ticks
them all, also those that lose something, as the shared list does everywhere (below).

A box the person sets stays as they set it, at the next start too
([#19](https://github.com/anefzaoui/mistercleaner/issues/19)): it is saved at the click, each entry
by itself when a heading's icon ticks its group. Three kinds start unticked again: an entry that
nobody has checked yet; one that loses something, and deletes or says something else than when it
was ticked; and every one when an earlier copy of the settings had to be used, which the bar says.

An item that nothing does the job of yet keeps its place in the list and is off: its name lighter
than an unticked one's, its icon faded, its box filled with the list's grey. No click, key, menu or
heading's icon ticks it; a heading's icon ticks the others of its group. Its tip, where the others
say what goes, says "Not built yet.", and screen readers hear that and that it is off. A tick saved
for it stays in the settings and counts once the item is built, except where the item then loses
something: nobody could agree to that before.

An item whose main job is in a database is off in the same way, for another reason: this version leaves
every database whole. Its tip says "Not in this version: this is kept in a database, and Mister Cleaner
leaves databases alone for now." These are Cookies, Internet History, Saved Form Information and Compact
Databases of Edge, Firefox and Chrome, Saved Passwords of Edge and Chrome, and on the Applications tab
every entry that names nothing but databases. An item that keeps its main job (a cache, a session) can be
ticked; when it also names databases, its tip has a line saying that they stay, and its row in the results
says so behind its name. One rule tells it from the definitions (`mcl_cleaners::page::built`), with no
list of the page's own.

## Checking it against the reference

`tools/dev/compare.py` compares a shot of the page with the reference screen. The difference
above is expected in the rows with an icon of their own only, from the check box's right edge
(x 147) to the row's end (x 303): leave those out with one `--ignore 147,<top>,303,<top + 18>`
per such row. The rows not built yet differ in their name, icon and box. Every other pixel of the list, its group headings and rows without an icon
included, is compared as before.

## Selection, keys and scrolling (#112)

Every list of the window shares one behaviour (`crates/app/src/list/`), learned from Mister
Download Manager's list:

- **Selection is separate from ticking.** A click on a name selects its row; Ctrl+click adds or
  takes out a row, Shift+click selects from the anchor, Ctrl+Shift+click adds that range; a click
  on blank space clears the selection. Only an item's check box (x 134 to 148, the whole row's
  height) ticks it, and it leaves the selection as it is; a heading's icon (x 112 to 130) ticks
  its whole group: all on if any is off, else all off.
- **Keys**, while the list has them (a click in it, Tab, or the page opening): Up and Down,
  Home and End, Page Up and Page Down move the selection, Shift extends it, Ctrl moves only the
  focus; Ctrl+A selects all; Space ticks the selected rows (all on if any is off); Ctrl+Space puts
  the focused row in or out; Left goes to a row's heading, Right to a heading's first row (the
  groups don't fold); letters typed select the next name starting with them; Shift+F10 or the
  Menu key opens the context menu.
- **Scrolling** by whole rows: the wheel by the lines Windows is set to, the scroll bar's thumb,
  track (a page) and arrows (a row, repeating while held), and the keys keep the focused row in
  view.
- **Looks** (ours: the reference's states beyond rest weren't measured): the selected names in
  the selection blue while the list has the keys, in grey when another control has them; the
  name under the pointer on a light blue; a dotted focus mark around the focused name once the
  keys are in use; the scroll bar's thumb and arrows lit under the pointer and when held.
- **Context menu:** Check, Uncheck, Check all in group, Uncheck all in group, for the selected
  rows.
- **A selection box**, dragged from blank space (below the rows, or right of a name), selects the
  rows whose box, icon or name it reaches (passing beside a name selects nothing); with Ctrl it
  adds them to those already selected. Dragged past the list's top or bottom, the list scrolls,
  30 rows a second. A click beside a name still selects its row.
  The box is see-through blue (#3399FF a quarter opaque) with a #3399FF edge, ours, as Mister
  Download Manager's.
- **A cut name**, a long name the list's edge (or, in the results, the first number) cuts short,
  shows whole in a tip laid over it once the pointer rests on it for half a second, as Windows'
  lists show theirs. The tip is ours: the window's text on its background, a 1 px border.
- **Ctrl+A on the page** selects all in the tree even when another control has the keys (the tree
  wasn't clicked), and the tree takes them; not while a text field or another list has the keys.
- **Screen readers** (UI Automation through AccessKit): the tree is a tree named after its tab
  (Windows, Applications), each row a tree item with its name, its level (headings 1, items 2),
  its place among its siblings, whether it is selected, and its check box ticked or not; the
  focused row is the one said to have the focus while the tree has the keys. A reader can move
  the focus to the tree or a row (the row is selected and the tree takes the keys), select a row
  and scroll one into view. The results are a list box named Results, each row read as its
  cells. Rows out of view are there too, up to 300 around the view.
- **The results table** has the same selection and keys over whole rows, a scroll bar (17 px, at
  the panel's right edge) whenever its rows don't fit, with the numbers moved left by its width,
  and Copy (Ctrl+C or its menu): the selected rows as text, a line each, the cells apart by tabs,
  in the order shown.
  **Our own design, not measured:** the reference's results with more rows than fit were never
  observed, so this scroll bar, the columns moving left beside it, and the columns' places
  (Item at x 345, the numbers' right edges at 790, 880 and 985) are ours, not a measured
  layout. Don't treat them as pixel-exact against the reference; observe that state (in a VM)
  before matching it.

- **Sorting (#111).** A click on a results header (Item, Size, Files, Registry) sorts by that
  column, ascending; a second click sorts descending, a third goes back to Analyze's own order.
  Sizes sort by their bytes and counts by their value, not by the text shown; names as Windows
  sorts text in the user's language (Explorer's order): without regard to case, accented
  letters with their plain ones (É with E), numbers inside a name by value ("Item 2" before
  "Item 10"); where Windows can't key one name, the whole sort uses our own key (case aside,
  numbers by value, accented letters after the plain ones), never a mix of the two; rows that
  need their own code (no numbers yet) come last both ways; rows with equal values keep
  Analyze's order. The sorted header is filled with a pale tint and has a
  chevron 7 px from its right edge (up: ascending); a header under the pointer is lit, darker
  while the mouse button is held on it (ours: the reference wasn't measured in these states).
  Each header cell runs from y 154 to the line under the titles (y 178), Item from x 331 to
  700, each number column to 16 px right of its title (Registry to the panel's edge), all moved
  left with the numbers while the scroll bar shows. A click on a header leaves the keys in the
  table; the selection stays on its rows through a sort, the focused row is scrolled into view
  where the sort put it, and Copy gives the rows in the order shown. A new Analyze keeps the
  sort.

Untouched, with nothing changed by the pointer or the keys, the page is drawn pixel for pixel as
before.

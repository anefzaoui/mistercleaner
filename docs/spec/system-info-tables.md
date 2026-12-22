# System Info's tables

Our own design: these tables have no reference screen. How they look at rest (across the card in a
frame, numbers on the right, a dim dash for a missing fact) is as before; this page says how they
sort ([#111](https://github.com/anefzaoui/mistercleaner/issues/111)).

- **The cycle.** A click on a column's header sorts by it, ascending; a second click sorts
  descending; a third goes back to the table's own order. Another column starts at ascending.
- **The look.** The shared list's headers ([Custom Clean](custom-clean.md), "Sorting"): the sorted
  header has a pale tint and a chevron 7 px from its right edge (up: ascending); the header under
  the pointer is lit, darker while the button is held. Each header cell is its column's whole
  width, 24 px high. A lit or sorted title is drawn in the values' ink, for contrast. A sorted
  title that would reach into the last 14 px of its cell (every title on the right does) moves
  left to leave the chevron its room.
- **The order.** Sizes, counts, clocks, loads, speeds, voltages, dates, network addresses (IPv4
  before IPv6, a shorter prefix before a longer one), places on the bus (bus, device, function) and PCI Express links (by what they carry now) sort by their value, not
  their text. Text sorts as Explorer sorts names. Rows with equal values keep the table's order.
- **No value.** A cell that shows a dash comes last, in both directions; so does a cell with
  words where its column has numbers ("empty" under Size, "built in" under Link, "on this link" under Gateway).
- **Live values.** Each new reading keeps the sort and is put in its order, so the cores sorted
  by load change places as their loads do.
- **What follows a row.** Its icon, the selected text, an open context menu, and the masking of
  an identifying cell. A click on a header keeps the selection. Copies (the selection, a row, the
  section, the page) give the rows in the order shown.
- **Each table has its own sort,** kept while the app runs, by its page, its section and the
  column's title.
- **Keys.** A header is no keyboard stop, as in the shared list. Ctrl+A and Ctrl+C work on the
  page as before.
- **Screen readers** find each table by its section's title, its headers with their sort, and its
  rows in the order shown, each cell after its column's title. Their click on a header sorts.

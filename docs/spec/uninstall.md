# Tools > Uninstall

The installed programs, as `crates/app/src/pages/tools/uninstall.rs` draws them
([#21](https://github.com/anefzaoui/mistercleaner/issues/21)). Pixels are counted as in
[Startup](startup.md), and the strip, the frame and the table are the same ones.

## Layout

- **The strip** says how many programs are shown, and what they take together.
- **The frame:** x 267 to 868, y 103 to 616, without tabs.
- **The titles:** y 104 to 136, a line at y 137. **The rows:** 21 px each from y 138.
- **The names** take at most 326 px with their icon, so that Publisher and Install Date show whole beside
  them; a longer one is cut and shows whole in its tip.
- **The buttons:** 119 x 33 at x 879, y 103, 141, 179, 217 and 584.
- **The search box:** 116 x 23 at x 879, y 278.

## What is listed

Programs with an uninstaller of their own, from Windows' uninstall keys: the computer's, the computer's
for 32-bit programs on 64-bit Windows, and the account's. Left out, as Windows' own list does:

- system components, updates, and parts of another program;
- entries without a name, or without a way to uninstall.

A program entered twice with the same name, version and publisher is listed once.

- **Install date, size and version** are what the program's own entry says. An entry that doesn't say
  leaves the cell empty, and the strip tells how many sizes the total is made of.
- **The icon** is the one the entry names, else the one of the main program in its folder, else its
  own uninstaller's. Each path is judged before it is opened: none on another computer is.
- **What isn't there is told** in the strip: a key or an entry that couldn't be read, and a key with
  more than 5,000 entries, of which only the first are read.
- **The search box** keeps the programs that have every typed word in their name or publisher.
- Store apps aren't listed: they get their own page, Debloat > Apps ([the plan](../debloat.md)).

## Deliberate differences

- Dates are written as everywhere in the app: `2026-12-18`.
- The buttons are off, with the reason beside the list, until each change has a way back.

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

An entry that is in both of the computer's views with the same uninstaller is listed once. Two that
only look alike are two installations and two rows; when they are for different people, each says so
after its name: `(for everyone)`, `(for everyone, 32-bit)`, `(for this account)`.

- **Install date, size and version** are what the program's own entry says. An entry that doesn't say
  leaves the cell empty, and the strip tells how many sizes the total is made of.
- **The icon** is the one the entry names, else the one Windows' installer keeps for the product, else
  the one of the main program in its folder, else its own uninstaller's. Each path is judged before it
  is opened: none on another computer is.
- **What isn't there is told** in the strip: a key or an entry that couldn't be read, and a key with
  more than 5,000 entries, of which only the first are read.
- **The search box** keeps the programs that have every typed word in their name or publisher.
- Store apps aren't listed: they get their own page, Debloat > Apps ([the plan](../debloat.md)).
  From Windows 8 on, the page says that they aren't here; Windows 7 has none.

## What an uninstall starts

Not on the page yet: the rules (`crates/app/src/tools/uninstall/start.rs`) come first.

- **The entry is read again** for the question, and once more after the yes. When it isn't what was shown,
  nothing starts.
- **A product of Windows' installer** (`WindowsInstaller` is 1 and the key is a product code) is
  uninstalled by Windows' own `msiexec.exe` with `/X` and the code. What the entry says isn't used: it
  often opens "change".
- **Every other** by its `UninstallString`: the program by its full path, and the arguments as they stand.
- **Nothing is started**, and the page says why, when the uninstaller is gone, can't be looked at, isn't on
  this PC's drives, is kept online only or is no program; when the command has no quotes and fits more than
  one program, or is too long; when `NoRemove` is 1.
- **A folder written with a dot or a space at its end** (`Example Inc.`) goes by the name it has: Windows
  drops them when it makes the folder. The question shows that path, and that path is started. When
  something has the name to the letter as well, or that can't be told, nothing starts. A program whose own
  name ends so isn't started either: Windows would start another file.
- **Mister Cleaner started as administrator** would give the uninstaller the same rights without a
  question from Windows. So it starts none of the account's entries, and one of the computer only when
  its command holds no variable, names the program by its full path, and only administrators can change
  that program. One of Windows' own programs with something else to run isn't started either, except
  Windows' installer.

## Deliberate differences

- Dates are written as everywhere in the app: `2026-12-18`.
- The buttons are off, with the reason beside the list, until each change has a way back.

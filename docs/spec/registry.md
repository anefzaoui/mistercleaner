# Registry

The entries in Windows' registry that lead nowhere, as `crates/app/src/pages/registry.rs` draws them
([#20](https://github.com/anefzaoui/mistercleaner/issues/20)). Pixels are client-area pixels at
100 % display scale, in a client area of 1008 x 669; in a larger one the list stretches and the
buttons keep their distance from the bottom and the right ([A larger window](resizing.md)).

## Layout

- **The checks:** the left column, x 106 to 325: a heading, "Registry Cleaner", and fifteen checks.
- **The bar:** x 330 to 957, y 76 to 87, with the percentage right of it, from the first scan on.
- **The line under it:** y 93, bold: the check in work, then what was found.
- **The list:** a frame from x 330, y 115 to x 998, y 572, one pixel wide. Titles 34 px, rows 20 px.
  The first column holds the boxes: 42 px wide, each box 13 px, 13 px from the column's left edge.
- **The buttons:** 121 x 32 at y 582: "Scan for Issues" at x 330 ("Cancel Scan" while it runs) and
  "Fix selected Issues..." at x 877.

## What is looked for

| Check | Listed when |
|---|---|
| Missing Shared DLLs | the file a counter names isn't there |
| Unused File Extensions | the extension only names a file type that isn't registered, and holds nothing else |
| Applications | the uninstaller, the folder and every other file the entry names are gone |
| Application Paths | the program isn't there |
| Run At Startup | the program isn't there |
| MUI Cache | the program whose name is kept isn't there |

"Isn't there" stands only where Windows says so. A file on another computer, on a drive that isn't
plugged in, behind a folder that is a link to another drive or has another disk mounted on it, kept
online only or in a folder that can't be opened is not missing, and its entry isn't listed. The
rules are in `crates/registry`.

## The list

- **Problem, Data, Registry Key, User:** what is wrong, the file or name the entry holds, where it is,
  and whose it is: the account's name, or "Everyone".
- **Ticked at first** are only the entries that are proven: everything in them was understood and is
  surely gone. The others say in their tip why not. Never ticked are:
  - a file extension, and an application whose entry doesn't name its folder, or only one for
    temporary files;
  - what is in a folder that can be Windows' own (the list is `OF_WINDOWS` in `proof.rs`);
  - a startup or application path whose program is written without its ending (`C:\Tools\sync`):
    Windows may start `sync.cmd`. `C:\Tools\sync job.exe`, without quotes, is one of these when
    there is a `sync` with a program's ending;
  - a path with a variable that isn't one of Windows' own for every account (`%TOOLS%`): it may have
    changed since Mister Cleaner started;
  - the account's own startup, uninstall and application path entries when its profile goes with it to
    other PCs (a roaming profile), where the program may be.
- An entry for everyone that uses an account's own folder (`%LocalAppData%`) isn't listed: it may be
  there for another account.
- The box beside the titles ticks or unticks all; Tab reaches it, with a dotted mark around it, and
  Space presses it. Space in the list ticks the selected rows. The context menu has
  Select All, Select All of Type, their opposites, Save to text file and Copy.
- **Save to text file** writes a new file in the account's Documents folder and says where. It never
  writes over another file. It runs beside the page, which says "Saving the list..." meanwhile; when
  Documents doesn't answer for ten seconds (a server that is off), the page says so and goes on.
- **Cancel Scan** keeps what was found until then.
- The line says how many places couldn't be read. The account's `HKCU\Software\Classes` is a link in
  every Windows: it is read under its real name, `HKU\<SID>_Classes`, and shown as `HKCU`. No link key
  is followed.

## Fixing

No build people get can fix anything yet: its button is off and says so. What follows is what the page
does over a stand-in on a made-up PC, in debug and `dev` builds.

- **"Fix selected Issues..."** is on when at least one ticked issue is the account's own. Everyone's need
  administrator rights and stay; when only those are ticked, the button is off and the line beside it
  says why.
- **The question**, "Fix 9 registry issues?": a tick for a backup file, on at first, with the file's name;
  that Undo works without it; what stays, how many can't be fixed now (the list says why) and how many
  went since the scan. Continue or Cancel.
- **The issues one by one**, "Issue 1 of 9": what is wrong, the entry, its data, whose it is, why it is
  listed and what the fix removes. Previous, Next and "Fix this issue" are small buttons above that; "Fix
  all 9 issues" and Close are the box's own. A fixed issue goes on to the next.
- In neither box does Enter alone do anything; Escape closes it.
- **The backup file** is written before the first fix, with every issue that can be fixed, as a new `.reg`
  file in Documents. When it can't be written whole, nothing is fixed until the person says "Fix without
  it". Mister Cleaner never reads one back in.
- **While it works** the bar and the line show how far it is, and the scan's button is Stop: the entry it
  is at is finished, and no other goes.
- **What this copy couldn't put back** (an entry that belongs to administrators) is left out before the
  question, with that reason in the list.
- **The result** is in the line above the list, with Undo and the file's name. What was fixed or was gone
  already leaves the list; what was left stays in it, unticked, with the reason in its tip.
- **Undo** puts back everything of the last fix. An entry with something in its place again is left
  as it is; a box names each of those, with the backup file that has its names and values.
- **An undo that stopped in the middle of a key** says that only a part of it is back, and the next one
  puts back the rest: the line keeps its Undo for that. When another program wrote something in that part
  since, it is left as it is.
- After an undo the line asks for a new scan: rows don't come back by themselves.
- **"Past fixes"**, a button beside the scan's once there is a fix, shows the earlier ones in the panel that
  Custom Clean has for its earlier cleans: the date, the number of entries and what can still be done.
  Undo puts a whole fix back; "Show entries" (Enter, a double-click) lists its entries, and Undo there puts
  back the selected ones only. What stays out is named, with the backup file that has it. An entry that a
  later fix took as well comes back after that one.
- A fix stays there, with Mister Cleaner's own copy of what it removed, until the person deletes it.
  Deleting is switched off for now, as for the earlier cleans.

## Deliberate differences

- Not every issue starts ticked, and each says why it is listed.
- Nine checks can't be ticked yet, each with its reason in its tip. Windows Services stays that way: a
  wrong fix there can stop Windows from starting.
- Fixing asks once about the backup file, with a tick, and says before the first fix what stays.
- A fix can be undone from the page itself, not only from the file.
- "Save to text file" asks for no name.
- There is no "Open in RegEdit".

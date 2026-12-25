# Tools > Startup

What starts with Windows, as `crates/app/src/pages/tools/startup.rs` draws it
([#22](https://github.com/anefzaoui/mistercleaner/issues/22)). Pixels are client-area pixels at
100 % display scale, in a client area of 1008 x 669; in a larger one the frame stretches, the
buttons keep their distance from the right edge and the lowest one from the bottom
([A larger window](resizing.md)).

## Layout

- **The strip:** white, y 60 to 93, with a line under it at y 94; a line at x 256 parts the page from
  the sub-page list. It says how many entries there are, how many are off, whose they are, and what
  couldn't be read (Tahoma 12 px).
- **The frame:** x 267 to 868, y 103 to 616, one pixel wide.
- **The tabs:** y 104 to 139, at x 268, 418, 566 and 714 (150, 148, 148 and 154 wide), with a line
  under them at y 140. Their labels are centred 148 px apart, from x 344. The one in front is white with a 2 px line on top.
- **The titles:** y 141 to 173, a line at y 174. **The rows:** 20 px each from y 175, every second one
  tinted. The scroll bars are 17 px, inside the frame.
- **The buttons:** 119 x 33 at x 879, y 103, 141, 179, 217 and 584; what there is to say stands under
  them from y 260.

Each column is as wide as its longest text, up to a limit; what doesn't fit is reached with the bar
under the rows, the Left and Right keys, or the wheel with Shift. The table is
`crates/app/src/pages/table.rs`, which the other program lists use too.

## What is listed

| Key | Where it is |
|---|---|
| `HKCU:Run`, `HKCU:RunOnce` | the account's Run and RunOnce keys |
| `HKLM:Run`, `HKLM:RunOnce` | the computer's |
| `HKLM:Run32`, `HKLM:RunOnce32` | the computer's for 32-bit programs, on 64-bit Windows |
| `Startup User` | the account's Startup folder |
| `Startup Common` | the Startup folder for everyone |

- **Enabled** is Windows' own record, the one Task Manager and Settings write. Windows 7 has none:
  what its System Configuration took out is listed as off; when one of those can't be read, the strip
  says so. When the record can't be read, the entry
  says "Unknown".
- **A record is asked for by the entry's name**, and Windows says which one that is, by its own rule
  for letter case.
- **Publisher** is the company the file names. It isn't a check of the file's signature.
- **File** is the command as written, or where a shortcut leads. When there is nothing to tell about
  the file it says why first: not found, a folder, couldn't be read, not on this PC's drives, kept
  online only. "File not found" stands only where Windows says that nothing is there.
- **A file with a name that ends in a dot or a space, or that is a device's** (`a.lnk.`, `COM1.lnk`),
  stays in the list as "couldn't be read". Windows would open another file for it, or the device, so
  nothing opens it.
- **The icon** is the shortcut's own when it has one, as Explorer shows it, else the program's.
- The account is the one Mister Cleaner runs as; the strip names it.
- Every path is judged right before it is opened: one on another computer isn't opened, not for its
  icon either.
- At most 5,000 entries of one place are read; the strip says when there are more.
- Not listed: programs started by a policy, `RunOnceEx`, Winlogon's values, and the start switches of
  Store apps.

## Switching an entry

Off in every release until it has passed in the test machines (`SWITCH_STARTUP`): the buttons say so.

- **Enable** and **Disable** work on the selected entries. A box says what will be switched and what
  stays as it is, and why; nothing is written before the answer. Each entry is shown with where it
  starts from and what it starts, as two may have one name.
- **What is written** is Windows' own record of the entry (`StartupApproved`), 12 bytes, as Task Manager
  writes it: `03 00 00 00` and the time for off, `02` and eleven zeros for on. The entry itself isn't
  touched.
- **An entry that changed** (its value, or a byte of its file) isn't switched. It is compared with the
  list before the question, and with the question right before the write: one that changed then stops
  the whole switch. It is compared once more right after: a switch that hit another entry is taken
  back at once. The page says which it was: another entry, none, or one that couldn't be read.
- **"Is switched off"** is said only when the record, read again as Windows reads it, says so. Whether
  Windows then starts the program isn't looked at.
- **Undo** asks too, and shows what the entry starts now: another program may have taken its name
  since. It writes the record back byte for byte, or removes it when there was none, also after a
  restart of Mister Cleaner. A record that something else changed since stays as it is. An entry that
  can't be read whole isn't undone until it can be.
- **A switch that something else changed since** is passed over once its undo said so; the ones before it
  can still be undone.
- **A switch that failed or was cut in the middle:** the page looks up at once what stands, says so, and
  offers its undo. One that Windows refused although something was written isn't called unchanged; its
  undo leaves a record that isn't, byte for byte, as the switch wrote it. An undo is offered only when
  something was written.
- **A switch, or an undo, that Windows couldn't put on the disk** is told as open: a restart may take it
  back. Once Windows takes it, the page says what became of it: it holds, the record is as it was
  before, or it may not hold as it was made and the list is to be looked at: something else wrote the
  record, it couldn't be read, or only some of the switch's entries stand so. That is said once, after
  the words of an order that is under way.
- **When it isn't known what can be undone** (another Mister Cleaner has the record of changes open, it is
  damaged, or Mister Cleaner runs as administrator), Undo says that, and the page's next reading looks again.
- **Off, with the reason:** an entry that is the whole computer's; one that runs once; one whose record,
  value or file can't be read whole; one whose name isn't whole text, or that Windows takes for
  another's (it ends in a dot or a space, or is a device's); a file that shares its record with another;
  Windows 7, and a Windows whose version can't be told.
- A file in the Startup folder that is larger than 1 MB, which a shortcut never is, counts as one that
  can't be read whole: the button says so once it is pressed.
- Started as administrator, Mister Cleaner doesn't switch the account's entries: the buttons are off and
  say to start it normally.

## Deliberate differences

- Entries that are off are drawn in the quieter ink.
- Undo is ours: it takes back the last switch. Delete and Save are off, with the reason under them,
  until they are built.
- The Scheduled Tasks, Context Menu and Windows Services tabs say that their lists come later.

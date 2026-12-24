# Tools > Startup

What starts with Windows, as `crates/app/src/pages/tools/startup.rs` and `startup/more.rs` draw it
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
- **The buttons:** 119 x 33 at x 879, y 103, 141, 179 and 584.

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

## Deliberate differences

- Entries that are off are drawn in the quieter ink.
- The buttons are off, with the reason under them, until each change can be undone exactly.
- The Scheduled Tasks, Context Menu and Windows Services tabs hide Windows' own entries behind a tick
  above "Save to text file...", and say how many.

## The other tabs

Only read, like the first. What an entry means is worked out in `crates/startup`, which gets the
answers as they came; `crates/app/src/win32/startup_tabs.rs` asks Windows.

| Tab | Asked from | What starts it, as shown |
|---|---|---|
| Scheduled Tasks | Task Scheduler's own COM interface: each folder, hidden tasks too, and each task's definition (its XML) | its triggers in words |
| Windows Services | the service manager; the library behind `svchost` and the mark for deletion from the service's key | how it starts, by its settings; whether it runs has a column of its own |
| Context Menu | `Software\Classes` of the account and of the computer, and the manifests of the account's packages | what is right-clicked: files, folders, drives, the desktop, inside a folder |

- **Enabled:** a task's own switch; a service that isn't "Disabled"; a menu command without
  `LegacyDisable`; a menu handler whose class isn't on Windows' list of blocked ones and wasn't
  spoiled by another tool. "Unknown" when Windows doesn't let it be read. A menu entry that the
  account and the computer both have is one row, as Windows makes one of it: each value is the
  account's, else the computer's, so a `LegacyDisable` in either switches it off.
- **File:** what the entry starts first, and how many more. For a class it is the class's library, in
  the 64-bit view, else in the 32-bit one (then only 32-bit programs show the entry); for a
  .NET class the class's own file; for a service in `svchost` the service's library. A class key that
  Windows refuses is told as "its class couldn't be read", and later places aren't taken for it.
- **Windows' own** is hidden only when everything known says so. A task: it stands below
  `\Microsoft\Windows\`, and every file it starts names Microsoft and is in the Windows folder. A menu
  entry: its file names Microsoft and is in the Windows folder. A service: its file names Microsoft. A
  file that is missing or can't be read, or a program that only does what it is told (`cmd`,
  `powershell`, `rundll32`, `dotnet`, `srvany`, .NET's and the script components' loaders, `svchost`
  without a library...), is never Windows' own. Nor is an entry whose arguments, task data,
  working folder or service parameters name a place outside the Windows folder, or couldn't be read.
  Recognised there: a path from a drive (`C:\App\a.dll`), a share or the root (`\App\a.dll`,
  `/App/a.dll`), one that goes up (`..\`), one with a variable that has no value, an address. Not
  recognised: a bare name (`a.dll`) and a path that starts with a folder's name (`App\a.dll`); values
  in keys below a service's `Parameters` aren't read. The company is what the file says of itself, not a
  check of its signature.
- While files are being looked at, an entry that may be Windows' own waits; the others show at once.
- **A slow PC:** a reading that gets no answer in ten seconds is left behind. The next one looks first
  at the entries whose files aren't known yet, and at the one that was in the way after those.
- **Names in resources** are loaded from the file as data, only from this PC's drives. When that
  fails, the entry goes by its key, and says so. No handler's code is loaded: a handler goes by the
  name it is registered with.
- **Said, not left out:** a damaged task ("damaged, couldn't be read"), a task or a service Windows
  doesn't let be read, folders and places that were refused, a service marked for deletion, and what
  Windows refused to say of a service (its library, its parameters, that mark, a late or a triggered
  start): never taken for a "no". Without
  an administrator's rights Windows leaves out the tasks the account may not see; the page says that too.
- **No impact figure:** Windows has none that is documented for these entries, so none is shown.
- **Not listed:** drivers; the copies Windows makes of one service for each account; menu commands
  that only programs may start; classic menu entries of single file types.

### Switching them (designed, not built)

Through the change engine, like the first tab: preview, question, journal, undo.

| | Off | The way back | Can't be switched |
|---|---|---|---|
| Task | its own switch, through Task Scheduler | the switch as it was, when the definition is still the one that was listed | a damaged one; one that Windows refuses also to administrators |
| Service | start type "Disabled"; it isn't stopped | the old start type and its "delayed" mark. For one that somebody else switched off the old type isn't known: "Manual" is offered, and the question says so | one marked for deletion; protected ones (antivirus). Microsoft's belong to Debloat > Services and tasks |
| Menu command | `LegacyDisable` in its key | the value removed, or put back as it was | a key that belongs to Windows itself |
| Menu handler, a package's entry | its class on the account's list of blocked ones | the value removed, or put back as it was | one blocked for the whole computer, without an administrator's rights |

Blocking works by class: the question has to name every place the class appears in. For a service
it has to name the services that need it.

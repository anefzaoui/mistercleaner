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

- system components, and parts of another program;
- entries without a name, or without a way to uninstall;
- entries of Windows' installer whose product it doesn't know: what an uninstalled program left behind.

An update that has an entry of its own is listed like a program: Windows' own list does the same, and
marks it in no column.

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
- Store apps aren't listed: they are in Debloat > Apps ([the plan](../debloat.md)).
  From Windows 8 on, the page says so; Windows 7 has none.

## What an uninstall starts

Uninstall starts the selected program's own uninstaller, never silently, and what it leaves behind isn't
touched. The next one waits until the program that was started has closed. Many uninstallers go on in a
copy of themselves, which can't be seen, so two may be open at once. The rules are in
`crates/app/src/tools/uninstall/start.rs`.

One constant opens it for people (`UNINSTALL` in `crates/app/src/abilities.rs`), asked at the button and
again at the start itself (`crates/app/src/win32/uninstaller.rs`). For the project's own tests it is closed
on every PC: they start one only inside a Hyper-V machine whose script asked for it
(`MCL_UNINSTALL_START=1`).

- **A question comes before every start.** That Mister Cleaner can't undo it stands first, then the whole
  command; both stay in sight while the rest scrolls, and in a window too low for them the button can't be
  pressed. Then the program, its publisher, its
  version and whom it is installed for. When an uninstaller that isn't waited for any more may still be
  open, it says that too. What a program wrote about itself stands after a label, cut to one line: it can't
  push the command away or pass for Mister Cleaner's own words. The question says that the uninstaller may
  begin to remove at once, without another question, that it decides what goes, and who gives administrator
  rights. It can't be switched off and its answer isn't kept.

- **Rows of an earlier reading** say so above the list, when it couldn't be read again.
- **The entry is read again** for the question, and once more after the yes. When it isn't what was shown,
  nothing starts.
- **A product of Windows' installer** (`WindowsInstaller` is 1 and the key is a product code) is
  uninstalled by Windows' own `msiexec.exe` with `/X` and the code. What the entry says isn't used: it
  often opens "change". A command that names `msiexec` is started as it stands, and only when it is `/X` or `/I` with a
  product code and nothing more.
- **Windows' installer has to know that product by the name in the list.** An entry can hold any product's
  code. The name comes from the installer's own records, which only administrators write; the question
  shows it. When it is another one, or there is none, nothing starts.
- **A command that is silent by itself isn't started** (`/S`, `/quiet`, `/qn`, `/VERYSILENT` and the like), and
  never changed to make it ask. The page points to Windows' Settings. Windows' separate command for silent
  uninstalls (`QuietUninstallString`) is never used.
- **Every other** by its `UninstallString`: the program by its full path, and the arguments as they stand.
- **Nothing is started**, and the page says why, when the uninstaller is gone, can't be looked at, isn't on
  this PC's drives, is kept online only or is no program; when the command has no quotes and fits more than
  one program; when `NoRemove` is 1.
- **No scripts:** not a `.bat` or `.cmd`.
- **In the Windows folder only what is known is started:** Windows' installer and `rundll32`, only from
  `System32` and `SysWOW64` and by the rules here, and the uninstallers that old installers put into that
  folder itself: InstallShield's (`IsUninst`, `uninst`, `IsUn` or `unin` with a language's number), Visual
  Basic's (`st5unst`, `st6unst`), Installer VISE's (`unvise32`) and Setup Factory's (`iun506`, `iun6002`).
  Every other program there is refused, also one nobody has thought of, and the page says that Mister
  Cleaner doesn't know it and to use Windows' own list. Somewhere else a copy of one of Windows' programs
  that do what they are told (`cmd`, `powershell`, `msbuild`, `reg`, `explorer` and the like) is refused by
  its name.
- **What an old uninstaller is told** is judged too: the file it follows (`-f` and the like) has to be on this
  PC, and the library it loads (InstallShield's `-c`) has to be there, by its full path and ending in `.dll`.
  With `-y` or `-a` it wouldn't ask, so it isn't started.
- **A program goes by the path it really has**, as Windows gives it for the opened file. A drive may keep
  `POWERS~1.EXE` beside `powershell.exe`, and a drive's letter can stand for a folder (`subst`), the Windows
  folder too: the long name in the real folder is judged, shown and started. When Windows doesn't say it,
  or it is on another computer, nothing starts.
- **`rundll32`** is started only with a library that is on this PC and none of Windows' own, which start
  whatever they are told; the exception is Windows' own `dfshim.dll` with its function `ShArpMaintain`,
  spelled so, which uninstalls ClickOnce programs. Its other functions open such a program. The library is
  named by its full path, ending in `.dll` and without a link in it, or it is `dfshim.dll` alone: any other
  text Windows looks for in several places. Its function is named, not given as a number (`#1`), which
  doesn't say what it does.
- **The question shows all of it, or nothing is started:** a command over 1,000 characters, or with
  characters that can't be seen, look like a blank or turn the text around, is refused.
- **A folder written with a dot or a space at its end** (`Example Inc.`) goes by the name it has: Windows
  drops them when it makes the folder. The question shows that path, and that path is started. When
  something has the name to the letter as well, or that can't be told, nothing starts. A program whose own
  name ends so isn't started either: Windows would start another file.
- **Mister Cleaner started as administrator** would give the uninstaller the same rights without a
  question from Windows. So it starts none of the account's entries, and one of the computer only when
  its command holds no variable, names the program by its full path, and only administrators can change
  that program and every file and folder its arguments name (`java -jar x.jar` runs what is in that file).
  When an argument can't be judged, such as a path from another folder or a web address, nothing starts
  either; the page says to start Mister Cleaner normally or to use Windows' own list. One of Windows' own
  programs with something else to run isn't started either, except Windows' installer. Mister Cleaner never raises itself for an uninstall: an uninstaller that needs
  administrator rights asks for them through Windows.

**What this doesn't see:**

- A copy of one of Windows' programs outside the Windows folder that was given another name isn't known for
  what it is.
- What the file says that an old uninstaller follows isn't read, nor what a library's function does that
  another maker's `rundll32` command names: it is known by its name only.
- The path and the arguments are compared after the yes, not the file itself. An uninstaller that is
  replaced at the same path between the question and the start isn't noticed. Without an administrator's
  rights of our own, whoever can do that has the account's rights already.
- Without an administrator's rights Windows "opens" the program, as a double click does. What that starts
  can be changed in the account's own settings for programs, by any program of the account.

- As administrator, what the arguments name is judged, not everything a program makes of them: a name it adds
  an ending to (`node remove` reads `remove.js`), an option written together with a name (`-Iopen.js`), what is
  inside a named folder, and files beside the program that no argument names. It matters only when such a file
  can be changed by other programs although only administrators can change its folder.

### What the page says

| When | Beside the list |
|---|---|
| Windows asked for permission: the answer was No, or none came | It wasn't started: Windows didn't get the permission |
| It didn't start | Windows' error number |
| It is open | Its window is to be followed, or looked for on the taskbar: Windows may not bring it to the front. The button waits. "Don't wait for it" under it, also while it is being started |
| It is open, and the entry has been away for half a minute | The program is no longer in the list, but its uninstaller is still open; the list is read again. The button still waits, and "Don't wait for it" stays. An entry that is only written anew is back sooner, and one that comes back later is told as open again, with the list read again |
| "Don't wait for it" was pressed | That Mister Cleaner no longer waits, and that it may still be open. The button is there again and the list is read again. The uninstaller isn't touched, and when it closes after all, the lines below are said |
| Whether it has closed can't be seen (Windows gives nothing to follow, or the watching ended) | That, and the list is read again |
| It has closed | The entry is read again, every 2 seconds for 10 minutes: many uninstallers go on in a copy of themselves |
| The entry is gone | The program is no longer in the list, and the list is read again |
| The entry is gone, but the list has another program of the same name | That this entry is gone and another one of that name is there, maybe a newer version: an update may write itself under a new key |
| The entry is there | It is still in the list: cancelled, or still at work |
| The entry is there, and Windows' installer was busy with another program | To try again when that has finished, and to restart Windows first if it doesn't: an installer that hangs keeps every other one waiting |
| The entry can't be read | Whether it is still installed isn't known |

Another program's question, reason or uninstaller doesn't end the looking: what becomes of the ones before
is said after its news, the last two in short, their names cut to 20 characters. In a window of the
smallest size all of it ends above the buttons under it; where it needs the room, the line on Store apps
isn't shown.

The uninstaller's own exit code is believed only from Windows' installer (cancelled, busy, a restart is
needed): others use the numbers as they like.

## Deliberate differences

- An entry that is in both of the computer's views with the same uninstaller is one row; Windows' own
  list shows it twice, unless it is a product of Windows' installer: then it shows one row too.
- A name too long to be one isn't read: the row goes by its key. Windows' own list shows the first 259
  characters of any longer name.
- A product of Windows' installer goes by the name in its entry. Windows' own list shows the installer's
  own name for it, and one row for a product whose entry stands for the computer and for the account too.
- Not yet: an entry whose name is only a text inside a program file (`DisplayName_Localized`). Windows
  writes a few of its own parts so, such as Remote Desktop Connection.
- Dates are written as everywhere in the app: `2026-12-18`.
- The buttons are off, with the reason beside the list, until each change has a way back.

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
| ActiveX and Class Issues | every file a class (`CLSID`) is made by is gone, and nothing can stand in for it |
| Type Libraries | none of its files is there, in any version |
| Applications | the uninstaller, the folder and every other file the entry names are gone |
| Fonts | the file isn't there, for a font registered by its whole path |
| Application Paths | the program isn't there |
| Help Files | the file isn't there in the folder that is named for it |
| Run At Startup | the program isn't there |
| MUI Cache | the program whose name is kept isn't there |

"Isn't there" stands only where Windows says so. A file on another computer, on a drive that isn't
plugged in, behind a folder that is a link to another drive or has another disk mounted on it, kept
online only or in a folder that can't be opened is not missing, and its entry isn't listed. The
rules are in `crates/registry`.

**Classes, type libraries, fonts and help files are listed more rarely.** An entry of these four isn't
listed at all when a path in it is in a folder that can be Windows' or Microsoft's own, on another
drive than Windows', or written with a short name (`PROGRA~1`). One exception: a font in the account's
own font folder is listed and not ticked. What else keeps an entry off the list:

- **A class:** any path in it that leads somewhere (another server, a handler, an icon); a text about
  its servers or its icon that Mister Cleaner doesn't understand; a bare file name, `ole32.dll` and
  `mscoree.dll` among them; a key that isn't known only to describe it, such as `TreatAs`,
  `AutoConvertTo` or `ShellFolder`; a list that Windows Installer wrote, since it can put the file
  back; an `AppID` that names a service or another computer.
- **A type library:** a file that is there for any version, language or kind of program, also when the
  path has a number behind it (`a.dll\3`); a help folder that is there; an assembly that .NET programs
  use in its place.
- **A font:** a bare file name. It is in Windows' own folder, and Windows' optional features bring and
  take such fonts.

Classes, type libraries and fonts are read for the account and for everyone, help files for everyone
only. Classes and help files are read in both views of a 64-bit Windows; type libraries and fonts are
one key for both. The classes of 32-bit programs are behind another link of Windows' own
(`Wow6432Node\Classes`): they are read in `Software\Classes\Wow6432Node\CLSID`.

## The list

- **Problem, Data, Registry Key, User:** what is wrong, the file or name the entry holds, where it is,
  and whose it is: the account's name, or "Everyone".
- **Ticked at first** are only the entries that are proven: everything in them was understood and is
  surely gone. The others say in their tip why not. Never ticked are:
  - a class or a type library: another program may still ask for it;
  - a help file whose folder is still there;
  - a file extension, and an application whose entry doesn't name its folder;
  - a startup or application path whose program is written without its ending (`C:\Tools\sync`):
    Windows may start `sync.cmd`;
  - a path with a variable that isn't one of Windows' own for every account (`%TOOLS%`): it may have
    changed since Mister Cleaner started;
  - the account's own startup, uninstall and application path entries when its profile goes with it to
    other PCs (a roaming profile), where the program may be.
- An entry for everyone that uses an account's own folder (`%LocalAppData%`) isn't listed: it may be
  there for another account.
- The box beside the titles ticks or unticks all. Space ticks the selected rows. The context menu has
  Select All, Select All of Type, their opposites, Save to text file and Copy.
- **Save to text file** writes a new file in the account's Documents folder and says where. It never
  writes over another file.
- **Cancel Scan** keeps what was found until then.
- The line says how many places couldn't be read. The account's `HKCU\Software\Classes` is a link in
  every Windows: it is read under its real name, `HKU\<SID>_Classes`, and shown as `HKCU`. No link key
  is followed.

## Deliberate differences

- Not every issue starts ticked, and each says why it is listed.
- Five checks can't be ticked, each with its reason in its tip: Installer, Obsolete Software, Start
  Menu Ordering, Sound Events and Windows Services. Windows Services stays that way: a wrong fix there
  can stop Windows from starting.
- "Fix selected Issues..." is off until each fix has its backup and its undo.
- "Save to text file" asks for no name.
- There is no "Open in RegEdit".

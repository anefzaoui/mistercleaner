# Tools > Software Updater

Which installed programs have a newer version, as `crates/app/src/pages/tools/updater.rs` draws it
([#24](https://github.com/anefzaoui/mistercleaner/issues/24)). The rules are in `crates/updater`,
winget is asked in `crates/app/src/win32/winget.rs`. Pixels are as in [Startup](startup.md), whose
strip, frame, table and buttons it shares, without the tabs: the titles are at y 104 to 136.

## Before anything is asked

Opening the page asks nothing and goes nowhere. It looks at three things on this PC: Windows'
version, whether Mister Cleaner runs as administrator, and whether Microsoft's description of
winget's interface is beside the program. When one of them rules winget out, the page says so at
once and "Check now" is off.

Else it says what "Check now" does: which source is asked, that it goes online, and what is sent.

## What is asked

winget's interface for programs, `Microsoft.Management.Deployment`, not its command line, whose table
is translated and cut to the window's width.

- Only the source `winget` is asked, not the Microsoft Store.
- winget compares the source's list with the programs on this PC, then fetches the details of the
  newer versions from Microsoft's server.
- A source with terms isn't opened. Mister Cleaner accepts no terms, a source's or a program's.
- "Cancel" goes back at once; winget ends what it is doing by itself.
- After 10 seconds without a sign from winget the page says that it didn't answer in time.

## Why there may be no list

| The page says | When |
|---|---|
| This Windows has no winget | Windows 7, 8.1, and 10 before version 1809 |
| winget isn't there for this account | its class isn't registered: App Installer is missing |
| Mister Cleaner runs as administrator | an elevated program would have to trust what the account registered |
| Windows doesn't say whether Mister Cleaner runs as administrator | taken as if it did |
| This copy can't ask winget yet | `Microsoft.Management.Deployment.winmd` isn't beside the program |
| winget is switched off | a policy of the PC |
| winget's source has terms | with their addresses |
| winget couldn't reach its source, couldn't give the list | with winget's error code |
| winget didn't answer in time | |

## The list

The box, the name with the program's own icon, the installed version, the latest version, a note, the
publisher and the source. The note stands before the publisher so that it is in view in the smallest
window; it says:

- **Installed version not known:** the program doesn't tell its version, so the one offered may be
  the same. Not ticked at first.
- **Held back:** there is a newer version, but winget doesn't offer it: the program is pinned, or no
  installer fits this PC. winget's interface doesn't say which. Drawn in the quieter ink; its box
  can't be ticked.
- **Updates itself:** known to do so, from a short list in `crates/updater/src/list.rs`. Not ticked at
  first.

The strip says how many there are, how many are held back, and how many couldn't be read. With no rows and some unread, the page says
both, and not that all is up to date. Versions
sort by their numbers: 4.10 after 4.9. Programs that winget doesn't know aren't listed.

## Updating (switched off)

"Update ticked" and "Update selected" are drawn off, with the reason under them. The constant is
`UPDATE_PROGRAMS` in `crates/app/src/abilities.rs`. What is written behind it:

1. The question names each program with both versions. It says that an update can't be undone, and
   that winget can't tell beforehand which installers need a restart or administrator rights.
2. One after the other: the installed version is read again (another one than shown: left alone), the
   version shown is installed, and the installed version is read again. "Updated" is said only when
   it is the new one.
3. A failure doesn't stop the others. "Stop" works between two programs. After an installer that
   restarts Windows none is begun.
4. Each result stands in the row's note, with winget's error code and the installer's own.

A result says that nobody knows whether something was installed only when winget had been told to
install it.

### An exception to the rule on undoing

An update has no exact way back, and Mister Cleaner changes nothing that can't be undone. Updating
other programs is a named exception to that rule, on these terms:

- A clear question comes before every update. It names each program and says that there is no way
  back. Several programs are never updated without a question that names each of them.
- Where Windows can make a restore point, one is made first. This isn't written yet.
- `UPDATE_PROGRAMS` stays `false` until the question, the restore point and a run in a test machine
  are done.

## The portable copy

It always starts as administrator, so for now it shows no list, and says why.

## The file it needs

`Microsoft.Management.Deployment.winmd`, beside `mistercleaner.exe`: from Microsoft's own NuGet
package `Microsoft.WindowsPackageManager.ComInterop` (MIT). It isn't packed yet; its licence goes into
ATTRIBUTION.md and into the zip's licences with it.

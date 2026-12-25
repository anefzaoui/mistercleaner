# Debloat: where everything goes

**Being built.** Apps lists the Store apps and removes none yet ([below](#the-apps-page-today)); the
other pages only say what they will hold. This is the layout agreed on
[#143](https://github.com/anefzaoui/mistercleaner/issues/143). Whoever builds a page follows it; a
change to it is agreed there first. Building starts once the change engine is in use
([#18](https://github.com/anefzaoui/mistercleaner/issues/18),
[#127](https://github.com/anefzaoui/mistercleaner/issues/127),
[#19](https://github.com/anefzaoui/mistercleaner/issues/19)). Coming from another tool? See
[Coming from another debloater](coming-from-another-debloater.md).

## The pages

Debloat is one new section in the sidebar, with 13 pages:

| Page | What is on it | Issue |
|---|---|---|
| Apps | Store apps: Windows' own, other Microsoft apps, games, promoted apps, the PC maker's, codecs; Edge, OneDrive and old Teams; stopping apps from coming back | [#30](https://github.com/anefzaoui/mistercleaner/issues/30) |
| Windows components | Optional features, features on demand, old components, printing and scanning, server administration tools, virtual machines and Linux | [#30](https://github.com/anefzaoui/mistercleaner/issues/30) |
| Privacy | Diagnostic data, ads and tips, activity history, search and Bing, location, speech and typing, what apps may use, account and sync | [#31](https://github.com/anefzaoui/mistercleaner/issues/31) |
| AI features | Copilot, Recall and Click to Do, the AI parts of Windows, AI inside apps | [#31](https://github.com/anefzaoui/mistercleaner/issues/31) |
| Edge and other programs | Microsoft Edge, other browsers, Office, developer tools, graphics drivers | [#143](https://github.com/anefzaoui/mistercleaner/issues/143) |
| Update settings | Windows' own pause (at most 35 days, it ends by itself), restarts and notices, which updates and when, drivers, sharing downloads, Windows Insider; turning off the daily automatic installation of updates, the one other setting here that can delay security updates: off by default, with a clear warning before it is turned on, a reminder while it is active, and one click back | [#34](https://github.com/anefzaoui/mistercleaner/issues/34) |
| Performance | Power and start-up, visual effects, games and graphics, background work, storage | [#33](https://github.com/anefzaoui/mistercleaner/issues/33) |
| Services and tasks | Windows' services and scheduled tasks that belong to no other feature | [#32](https://github.com/anefzaoui/mistercleaner/issues/32) |
| Network | DNS, block lists (the hosts file), sharing and discovery, IP settings | [#35](https://github.com/anefzaoui/mistercleaner/issues/35) |
| Security | Hardening Windows and the network, remote access, drives and devices; protections, to check and turn back on | [#36](https://github.com/anefzaoui/mistercleaner/issues/36) |
| Taskbar and Start | Taskbar, clock and tray, Start menu, notifications | [#37](https://github.com/anefzaoui/mistercleaner/issues/37) |
| File Explorer | Files and folders, navigation pane, right-click menu, default apps and file types | [#37](https://github.com/anefzaoui/mistercleaner/issues/37) |
| Desktop and input | Icons and wallpaper, window snapping, mouse, keyboard and touch, lock and sign-in screen, sounds, messages | [#37](https://github.com/anefzaoui/mistercleaner/issues/37) |

A search covers all 13 pages, and a filter shows what applies to this PC. There is no "apply all".

## The Apps page today

- It lists the Store apps installed for the account Mister Cleaner runs as, in the groups of the
  table above, and two more: **Other apps**, which fit no other group, and **Needed by Windows**,
  the parts of Windows and what other apps rely on. Those are shown and will never be offered for
  removal.
- Each app has its icon, name, publisher, version, the day it was installed or last updated
  (Windows 10 and later give it) and the size of its files. A fact Windows doesn't give is said to
  be missing.
- Libraries and language parts are only counted.
- The group comes from the app's package name, which is the same in every language
  (`crates/debloat/data/store-apps.tsv`); a name that isn't there goes by its publisher.
- The search on the page finds apps by name, publisher or package name. The search over all pages,
  and the filter for this PC, come with the pages whose items have a range of Windows versions.
- Windows 7 has no Store apps: the page says so.

### Removing apps

Not open yet: in every version people get the button is off and the rows have no boxes. It works in a
debug or `dev` build with `MCL_APP_REMOVAL=1` inside a virtual machine, until it has been measured
there what goes with an app (`closed` in `crates/app/src/own_changes/door.rs`).

- Tick apps, then **Remove...**. Several ticked at once (Space, the menu, a group) takes only apps
  Windows says came from the Microsoft Store and that are still there; any other is ticked by itself.
  There is no box for all.
- An app that has to stay has no box, and its row says why: what Windows or other apps need, Linux
  systems and the Android one, apps other packages add to, and whatever couldn't be read. A name
  nobody has looked up yet stays when its publisher is the one of Windows' own parts. Microsoft Edge too: its package
  is only its entry in Windows. So is every other package whose program is installed elsewhere (its
  manifest says so, or none of the programs it starts is in its folder), and one of which that can't be
  read: the program would stay, and be said to be removed.
- Another page at work (Startup, also while its question is open) is waited for, and the page says so.
  Once it is done, this page goes on by itself. After the yes, and for **Put back**, it waits ten seconds
  at most, then says that nothing was done; the ticks stay.
- One question before every removal. What is lost stands first, then each app by its name: what the
  person may lose with it, and whether it can come back. An app has its own box there, not ticked,
  when it may hold work that is nowhere else (a game's progress too), or work that an account keeps only
  in part (notebooks, tasks, boards), when nobody has looked up what it holds, when files may no longer
  open without it (codecs), or when no way back is known: without that box the app stays. The box names
  what may be lost and, where no way back is known, that too.
- An app the Store no longer has (`LEFT_THE_STORE` in `crates/debloat/src/apps.rs`) has no known way
  back, also when Windows keeps its files: that they bring it back isn't shown yet. For some (Paint 3D,
  3D Viewer, Maps and others) Microsoft says so; the others (OneNote for Windows 10, Whiteboard, Skype,
  Cortana and others) weren't offered there when we looked, on 25 December 2026 (US).
- That list goes stale. Of every other app from the Store the question says that the Store may still
  have it, with a link to its page there to look first; the question stays open meanwhile.
- What apps hold is a table (`WORK` in `crates/debloat/src/apps.rs`): only in the app, in an account
  the app needs, in files that stay, or settings only. Where sources differ, it counts as only in the
  app. Of an app that isn't in it the question says that it isn't known.
- Each app is read again before it goes. One that was updated, went, or comes back in another way
  than the question said is left alone, and the result says so.
- "Removed" is said only when the app is gone in every version. An app Windows gave no answer for is
  "Not known yet"; that is looked at again whenever the results are opened, and settled after ten
  minutes: an app that is still there then, and that Windows doesn't say it is at work on, wasn't removed.
  After a crash the ten minutes count from the first look, as the computer may have been off since.
- An app that others run on, or add to, stays: Windows would remove those with it, without a word.
- **Removed apps** lists what became of each, and the earlier removals from the journal. **Put back**
  is a try with the files Windows may still have, never the app's data. **Open in the Store** opens
  the app's page, only when pressed.
- The journal keeps what was; the list compares it with what Windows has now. An app that was put back,
  or wasn't removed, and is gone all the same says so, and can be put back where there is a way back now.
  The way back of every row is the one there is today, not the one there was on the day of the removal.
  One that can't be looked at isn't called gone.
- Started as administrator, or as another account, Mister Cleaner removes nothing here: apps belong
  to the account that uses them.

## What lives elsewhere

| Place | What lives there | What it only links to |
|---|---|---|
| Custom Clean | All cleaning, telemetry logs and Windows Update's download cache included | |
| Tools > Uninstall | Programs with an uninstaller of their own, the PC maker's included | Store apps: Debloat > Apps. Windows features: Debloat > Windows components |
| Tools > Startup | Programs that start with Windows; other makers' services, tasks and right-click entries | Windows' own: Debloat > Services and tasks, and File Explorer |
| Tools > Software Updater | Updating installed programs; it installs no new ones | |
| Tools > Repair (a new page) | Repairing Windows' files, resetting Windows Update, resetting the network | |
| Tools > Windows Update (proposed in [#80](https://github.com/anefzaoui/mistercleaner/issues/80)) | Listing and installing updates, and hiding driver and optional ones | Pause, restarts and the driver policy: Debloat > Update settings |
| Options > Privacy | Mister Cleaner's own privacy | Windows' privacy: Debloat > Privacy |
| Options > Settings | Presets, profile files, the command line | |
| Health Check | Finding harmful tweaks and protections that are off, and offering to repair them | Privacy settings: Debloat > Privacy |

## One home for everything

1. **No switch exists twice.** Where people would also look, that place links to the home.
2. **By part of Windows, not by method.** A service, a scheduled task or a policy goes with the
   feature it controls. Services and tasks holds only what belongs to no feature.
3. **One owner for each setting.** Two items never write the same registry value or change the
   same service.
4. **Packages in Debloat, installers in Uninstall.** A Store app (AppX or MSIX) goes in
   Debloat > Apps, a program with its own uninstaller in Tools > Uninstall. Edge, OneDrive and old
   Teams are the exception: they go in Debloat > Apps.

## Kinds of item

Every change is previewed first and goes through the change engine
([Architecture](ARCHITECTURE.md#the-change-engine-crateschanges)). How risky an item is shows as a
mark on the item; it doesn't decide the page.

| Kind | How it behaves |
|---|---|
| Switch | Its own switch, which shows the current state and has an exact undo |
| Remove | Removes an app or a component, and says before the click whether and how it can come back. Several apps can be ticked; the preview lists each one |
| Confirm | A switch or a removal that first asks a question of its own, saying what it breaks |
| Repair | A protection: shows its state and turns it back on; to turn it off, it only opens Windows' own page |
| Clean | Cleaning, in Custom Clean: the preview lists what would go |
| Tool | A list or a picker of its own, such as the DNS servers |

## Protections are never turned off

Mister Cleaner shows protections that are off and turns them back on. It never turns one off, not
even behind a question. For someone who wants to, the item opens Windows' own page. Also not
offered: what breaks Windows and what stops security updates (turning the update service off,
blocking its servers and the like; security updates can't be hidden or uninstalled either). The one
exception is the daily automatic installation of updates, which Update settings can turn off with
the safeguards above.

## Which Windows an item works on

- Each item names the Windows versions, builds and editions it works on, from Windows 7 SP1 to 11.
- **An item ships only with a confirmed range:** from Microsoft's documentation, or tried in a
  virtual machine of that Windows. Until then the range is "to check" and the item stays out.
- A policy's documented range is not always the setting's: an older Windows or an edition that
  Microsoft doesn't list means "to check", not "no".
- A Store app is listed when it is installed, whatever the build.
- An item outside its range is not a dead switch: it is listed as not for this PC, with the
  reason ("From Windows 11 22H2; this PC has Windows 10").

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

## Edge, OneDrive and others today

The Apps page's second tab lists ordinary programs that many people want to remove: Microsoft Edge
and its WebView2 Runtime, OneDrive, classic Teams with its machine-wide installer, and Office's
preinstalled apps (Click-to-Run). It only shows them. For the selected one it says whether it can be
removed on this PC, what is lost, what stays and how it is installed again:

| Program | Can be removed | The way back |
|---|---|---|
| Microsoft Edge | Windows 7 and 8.1; Windows 10 22H2 and Windows 11 23H2 or later in the European Economic Area, by the region chosen when the PC was set up, unless the organisation's policy keeps it. Mister Cleaner never fakes a region and never forces the uninstaller | Install it again; on Windows 7 and 8.1 no version after 109 |
| WebView2 Runtime | Never: other programs draw their windows with it | |
| OneDrive | Windows 7, 10 and 11. It is a part of Windows 8.1 | Install it again and sign in. On Windows 7 personal accounts don't sync any more (Microsoft ended it on 1 March 2022). Files that exist only in the cloud stay there |
| Classic Teams | Yes | None: Microsoft ended it, and the new Teams replaces it |
| Office (Click-to-Run) | Yes | Install it again with the account it belongs to |

To settle before Office's removal is built: each language of an Office product has its own uninstall
entry, and the page shows them as one row. The removal has to go through all of them, or name the
language it removes.

What couldn't be read is "Not known", never "Not found". The region is read from the place in the
registry that Windows is known to keep it in; Microsoft documents the rule, not that place.

## The AI features page today

It lists Copilot, Recall, Click to Do, the AI parts of Windows and the AI in Paint and Notepad, each
with its state (installed, available, depends on the PC, off, off by policy, not installed, needs a Copilot+ PC, not in
this Windows, not known) and where that is known from. Their switches come later and join the rows.
"Available" means that nothing the page reads turns it off: a feature's own switch isn't read yet.
Windows has no documented mark for a Copilot+ PC, so the page says whether there is a neural
processor and doesn't guess its speed: what needs one then "depends on the PC". Copilot is looked
for as a Store app and where Edge's updater installs it.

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

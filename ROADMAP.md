# Roadmap

What is planned for Mister Cleaner, what is being built, and what is done. Each item links to
its issue, where the details and the discussion are. Released changes are in
[CHANGELOG.md](CHANGELOG.md).

✅ done · 🔄 being built · 📋 planned · 🔍 looking into it

Every pull request updates this file in the same pull request: it moves its item (or adds it), and
an internal step adds or ticks a sub-line under the item it belongs to. Keep the statuses true, and the words public-safe: no security details beyond what the
changelog says.

## Next version

- 🔄 First UI: every section and sub-page laid out pixel for pixel, with placeholder content ([#1](https://github.com/anefzaoui/mistercleaner/issues/1))
  - ✅ Header, sidebar, bottom bar, Custom Clean, Registry, the logo
  - ✅ The pages fill a larger window: Custom Clean's and Registry's lists, panels and scroll bars stretch, their buttons keep their distance from the bottom ([#110](https://github.com/anefzaoui/mistercleaner/issues/110))
    - ✅ Checked at a maximized window's size, every page but System Info's in light and dark; System Info's pages by a test of their distances from the edges ([#110](https://github.com/anefzaoui/mistercleaner/issues/110))
  - ✅ System Info, with this PC's facts
  - ✅ The 32-bit program says what Windows is, not what it is itself: in the header, System Info, the log and crash reports ([#244](https://github.com/anefzaoui/mistercleaner/issues/244))
  - ✅ The bottom bar shows the running version beside Check for updates ([#113](https://github.com/anefzaoui/mistercleaner/issues/113))
  - ✅ Check for updates in the bottom bar is a real link: by mouse, keyboard or screen reader it starts the update check, and the bar says how it goes ([#125](https://github.com/anefzaoui/mistercleaner/issues/125))
    - ✅ Its review follow-ups: a request to this computer never goes through the proxy, tests for the window waking on the answer and for the focus mark, and the development switch asks only servers on this computer ([#125](https://github.com/anefzaoui/mistercleaner/issues/125))
  - 📋 Health Check, every Tools and Options page (waiting on reference captures, [#3](https://github.com/anefzaoui/mistercleaner/issues/3))
    - ✅ Until they are built they say so, and what they will do, in place of a button that does nothing without a word; Options > About names the version, the licence and the source ([#1](https://github.com/anefzaoui/mistercleaner/issues/1))
  - 🔄 One list behind every list, tree and table, its behaviour from Mister Download Manager's ([#112](https://github.com/anefzaoui/mistercleaner/issues/112))
    - ✅ Scrolling as Windows does it (the wheel, the scroll bar's thumb, track and arrows), selection apart from ticking, the keys, keyboard focus, a context menu and Copy: Custom Clean's lists and results, Registry's checks and results, the Tools lists
    - ✅ The selection box with scrolling past the edges, a cut name's tip, the page's Ctrl+A, the lists for screen readers, and the tree's selection kept on its rows when the list changes
    - ✅ Review follow-ups: the rows' places for screen readers right at every display scale, and a selection box let go while it scrolls picks only the rows it reached ([#130](https://github.com/anefzaoui/mistercleaner/issues/130))
    - ✅ Sorting by a column's header: ascending, descending, unsorted; numbers by value, text as Windows sorts it in the user's language (case aside, numbers inside names by value), rows without a value last; on Custom Clean's results, Registry's results and the Tools lists ([#111](https://github.com/anefzaoui/mistercleaner/issues/111))
    - ✅ System Info's tables sort by the same headers and the same sort: sizes, speeds, dates and places by value, missing facts last, the selection and Copy following the rows, live values keeping the sort; their headers and rows for screen readers ([#111](https://github.com/anefzaoui/mistercleaner/issues/111))
    - ✅ System Info for screen readers and for the keys alone: each fact, table cell and heading read out, the sections and every list of pages named and marked where the keys are, one stop for Tab on the page, and all that the mouse copies copied with the keys ([#130](https://github.com/anefzaoui/mistercleaner/issues/130))
    - ✅ System Info keeps its last values, with their age, while new ones are read after a minimised window or a visit elsewhere ([#220](https://github.com/anefzaoui/mistercleaner/issues/220))
    - 📋 System Info's tables on the list's row selection and scrolling
- 🔄 System Info: one design with the rest of the app, every detail Windows gives without a driver, everything selectable and copyable ([#77](https://github.com/anefzaoui/mistercleaner/issues/77))
  - 🔄 The new design on Summary, Operating System, CPU, RAM and Motherboard: foldable sections, chips, tables, hover explanations, copy buttons, selection, Ctrl+A, a context menu, identifying details hidden from copies (the other categories next)
  - 🔄 Every item it lists shows its own icon, through the shared icon layer ([#87](https://github.com/anefzaoui/mistercleaner/issues/87)): the Summary's adapters, drives and drive letters and the processor so far
  - 🔄 Every item shows its values, read again each second while the page is open: drives' free space, memory in use and committed, the cores' clocks and loads, the graphics adapters' load, memory and temperature, connections' speeds and rates, the battery's charge, the time since start (Summary, CPU, Operating System and RAM so far)
  - 🔄 Operating System, RAM and Motherboard with every detail: edition, build, activation, Secure Boot, TPM, BitLocker, virtualization-based security, languages, runtimes, page files and updates; memory use, slots, channels and each module; the board, firmware, chipset, PCI devices with their own icons, slots and ports
    - ✅ Their readers in `mcl-sysinfo`, each field saying why when a Windows or a firmware lacks it, tested on random and damaged input
    - ✅ Windows' side in `win32.rs`: the registry in both views, the firmware's tables, SetupAPI's PCI devices, WMI through one helper with a time limit, all in DLLs Windows 7 has
    - ✅ Read once per visit, off the window's thread, saying "reading...", failed or too slow until they arrive
    - ✅ Tables across the whole card in a frame, numbers on the right, a dim dash for a missing fact with its reason on hover (every System Info table, CPU's too)
    - ✅ Review follow-ups: built-in devices and BitLocker's drives with their icons, a time limit on WMI's method calls and a stuck read read anew on the next visit, a company's time server hidden with the identifying details, update dates written like the rest of the page, a bar for the memory slots in use
    - ✅ Operating System with all Windows says about itself: the activation's time left, an evaluation's end, a KMS client's server and renewals, a key in the firmware (never read), the HAL, the antivirus, Defender, the firewall per profile, SmartScreen, Windows Update's last check and install, the servicing stack, display and input languages, code pages and region, DirectX, WSL and its distributions, Hyper-V, the Android subsystem, hibernation, the power plan, crash dumps and System Restore
    - ✅ Its review follow-ups: the region, keyboard layouts, languages, locales and the time zone's cities hidden together with the identifying details (each list's count left), each antivirus with its program's own icon, Windows Update read on its own so the other facts don't wait, ages counting on while the page is open, the firewall's service shown and settings set nowhere said as such, hibernation as the power manager has it, the keyboard layouts in one row, the Android subsystem found by its family's key
    - ✅ More review follow-ups: a reduced hibernation file told apart from hibernation, a slow answer kept when the user comes back before it, a read that hangs never piling up threads, a test that only its own reader asks Windows Update ([#121](https://github.com/anefzaoui/mistercleaner/issues/121))
  - 🔄 Storage with every drive and volume: each drive's health, temperature, work, link and partitions, each volume's space, mount folders and drives, removable and virtual disks (a draft: an earlier version of its reader is suspected of making a USB drive reset and an internal one repeat a request; the present one has run in a Windows 11 VM with virtual disks, one of them unplugged and plugged in again, and on no physical drive yet)
    - ✅ Its reader in `mcl-sysinfo`, sampled only while a page that shows drives is on screen, one queue for each drive and the volumes on it, with a time limit; SMART and NVMe health logs, without a driver or administrator rights, from drives that their bus, Windows and the device tree all call internal SATA or NVMe (Windows 7 doesn't say which are, so none is asked there)
    - ✅ Hands off, tested on made-up drives: a drive that fails to answer once, or still owes an answer, isn't asked again while the program runs, nor are its volumes, on this page or the Summary's; one that is unplugged doesn't stop the other drives from being read; no access asked for, no sleeping drive woken, no volume opened that Windows hasn't, and serial numbers, ids, labels and mount folders hidden with the identifying details
    - ✅ A drive unplugged just as it is asked holds no other back: once it is missing from the list, the live counters go on, now read every 5 s with the list that would tell if it is back, and a drive plugged in later is read; the unplugged one and its volumes aren't asked again while the program runs, in another port either, since it may be one that keeps resetting; tested on made-up drives ([#170](https://github.com/anefzaoui/mistercleaner/issues/170))
    - ✅ BitLocker's state is on the Storage page, with each volume, and is asked with the same care as everything else there ([#164](https://github.com/anefzaoui/mistercleaner/issues/164)): Windows takes that one question to every drive, so it is asked once a visit, as administrator, and only while every drive is an internal SATA or NVMe one that answered and is awake and every volume is open; otherwise the row says why not. The Operating System page asks no drive any more. Tested on made-up drives and in a Windows 11 virtual machine; not yet on a real drive with BitLocker on
  - 🔄 Network with everything `ipconfig /all` shows and more: the PC's names and proxies, a card for each connected adapter (its rates with a graph of the last minute, addresses, DHCP lease counting down, DNS, Wi-Fi, driver), the other adapters folded under a count, routes and neighbours (shown for review)
    - ✅ Its reader in `mcl-sysinfo`, read each second only while the page is on screen, off the window's thread; no network request, no Wi-Fi scan, no Wi-Fi password; every identifying value hidden with the identifying details
    - ✅ Wi-Fi's signal, channel, standard and rate without the PC's location on Windows 11 24H2 and later
    - ✅ System Info's sections can start folded, stay as the user left them when others come and go, and carry their item's own icon and small graphs
- 🔄 Foundations from Mister Download Manager: crash watcher and reports, settings, translations, signed updates ([#5](https://github.com/anefzaoui/mistercleaner/issues/5))
  - ✅ Version source, data folder, single instance and /show, /exit ([#7](https://github.com/anefzaoui/mistercleaner/issues/7))
    - ✅ The second-launch test ends its `/exit` launch when the app has ended, as the app's own launch does, instead of waiting for an answer the app may have quit before sending ([#98](https://github.com/anefzaoui/mistercleaner/issues/98))
  - ✅ The log: rotated, on its own thread, every account's folder hidden ([#8](https://github.com/anefzaoui/mistercleaner/issues/8))
    - ✅ Its full-queue test no longer depends on when the log's thread starts; a second test pins each count of dropped lines to the gap they left ([#105](https://github.com/anefzaoui/mistercleaner/issues/105))
  - 🔄 Settings store: backups, damaged files set aside, migrations, written on its own thread; the other options come with their features, and translations next ([#16](https://github.com/anefzaoui/mistercleaner/issues/16))
    - ✅ The theme and the last section kept between runs; the window says when the settings were read only in part, damaged or can't be saved, and can start new ones with the old file kept
    - ✅ A copy started as administrator has options, a log and crash reports of its own, in a folder only administrators can open, and uses the person's theme, language and last section until they are changed there; the person's own folder is never touched ([#177](https://github.com/anefzaoui/mistercleaner/issues/177))
    - ✅ Its settling test waits for the writer thread instead of the file, which shows a change before the write is counted; a second test pins that order ([#123](https://github.com/anefzaoui/mistercleaner/issues/123))
    - ✅ A setting changed just before signing out is waited for on a slow disk too: a second at Windows' question, three at the end itself; its test waits for the write, not for time; one made while that wait goes on is written with it ([#259](https://github.com/anefzaoui/mistercleaner/issues/259))
  - ✅ Mister Cleaner's own files are never cleaned, and the staging files a killed write leaves are swept at start ([#48](https://github.com/anefzaoui/mistercleaner/issues/48))
    - ✅ Its data, program and change engine folders are left out by Analyze itself, whatever an item says, also through short names, links and hard links to its files, and registry values that name them; when it can't be sure where they are, Analyze doesn't run and the page says why, and the list is checked again when cleaning asks for it
    - ✅ One list of its own places for Analyze and for the change engine, which does the cleaning: this copy's folders, the fixed places every copy of this account's shares and the person's own changes are on it, and a place that can't be told stops both ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
    - ✅ A second, portable copy in any folder is known by its marker file, also when that is a link: what it brought and saved there is left alone, whatever else in that folder is cleaned ([#239](https://github.com/anefzaoui/mistercleaner/issues/239))
  - ✅ Settings: a newer version's file, or one a migration damaged, never falls back to the defaults: it stays as it is with its backups, what can be read of it is used, and the log says so in plain words and so does the window ([#49](https://github.com/anefzaoui/mistercleaner/issues/49))
  - ✅ Crash watcher, dumps and reports: the monitor process, minidumps written from outside, the report with its signature and freeze verdict, every account's folder hidden, and the app's side ([#15](https://github.com/anefzaoui/mistercleaner/issues/15))
    - ✅ Follow-ups of the monitor's review ([#72](https://github.com/anefzaoui/mistercleaner/issues/72))
    - ✅ The app and its monitor prove themselves to each other; dumps of the app only; crash files never replace a file or go through a junction
    - ✅ The rule on unsafe code names its one exception: test programs that crash or attach on purpose (`crashy`), per function, each with its reason
    - ✅ Wired into the app: the monitor started beside the running copy, panics and freezes caught, and the next start offers the report (read, copy, open the folder, or report it on GitHub through a pre-filled issue; nothing is sent by itself)
    - ✅ A test's dump of the app is written of a process of its own, never of the test program: dumping it stopped the tests beside it, and a log test ran out of time ([#94](https://github.com/anefzaoui/mistercleaner/issues/94))
    - ✅ A dump that failed because the app loaded or unloaded a DLL while it was written is tried again, a few times at most, each failed try logged; the test that lost one now and then says why when it fails ([#100](https://github.com/anefzaoui/mistercleaner/issues/100))
    - ✅ The report window's Open folder and Report on GitHub: a failure of the desktop's shell is turned into plain text inside its COM scope, so it can no longer crash the app ([#108](https://github.com/anefzaoui/mistercleaner/issues/108))
      - ✅ Its test fails when the fix is taken out: the error's type is pinned, and one with a COM error object is tried ([#115](https://github.com/anefzaoui/mistercleaner/issues/115))
    - ✅ The app's helpers are started more safely ([#124](https://github.com/anefzaoui/mistercleaner/issues/124))
    - ✅ A tester's report is read with the `.pdb` kept from its program's build: function, file and line, for both kinds of program; another build's `.pdb` is refused ([#44](https://github.com/anefzaoui/mistercleaner/issues/44))
    - ✅ The end-to-end crash tests read the crashes folder once the monitor is done, not while it still puts the report in place ([#126](https://github.com/anefzaoui/mistercleaner/issues/126))
    - ✅ The crash monitor keeps to its own folders and its own app: the crashes and log folders are held as the data folder is, with one rule for links; every dump is of the app itself, tried again only while the app is there; one time limit for a whole hello; the app is built without the native symbol reader ([#72](https://github.com/anefzaoui/mistercleaner/issues/72), [#106](https://github.com/anefzaoui/mistercleaner/issues/106))
    - ✅ What the crash monitor keeps to is tested on the built program itself; the app is told from any other process by its open pipe, not by the clock; a report without a snapshot says why, and no empty file is left ([#72](https://github.com/anefzaoui/mistercleaner/issues/72), [#106](https://github.com/anefzaoui/mistercleaner/issues/106))
    - ✅ The crash tests no longer depend on how busy the computer is: a program is dumped once it runs, and the tries to reach the monitor are told by the waits asked for, not by a clock ([#100](https://github.com/anefzaoui/mistercleaner/issues/100))
    - ✅ A snapshot gets its name only once it is whole: one cut short, by a full disk or by the monitor being ended, leaves no file, and the log says when the crash monitor has ended before the app ([#72](https://github.com/anefzaoui/mistercleaner/issues/72))
    - ✅ On Windows 7 the crash monitor starts too when Mister Cleaner is started from a command prompt or a batch file ([#72](https://github.com/anefzaoui/mistercleaner/issues/72))
    - ✅ An app that ends right after it connected to its crash monitor leaves its report too; what a report can't say on Windows 7 is written down ([#72](https://github.com/anefzaoui/mistercleaner/issues/72))
    - ✅ Started as administrator, the special case, on Windows 11: other programs, of the same account or a standard one, can't move or change the crash monitor's folders; what they still can do is written down ([#72](https://github.com/anefzaoui/mistercleaner/issues/72))
    - ✅ A panic inside the log no longer stops the panic hook for good, and a crash monitor that hangs as Windows ends the session no longer holds Windows' next message back for 10 s more ([#72](https://github.com/anefzaoui/mistercleaner/issues/72))
    - ✅ Signing out waits a second at most for a crash monitor that doesn't answer, and a monitor that hears of the sign-out late makes no report of it ([#259](https://github.com/anefzaoui/mistercleaner/issues/259))
    - ✅ A crash report without a snapshot says in plain words why its folder was refused, a sentence for each reason; Windows' own message and number are on a details line ([#216](https://github.com/anefzaoui/mistercleaner/issues/216))
    - ✅ The window says when a run makes no crash reports and why, and what to do where moving its folder helps; the note of a start as administrator no longer promises them then ([#222](https://github.com/anefzaoui/mistercleaner/issues/222))
    - ✅ A crash whose own record can't be read still gets its snapshot, without that record, and the report says so ([#100](https://github.com/anefzaoui/mistercleaner/issues/100))
    - ✅ The late answer of a freeze's snapshot that was given up is no longer taken for a later crash's, which then had none; whether two waiting threads each get their answer is tested whatever the timing ([#269](https://github.com/anefzaoui/mistercleaner/issues/269))
  - ✅ Development builds open no terminal window; test copies stay off the maintainer's screen ([#47](https://github.com/anefzaoui/mistercleaner/pull/47))
  - ✅ Review checklist: Windows paths compared as text must handle every spelling (missed in #11 and #50)
  - ✅ Wired into the app: data folder (hardened), single instance, the log ([#41](https://github.com/anefzaoui/mistercleaner/issues/41))
    - ✅ Its review follow-ups: a refused profile folder set aside and made new instead of lost, backups and tools places held as the data folder is, a moved profile's real path hidden in the log ([#73](https://github.com/anefzaoui/mistercleaner/issues/73))
    - ✅ Hardened after #79's review: the profile's places taken from the machine's list of profiles, not the account's own settings, and reached through held handles, never by a second look at the path; two copies starting together end in the same folder; tests that pass on any disk and leave no folder only an administrator can remove ([#83](https://github.com/anefzaoui/mistercleaner/issues/83), [#84](https://github.com/anefzaoui/mistercleaner/issues/84), [#85](https://github.com/anefzaoui/mistercleaner/issues/85))
    - ✅ Whether a link is an administrator's no longer depends on what started the app, and one token alone doesn't make every program of the account an administrator's ([#104](https://github.com/anefzaoui/mistercleaner/issues/104))
  - 🔄 Signed update check and download (crate; the check is wired to the bottom bar's link; window and apply next) ([#17](https://github.com/anefzaoui/mistercleaner/issues/17))
  - ✅ The assistants' rules name the AI Rulebook's pages on common rules, checks and enforcement ([#131](https://github.com/anefzaoui/mistercleaner/issues/131))
    - ✅ A guard refuses what can't be taken back in Claude Code sessions here: lost work, force pushes, secrets, a subagent's merge ([#138](https://github.com/anefzaoui/mistercleaner/issues/138))
  - ✅ CI runs what a change affects: the crates its files reach, with a build cache from main ([#63](https://github.com/anefzaoui/mistercleaner/issues/63))
    - ✅ Its review follow-ups: a patched-in crate runs every crate, more ways of reading a file are found, no failure issue for a cancelled run
    - ✅ Its second round of follow-ups: every failed run on main reaches the issue, Python found by running it, more reads found (a file not there yet, more format! forms, the modules of a file outside its crate), patches in .cargo/config.toml ([#70](https://github.com/anefzaoui/mistercleaner/issues/70))
    - ✅ CI's checks run the AI Rulebook's toolbox at its version of 2026-12-21 (v4) ([#131](https://github.com/anefzaoui/mistercleaner/issues/131))
    - ✅ CI's tests run to the end after a failure, so one run shows every failing test ([#63](https://github.com/anefzaoui/mistercleaner/issues/63))
    - ✅ The weekly secret scan of the history passes again: the made-up paths in old commits accepted one by one, anything else still fails ([#144](https://github.com/anefzaoui/mistercleaner/issues/144))
    - ✅ A pull request's check reads each of its commits for secrets and paths into user folders, also what a later one takes out ([#148](https://github.com/anefzaoui/mistercleaner/issues/148))
    - ✅ That check reads the commits' messages too, and never falls back on the pull request's own copy of the script ([#148](https://github.com/anefzaoui/mistercleaner/issues/148))
    - ✅ It reads each commit as git stores it, the author's name included, and every line whatever characters it holds ([#148](https://github.com/anefzaoui/mistercleaner/issues/148))
    - ✅ A file's name can't break up the checks' report or give the runner a command: each finding stays on its own line ([#148](https://github.com/anefzaoui/mistercleaner/issues/148))
- 🔄 The change engine: preview, restore point, journal, and an exact undo wherever there can be one ([#18](https://github.com/anefzaoui/mistercleaner/issues/18))
  - ✅ The engine, tested against a simulated Windows (the app doesn't use it yet)
  - ✅ Its checks hardened after review: each change and each undo checked right before it is made, by file identity and handle; one spelling per registry key; an admin-only journal
  - ✅ The checks the Windows side must keep written as its contract, and the simulated Windows made to refuse what it must refuse: links on the way back of an undo, in a purge and in a registry path; held items for administrators only; the preview's file identity pinned
    - ✅ The simulated Windows works from any thread, so a page whose engine has a thread of its own can be tested against it
  - ✅ The Windows side: registry, files, the engine's folder and restore points done for real, proved in the Windows 10 and Windows 7 (64- and 32-bit) test machines; services, scheduled tasks and app removal say “not supported yet” until their own steps
  - ✅ The administrators' folder it will keep its journal in: a name nobody can make first, written down where only administrators can write, kept from every program without administrator rights; not used by the app yet ([#177](https://github.com/anefzaoui/mistercleaner/issues/177))
  - ✅ Restore points on a slow disk: a point is waited for up to ten minutes, a slow read of the list no longer fails it, and the list is read on any thread, whatever COM it uses; proved in the Windows 11, Windows 10 and Windows 7 test machines ([#127](https://github.com/anefzaoui/mistercleaner/issues/127))
  - 🔄 Restore points can be cancelled, and none waits without end: a page gets the stage to show and a Cancel, a cancelled point is finished, then its removal tried (never an older one's), every WMI question has a limit, and an error keeps the point's number; proved in the Windows 11, Windows 10 and Windows 7 test machines, Run Cleaner's page next ([#152](https://github.com/anefzaoui/mistercleaner/issues/152), [#19](https://github.com/anefzaoui/mistercleaner/issues/19))
    - ✅ A cancelled point on a very slow disk is given more time to be finished before its helper gives up, as is the next one waiting for it: making one took nine minutes in a test machine ([#152](https://github.com/anefzaoui/mistercleaner/issues/152))
    - ✅ Closing Mister Cleaner, or a crash, while Windows makes a restore point no longer cuts it, which could have cost the last older one: the helper stays until the point is whole ([#152](https://github.com/anefzaoui/mistercleaner/issues/152))
    - ✅ A cancelled restore point no longer costs an older one after one sleep of the PC or one hang of the disk: that time doesn't count as time the older ones have lasted, nor does a sleep use up the time Windows has to finish the point ([#152](https://github.com/anefzaoui/mistercleaner/issues/152))
- 📋 ClearType text drawn by the egui fork instead of the app ([#2](https://github.com/anefzaoui/mistercleaner/issues/2))
  - ✅ Text sharp at every display scale: each string drawn at the display's own pixel size, not stretched ([#78](https://github.com/anefzaoui/mistercleaner/issues/78))
- ✅ A README like Mister Download Manager's ([#40](https://github.com/anefzaoui/mistercleaner/issues/40))
  - ✅ It says what can't be undone ([#229](https://github.com/anefzaoui/mistercleaner/issues/229))
  - ✅ Screenshots of the current build, in light and dark, and the features' status brought up to date (again on 2026-12-22, each status checked against the code)
- 🔄 Dark mode for the whole app (follow Windows, light, dark), kept for the next start ([#39](https://github.com/anefzaoui/mistercleaner/issues/39))
  - ✅ The title bar follows the theme the window shows, also after Windows' settings change ([#67](https://github.com/anefzaoui/mistercleaner/issues/67))
- 🔄 Every icon designed anew ([#38](https://github.com/anefzaoui/mistercleaner/issues/38))
  - ✅ The icon set in the app: sidebar, lists, System Info, Tools, Options, Health Check, drawn sharp at every display scale
    - ✅ Its follow-ups: Health Check's heart sharp up to 300 % scale, each sub-page's icon paired with its page by id, an unused icon dropped ([#68](https://github.com/anefzaoui/mistercleaner/issues/68))
    - ✅ The test of each page's icon compares its whole path, not the file name alone ([#68](https://github.com/anefzaoui/mistercleaner/issues/68))
  - 🔄 Every program, browser, device and Windows item MCL lists shows its own icon, our own drawings only where the system has none ([#87](https://github.com/anefzaoui/mistercleaner/issues/87))
    - ✅ The icon source layer: programs' files, the shell, stock icons, devices, packaged apps and browser extensions, read in the background and cached by size; Windows 7 to 11
    - ✅ With the first page that draws its items' icons, the source layer's module-wide `expect(dead_code)` is taken out (the drives' stock icons kept one of their own until System Info listed drive letters, which it now does)
    - ✅ Custom Clean's lists: each browser's and program's own icon on the Applications tab, Windows' own programs and items on the Windows tab
    - ✅ Files read for icons are checked where they really are, on the handle they are read from; a browser extension's folder must be its profile's own
    - ✅ In Custom Clean, an item's own icon sits between its check box and its name; group headings keep theirs in the left column (a deliberate difference from the reference, in docs/spec)
    - ✅ The icon loader's thread and Custom Clean's search and Analyze threads fail quietly on a drive with no media, never with Windows' "No Disk" box ([#101](https://github.com/anefzaoui/mistercleaner/issues/101))
    - ✅ Windows' own icons come out also when several are asked for at once at the start: the first request, which makes the shell's lists, goes alone ([#154](https://github.com/anefzaoui/mistercleaner/issues/154))
    - ✅ Startup's list: each program's own icon
    - 📋 Uninstall, System Info's lists and the rest

## Later

Phase C, releases (part of [#5](https://github.com/anefzaoui/mistercleaner/issues/5)):
- 📋 Installer and zips; one build for Windows 7 SP1 to 11 (x64, x86); signed releases; symbols; code signing ([#44](https://github.com/anefzaoui/mistercleaner/issues/44))
  - ✅ The version says what it is before the first release: `0.1.0-pre.1` ([#44](https://github.com/anefzaoui/mistercleaner/issues/44))
  - ✅ One constant for each act that changes a PC, all off today: none can be set while its button starts nothing, and a button that is off takes no click ([#44](https://github.com/anefzaoui/mistercleaner/issues/44))
  - ✅ The build for Windows 7 SP1 to 11, 64-bit and 32-bit (Rust's Windows 7 targets), and CI's check that Windows 7 SP1 has every function it imports ([#91](https://github.com/anefzaoui/mistercleaner/issues/91))
    - ✅ CI's Windows 7 checks tightened: the debug and test programs' imports too, the windows-link fork read as Cargo reads it, NASM from its pinned file only ([#107](https://github.com/anefzaoui/mistercleaner/issues/107))
      - ✅ The list knows the function a test of the restore points' COM uses; the two changes had passed apart, not together
    - ✅ The check of the tests' programs fails when it finds none ([#107](https://github.com/anefzaoui/mistercleaner/issues/107))
    - ✅ The tests of the app and of System Info's readers check what the code did, not how fast the machine is, and the review asks it of every new test ([#181](https://github.com/anefzaoui/mistercleaner/issues/181))
    - ✅ So do the tests of a data folder set aside while another program has it open: the time runs from the rename, or the test says when it is over ([#181](https://github.com/anefzaoui/mistercleaner/issues/181))
    - ✅ So do the timed tests of the log, the settings, the restore point helper and the channel between two copies of the app: they check what the code did, and only a hang reaches their limits ([#181](https://github.com/anefzaoui/mistercleaner/issues/181))
  - 🔄 On a PC without OpenGL 2.0 (no graphics driver, some virtual machines): a message instead of no window, then software drawing as Mister Download Manager offers it ([#99](https://github.com/anefzaoui/mistercleaner/issues/99))
    - ✅ The message: a plain Windows one that says what happened and what to do; any other failure to open the window has its own words
    - 📋 Software drawing

Phase E, the classic cleaner's features done properly:
- 🔄 Custom Clean: definitions from BleachBit and Winapp2, Analyze, Run Cleaner ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
  - 🔄 Definitions from BleachBit and Winapp2, and Analyze (crate; Run Cleaner next)
    - ✅ Analyze asks the file system about each folder once instead of again for every rule (on an empty profile, 4,000 questions instead of 142,000), with the same results ([#151](https://github.com/anefzaoui/mistercleaner/issues/151))
    - ✅ Analyze's limits fit a large profile: a folder's entries count once, however many items look there, and 300,000 things can be listed instead of 200,000, the same results in no more memory; when it does stop early, the page says so and why, marks every row it didn't finish, also two that share a definition, and the plan for Run Cleaner carries it ([#159](https://github.com/anefzaoui/mistercleaner/issues/159))
    - ✅ A row that cleans the same things as a row above it says that they are counted there, instead of showing zeros ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
    - ✅ The test of the vendored files reads the checkout it is run in, also when two checkouts share one build folder, and names the file it can't read ([#119](https://github.com/anefzaoui/mistercleaner/issues/119))
  - ✅ The page: its items from the definitions, the installed applications found and listed, and a read-only Analyze with its progress, cancel and results (Run Cleaner stays off)
  - ✅ Custom Clean takes the shared folders from Windows itself, and the account's own only inside its profile; one that is elsewhere is left out, and the results say so
  - ✅ Each item has a kind: safe, loses something (never ticked by default, says what goes), or not offered (what a person made, such as recordings, saved games and playlists, its backups, and quarantines); all of BleachBit's are sorted by reading them, 1,999 of Winapp2's 4,068 so far; a test fails on a new option nobody has sorted, and on a sorted one that deletes something else since; where only one rule of an entry reaches a person's own files, that rule is left out and the rest is still offered (189 entries), with a sentence saying what stays; no other item takes what one leaves out, and no rule for logs takes half of a database or the logs of a registry hive ([#149](https://github.com/anefzaoui/mistercleaner/issues/149))
    - ✅ A Store app that records, scans or edits keeps both of its temporary folders; an item that also deletes the tabs a browser would bring back after a crash says so; one program that Winapp2 spells in two ways is one group
    - 📋 Winapp2's other 2,069 entries read one by one: until then an unread one says so and is never ticked, or isn't offered when it may delete a backup, saved passwords or keys, files in Documents, Pictures and the like, everything a Store app keeps, conversations, mail, unfinished downloads or work not saved yet
  - ✅ A Winapp2 entry that only repeats an item of the page is left out of the Applications tab once that item works; every listed entry is compared with the page's items in a test, and today only "Windows Recycle Bin" repeats one, which stays until "Empty Recycle Bin" works ([#86](https://github.com/anefzaoui/mistercleaner/issues/86))
  - 📋 The registry, read for the account being cleaned: entries found by a registry key, and `RegKey` values in Analyze
  - ✅ The boxes the person ticks or unticks are remembered: saved at the click, only where they differ from how they start; never for an entry nobody has read, for one that loses something else than when it was ticked, nor from an earlier copy of the settings ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
    - ✅ An item that nothing does the job of yet (26 of the page's 62) is off and says "Not built yet."; one whose job is in a database (14 more, such as Cookies and Internet History, and the applications' entries that name nothing else) is off and says "Not in this version"; the tick saved for either waits until it works ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
  - 📋 Run Cleaner: files and registry values removed through the change engine, previewed, with a registry backup and an exact undo for as long as the files are kept
    - ✅ The change engine's journal and outcomes for it, against the simulated Windows: one engine for the person's own files and one for the computer's, a file that can't go is left with why and the rest goes on, files are kept for an undo or deleted at once, a stop, and a held file known by its id after a crash
    - ✅ A damaged journal loses nothing without a word: what a power cut leaves at its end is told from damage and saved, each line has a number and a checksum, and it opens on demand from its good lines, with everything still held shown; files held on Windows 7 are known again after an upgrade
    - ✅ A file goes as the preview saw it, or stays: opened alone, compared whole and moved by that one handle; one that a program has open (also when it is only an extra stream of it), that changed in any way, is read-only or is kept in the cloud is left, with why; a folder that holds Documents, Startup or another of the person's own is refused, wherever it really is
    - ✅ A shared box that asks before something is done, worked with the keys and named for screen readers; no page opens it yet ([#19](https://github.com/anefzaoui/mistercleaner/issues/19), [#22](https://github.com/anefzaoui/mistercleaner/issues/22))
    - ✅ Damage of the journal is told at every start until the person has seen it; a held file that a virus scanner took away blocks no earlier one; and a scanner in the engine's folder makes it "in use", to be tried again, not "unsafe"; the journal is read line by line, so a start needs less memory; and a name that Windows reads as another (`a.tmp.` beside `a.tmp`) never sends its twin away
    - ✅ A registry key goes as the preview saw it, or stays: everything in it is compared when its backup is saved and again right before it is removed; and what its undo writes back is put on the disk before the journal says "undone"
    - ✅ A registry key with an empty value in it can be read whole, so it can be saved, removed and put back; before, such a key was refused ([#20](https://github.com/anefzaoui/mistercleaner/issues/20))
    - ✅ After a cut, zeros at the very end of the journal are taken off like half a line, unless something is held that no line tells of; saved copies of keys and empty folders that a cut left before their lines go at the next start, a finished copy only when its key is there just as it was
    - 🔄 At most 50,000 files are held at once: a clean takes what fits, in the order given, and says how many wait for the next one; what was put back or freed makes room again (still to do: that number measured in a 32-bit program)
    - 🔄 The hard power cut: a program for the test machines that cleans and undoes until its machine is switched off, and one that then looks at every file, every registry key and the journal, for the computer's engine and the person's own
      - ✅ On Windows 11 the test finds the fault it is there for: with the engine from before the fix, registry keys were lost in each of three runs, when the registry was written between the cleaning and the undo (the loop forces that write; 15 cuts without it didn't show the fault)
      - 📋 The long rounds on Windows 11, 10 and 7, and a short one on the final build: nothing in the app opens the engine before both have passed
    - ✅ Which files are one database is told before anything is cleaned: an SQLite database with its journals, a LevelDB folder, what a browser keeps for one website, a registry hive with its logs. All of it goes or all stays, and it stays while its browser is open, as do the browser's caches and its other files. They stay too when a Firefox profile's lock file can't be found, and another program's `lockfile` doesn't count; a Windows (ESE) database stays for now ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
    - 🔄 What a clean would change is planned from what Analyze listed: databases whole, what each item and the person exclude, nothing of a program that is open, folders and registry keys last, and why everything else stays. A list that Analyze didn't finish is never taken for the whole, at most 50,000 files go at once, and right before a database goes it is looked at again: its browser closed, none of its files open, nothing changed or added. Until the change engine keeps a database whole in every case, undo and a crash included, databases stay, as do files that wait for a restart and Windows' own places. Of each item it can be told how much of its job is left meanwhile. An item's age limit goes along with each file, and every ticked item that would take a file is named. Still to do: the part that runs the plan, once the long rounds have passed ([#19](https://github.com/anefzaoui/mistercleaner/issues/19))
    - 📋 The change engine moves such a set whole or puts it back; until then every database file is refused. Which files came later, and which one has become a database, can be told right before the move, and so can what an item excludes and whether a browser's lock file is held
    - 📋 A holding folder on each volume, for administrators only: until then nothing on another drive than Windows' can be cleaned, so not a profile that was moved to a second drive either
  - 📋 Entries with a warning ask before they are ticked; exclusions kept when removing, not only in Analyze
  - 📋 A user's own `winapp2.ini` beside the program, or one chosen in Options, over the built-in one
  - 📋 The built-in Winapp2.ini updated from the Winapp2 project between releases, checked before use
- 🔄 Registry: low-risk checks with a backup before every fix ([#20](https://github.com/anefzaoui/mistercleaner/issues/20))
  - ✅ The rules of the first six checks (Missing Shared DLLs, Unused File Extensions, Applications, Application Paths, Run At Startup, MUI Cache), tried on a made-up PC; the page doesn't use them yet
  - 📋 The scan and its list, each entry with why it is there, and Save to text file
  - 📋 Fixing the account's own entries: a backup file, one by one or all at once, and Undo
  - 📋 Fixing what is everyone's on the PC, with one question for administrator rights
- 📋 Uninstall with leftover cleanup, bulk and silent uninstall; Store apps are removed in Debloat > Apps (Phase F), which it links to ([#21](https://github.com/anefzaoui/mistercleaner/issues/21))
- 🔄 Startup: Run keys, scheduled tasks, services, context menu ([#22](https://github.com/anefzaoui/mistercleaner/issues/22))
  - ✅ The Windows tab as a list that only reads: the Run keys and the Startup folders, on or off by Windows' own record, each program's icon, publisher and command, in the table the next program lists share
    - ✅ The entries read exactly as Windows has them, by its own rule for letter case, for the switch to come; the right folder on Windows 7 ([#223](https://github.com/anefzaoui/mistercleaner/issues/223))
  - 📋 The Scheduled Tasks, Context Menu and Windows Services tabs
  - 📋 Switching an entry on or off and deleting it, through the change engine with an exact undo; saving the list to a file
- 📋 Browser Plugins ([#23](https://github.com/anefzaoui/mistercleaner/issues/23))
- 📋 Software Updater (winget) ([#24](https://github.com/anefzaoui/mistercleaner/issues/24))
- 📋 System Restore ([#25](https://github.com/anefzaoui/mistercleaner/issues/25))
- 📋 Disk Analyzer ([#26](https://github.com/anefzaoui/mistercleaner/issues/26))
- 📋 Duplicate Finder ([#27](https://github.com/anefzaoui/mistercleaner/issues/27))
- 📋 Drive Wiper ([#28](https://github.com/anefzaoui/mistercleaner/issues/28))
- 📋 Health Check, with repairs for disabled protections ([#29](https://github.com/anefzaoui/mistercleaner/issues/29))

Phase F, beyond a cleaner: one Debloat section with 13 pages ([the agreed layout](docs/debloat.md); each tweak its own switch with an exact undo, each removal saying whether it can come back; from the feature catalog, #9):
- 📋 The Debloat section, its search and its filter for this PC, once the change engine is in use ([#143](https://github.com/anefzaoui/mistercleaner/issues/143))
  - ✅ The layout agreed and written down, with where each menu of the other debloaters is planned
  - 📋 The Windows versions of each item confirmed; the features the catalog missed worked through
- 🔄 Apps ([#30](https://github.com/anefzaoui/mistercleaner/issues/30))
  - ✅ The Debloat section in the sidebar, and its Apps page: this account's Store apps by group, each with its icon, publisher, version, date and size, with a search (it only shows them)
  - 🔄 Removing them, previewed and with a way back
    - ✅ The change engine removes a Store app for its own account, one by one, each with the way back found for it
    - ✅ An app that may be a part of Windows is never offered: also one whose signature or folder can't be read, and Microsoft's names count only from Microsoft
    - ✅ An app stays when other packages add to it or run on it, or when that can't be read; Gaming Services, the Xbox sign-in and dialogs and the widgets' runtime stay too
    - ✅ A crash between two apps says nothing of those Windows wasn't asked about; only the account that has an app removes it
    - ✅ Linux systems stay, by their names and by Windows' own notes of them: removing one would delete every file in it
    - ✅ "Put back" tries the files Windows may still have for every app from the Store, and says when it didn't work
    - 📋 Tried on Windows 10 and 11, and measured there: where an app keeps what the person made, and whether it goes with the app
    - 📋 The page's tick boxes, preview and result
    - 📋 Before the page can remove an app that may hold what the person made in it (notes, worlds, video projects, alarms, unsaved text, connections, settings, playlists, places, messages, game progress), its question names what may be lost; until then that app can't be removed there. For one that keeps it in an account too: what isn't synced yet is lost. For one that saves files: where they are, and that they stay
  - 📋 Stopping apps from coming back
  - 📋 Edge, OneDrive and old Teams where they aren't Store apps
- 📋 Windows components ([#30](https://github.com/anefzaoui/mistercleaner/issues/30))
- 📋 Privacy; AI features, including Copilot and Recall ([#31](https://github.com/anefzaoui/mistercleaner/issues/31))
- 📋 Edge and other programs ([#143](https://github.com/anefzaoui/mistercleaner/issues/143))
- 📋 Services and tasks ([#32](https://github.com/anefzaoui/mistercleaner/issues/32))
- 📋 Performance ([#33](https://github.com/anefzaoui/mistercleaner/issues/33))
- 📋 Update settings ([#34](https://github.com/anefzaoui/mistercleaner/issues/34))
- 📋 Network ([#35](https://github.com/anefzaoui/mistercleaner/issues/35))
- 📋 Security: hardening; protections shown and turned back on, never off ([#36](https://github.com/anefzaoui/mistercleaner/issues/36))
- 📋 Taskbar and Start, File Explorer, Desktop and input ([#37](https://github.com/anefzaoui/mistercleaner/issues/37))
- 📋 Tools > Repair, a new page: Windows' files, Windows Update and the network ([#143](https://github.com/anefzaoui/mistercleaner/issues/143))

Phase G, the rest of the suite, once the cleaner is stable (each section a module, its design learned from open-source projects first):
- 📋 Every section a module: the shell knows no section, each section its own crate ([#58](https://github.com/anefzaoui/mistercleaner/issues/58))
  - ✅ The project's rules say where the sections are today and that each is to become a module
- 📋 The sidebar scrolls, before the second of Defrag and Recover ships ([#143](https://github.com/anefzaoui/mistercleaner/issues/143))
- 📋 Defrag: analyze and defragment drives, retrim SSDs ([#59](https://github.com/anefzaoui/mistercleaner/issues/59))
- 📋 Recover: find and restore deleted files, always to another drive ([#60](https://github.com/anefzaoui/mistercleaner/issues/60))

Across the app:
- 📋 Translations: every visible text through one catalog ([#45](https://github.com/anefzaoui/mistercleaner/issues/45))

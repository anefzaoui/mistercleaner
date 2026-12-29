# Architecture

One Rust workspace. `crates/app` (`mcl-app`) is the `mistercleaner` program; the other crates
are libraries:

| Crate | What it holds |
|---|---|
| `crates/changes` (`mcl-changes`) | the change engine every system change goes through: preview, restore point, change journal (`changes\journal.jsonl` in the administrators' folder), holding area, exact undo; Windows behind its `System` trait (see below). No act is open in a release yet (`abilities.rs`); debug and `dev` builds switch a startup entry or remove an app with it in a test machine (`own_changes/door.rs`) |
| `crates/crash` (`mcl-crash`) | the log, `<data>\logs\mcl.log` (`logs.rs`); the crash monitor and its reports (below), wired into the app by `crash.rs` and `crashui.rs` |
| `crates/ipc` (`mcl-ipc`) | the data folder (see below), the single instance (`instance.lock`) and the command channel a second launch hands `/show <section>` or `/exit` over on (127.0.0.1, a token in `ipc.json`) |
| `crates/settings` (`mcl-settings`) | the settings, `<data>\settings.json`: a generic `Store` (atomic writes, `.bak`/`.1.bak`/`.2.bak` backups, a damaged file set aside and never overwritten, a newer version's file or a badly migrated one used in part and left as it is, version migrations, unknown keys kept, writes settled and coalesced on a thread of their own, a way to start anew with the old files kept) and `Settings`. A file over 8 MiB counts as damaged. The app keeps the theme, the last section and Custom Clean's ticks in it (`prefs.rs`) |
| `crates/update` (`mcl-update`) | signed updates: the release check against GitHub (its API, else its pages when the API refuses for its rate limit; `MCL_UPDATE_FEED`, `_WEB`, `_RAW` point it elsewhere for tests; through the system's proxy, except to this computer itself, which is asked directly), the release files' names (`release.rs`, fixed for good once shipped), the OpenPGP check of the release's `SHA256SUMS.txt` against the release key built in (`openpgp.rs`; a placeholder until the maintainer's key exists), and one file downloaded into `<name>.download`, kept only when its SHA-256 matches. The app runs the release check from the bottom bar's link (`bottom_bar.rs`), and downloads nothing yet; the cleaners must leave `<data>\updates` alone |
| `crates/version` (`mcl-version`) | the version (Cargo.toml's one line) and its forms: Windows' four numbers, the release tag, which version is newer; with `winres`, a build script's icon and version info (the app's `build.rs`) |
| `crates/cleaners` (`mcl-cleaners`) | Custom Clean's items, read from open cleaner definitions (BleachBit's CleanerML and Winapp2.ini, vendored unchanged in `data/`), and Analyze. The app's Custom Clean page uses it through `crates/app/src/cleaning/` |
| `crates/browserdata` (`mcl-browserdata`) | edits inside a browser's own files for Custom Clean (#19): a few rows of a database, one line of the settings, or compacting, on a checked copy (see its section below). Contains SQLite. The app doesn't use it yet |
| `crates/debloat` (`mcl-debloat`) | the Debloat section's data (#30, #143): the Store apps' groups, by package name (`data/store-apps.tsv`) and publisher, the search and the totals. Plain values only: the app reads Windows (`win32/apps.rs`) |
| `crates/registry` (`mcl-registry`) | the Registry section's rules (#20): where each check looks, when an entry leads nowhere, and what speaks against ticking it (`proof.rs`: the one place that ticks, only with everything in the entry understood and surely gone). A PC is asked through its `Pc` trait, for reading only; a finding holds the entry as it was read and gives the change engine's `Change`. Safe Rust, a made-up PC for tests (feature `fake`). The app's Registry page uses it through `crates/app/src/registry/` |
| `crates/sysinfo` (`mcl-sysinfo`) | System Info's facts (#77): a category as a `Page` of sections (rows, chips, tables), its plain-text copy and the selection over it (`copy.rs`, `select.rs`), each fact in words for a screen reader (`speak.rs`), the CPU's own decoding (CPUID, Windows' processor records, the SMBIOS table), the Summary, the Operating System (`os.rs`: the registry, a few calls and WMI's answers, never `Win32_Product`; `os_more.rs` the rest of what Windows says about itself: the licence's time left and KMS server, the antivirus, Defender, the firewall, SmartScreen, Windows Update's last check and install from its own COM object, languages and region, DirectX, WSL, Hyper-V, power and recovery), RAM (`ram.rs`: the SMBIOS memory records, JEDEC makers in `jedec.rs`) and Motherboard (`board.rs`: the firmware's tables and the PCI devices, decoded in `pci.rs`) and Network (`network.rs`: the adapters, routes, neighbours and Wi-Fi of one moment, the rates between two, its field list with each one's source; `network_page.rs` the page) pages, the Storage page (`storage.rs`: its field list, the questions it may ask and its reader, one queue for each drive and the volumes on it, which reads the Summary's drive letters too; `storage_guard.rs`: the program's one record of the drives that failed or still owe an answer, and the gate every question goes through; `storage_decode.rs`: Windows' answers, SMART and NVMe records; `storage_page.rs`), and the live values each second's sample gives (`live.rs`: memory, the kernel's pools and the page files too); Windows behind the `CpuSystem`, `OsSystem`, `RamSystem`, `BoardSystem`, `NetSystem` and `StorageProbe` traits, answered in the app's `win32.rs` (`NetSystem` in `win32/network.rs`, `StorageProbe` in `win32/storage.rs`), so every reader is tested on made-up and random input. Safe Rust, no dependencies |

## The data folder

Mister Cleaner may run as administrator, while the places its data goes can be changed by any
program of the user, unelevated. So the data folder is the first of these places that is neither
a link (a junction, symbolic link or mount point) nor under one, unless an administrator made that
link and keeps it (`trust.rs`): owned by the Administrators, the system or TrustedInstaller (an
owner an unelevated program can't give what it makes), giving the user's unelevated programs no
right to change or remove it, in a folder that doesn't let them remove what it holds (a profile
moved to another disk by a junction, Windows' own links; `win32.rs` asks Windows what those
programs may do). Where the account has no unelevated programs (UAC turned off, or the built-in
Administrator unless Windows is set to split its programs too), a link owned by the account itself
counts too, and every link is judged for programs that aren't administrators', whichever of the two
owns it. That this process has only one token doesn't say so: one started by a scheduled task or
from another computer can have one too, on an account whose other programs have fewer rights. A link an administrator made in the user's own folders is refused: they could
move it where Mister Cleaner's folder goes.

1. `MCL_DATA_DIR`, read in debug builds (tests, `cargo run`, `tools/dev/shot.ps1`) and with the
   `dev` feature only; a release ignores it. Refused, there is no data folder: a test copy never
   falls back on the installed copy's.
2. A portable copy's `data` folder: a copy is portable when the file `mistercleaner.portable` is
   beside the program (a `data` folder alone is not enough: an elevated app can write one
   anywhere, Program Files included). The folder is made when missing, and must take a test write.
3. The profile's `AppData\Roaming\MisterCleaner`, then its `AppData\Local\MisterCleaner`: fixed
   places in the account's profile folder, which the app finds in the machine's list of profiles
   (`ProfileImagePath` under `HKLM\...\ProfileList`, by the SID of its own token; `win32.rs`),
   which only administrators can change. Not the account's known folders (`%APPDATA%`): those
   come from its own settings (`User Shell Folders` in HKCU), which any of its programs can point
   anywhere, unelevated (#83). So an AppData redirected elsewhere (folder redirection to a share
   included) isn't followed: the data stays in the profile on this PC. The value is expanded by
   the system's own folder (`%SystemDrive%`, `%SystemRoot%`), never by the environment, which is
   the account's to set too; with no profile found, there is no profile place, and the log says
   why.
   Test builds may give a profile folder of their own (`MCL_PROFILE_DIR`, read as
   `MCL_DATA_DIR` is), so its places can be checked without touching the account's.

The place taken is reached from the root of its drive through held handles (`win32.rs`), never
by a second look at the path's text: each name on the way is opened relative to the handle of the
folder before it (`NtCreateFile` with that handle as its root: only the name is looked up, in
that very folder, so no link above it is followed), the link not followed, and held without
sharing delete until the walk is over, so nothing on the way can be renamed and replaced by a link
meanwhile. A held folder that is still empty could be made a link itself; once the next one is
opened in it, it can't be, and it is checked again then (still a plain folder, the next one in
it). A link on the way is judged through its own handle and its folder's, and followed only when
an administrator made it and keeps it, whenever it was put there: a junction swapped in after the
path was first checked is refused all the same (#83). A kept link is followed by reading its
target from the link and walking that target the same way, each folder on it held and judged. A
missing folder is made in the folder held before it, relative to its handle. Then the place is held for the run: opened without sharing delete, so no
one can rename, remove or replace it, nor move a folder above it, until the app ends, and checked
through that handle, so what was checked is what stays: a folder, not a link
nor a file; and, in an elevated copy, one the user's unelevated programs neither made nor can
change (owned by the Administrators, the system or TrustedInstaller, giving them no right to
change it). A folder they made beforehand, waiting where Mister Cleaner's goes or left by a copy
that wasn't elevated, is refused rather than given the app's rule: whatever they put or linked in
it would stay. From then on the data folder is the path the held folder has, links resolved (a
moved profile's log shows its real disk). On a disk without access rules (FAT, a USB stick), an
elevated copy refuses a portable `data` folder for the same reason and uses the profile's.

No program can keep the hold waiting with an oplock (Windows has whoever would break one wait for
its holder's answer, with no time limit): the folders on the way are opened with
`FILE_COMPLETE_IF_OPLOCKED`, and one still oplocked counts as open elsewhere.

**A copy started as administrator** (#177) has a place of its own instead of 2 and 3: a folder named
by the account's SID in the administrators' folder (`%ProgramData%\Mister Cleaner-<random>`, below;
`startup.rs` `elevated_place`). What it goes by isn't kept where the person's programs can change it,
and the person's folder stays theirs: a normal start finds it as it left it, whatever ran in between.
The account has no right there, not even to read: a program can open a file by its whole path though it
can't open the folder above. A portable copy started so uses the same place, not its `data` folder.
When it can't be had, that run keeps no settings, log or crash reports, and the bar says why: there is
no second place, since every other is one the person's programs can change. `MCL_DATA_DIR` counts as
for any copy, if the folder passes the check above.

Its options are its own once picked there. Until then the theme, the language and the last section
are the person's, read again at each start from the first of their places that has a `settings.json`
and never written down (`prefs.rs` `follow`). After a crash or a freeze the section the window opens
on instead is saved as this copy's own, so that theirs isn't followed again. Any program could have
written that file, so it is only read (`win32.rs` `persons_file`): its folder reached through held
handles as above, with no look at the path before (one would follow a link to another computer), the
file by its name alone, shared for everything, only when it is a plain file with no other name, at
most 1 MiB, and never waiting for a program that has it open or holds an oplock on it. Only values
this version knows are used (`mcl-settings`' `carry.rs`), and neither whether updates are looked for
nor Custom Clean's ticks are among them.

The window's title then starts with "Administrator:", as Windows' own command windows do: a normal
copy and one started as administrator can run side by side, each with its own folder, lock and
channel. The first start leaves a note in the bar, until it is closed, that says where the folder is
and names the three options followed: the account's it runs as, which isn't that of the person at the
screen when another account's password started it. It also says that Custom Clean's ticks aren't
followed. It names crash reports among what is kept there only in a run that makes them.
The crash report's window gives that path to copy instead of opening the folder, which the desktop
can't open. An account's SID in a log line shows as `<account>` (`mcl-crash`' `scrub.rs`).

A copy that may only read its folder (a rule somebody gave it, a write-protected place) says so:
`instance_lock` gives `LockError::Denied`. It uses the settings saved there and changes nothing: no
save, no lock, its log in the temporary folder, crash reports left for a copy that can mark them as
shown. The bar says that changes aren't kept, names the folder and says what to do.

A folder another program holds open without sharing, while Mister Cleaner isn't running, can't
be held: the log says so in words, and the folder is used again once that program lets go. A
profile's place found busy so is tried again for up to a second first (#84), so that two copies end in the same folder and single instance holds between them. A
folder made at this start (none was there: a first start, or one renamed or removed since the
last run) is said in the log too.

Why a place was passed over goes to the log. The folder is checked again each time it is made or
used, and every folder Mister Cleaner makes gets its own access rule (`win32.rs`), nothing
inherited, and owned by the Administrators when Mister Cleaner runs elevated: full control for
the Administrators and the system; for the account, read only when Mister Cleaner runs elevated (the account's other programs run unelevated under it, so they can
read the log but can't add, change or remove anything in the folder, nor rewrite its rule; the
folder above it is theirs, so the hold is what keeps the folder itself where it is), full control
in a development copy that isn't elevated. No one else.

The places for Mister Cleaner's other folders of its own (backups, tools: `writable.rs`, when
the data folder's can't be written: the profile's Local and Roaming application data, found as
the data folder's are, then the temporary folder) are taken the same way before anything is
written in them: never through a link, held for the run, and, by an elevated copy, refused when
the user's unelevated programs made them or can change them. The path used is the one the hold
gives.

With no usable place, or a log that can't go there, the run logs to a new folder in the temporary
folder (`MisterCleaner-` and 16 random hex digits, made and held as the data folder is), and its
first lines say why; it runs without single instance and saves no
settings (it uses the saved ones where it may read them, as above).

## One running copy

The first copy takes `instance.lock`, marks itself running (the named mutex
`MisterCleaner.Running`, for the installer) and listens before its window opens. A second launch
hands its command line over and ends: `/show <section>` (or `--section`) selects that section and
brings the window forward, a plain launch brings it forward, `/exit` closes it. Debug test copies
run with `MCL_NO_FOREGROUND=1` never take the foreground.

When the window can't be made (OpenGL older than 2.0, another error of eframe's, or a panic before
the window is up), the crash monitor is told the app closes normally and a plain Windows message
says what happened and what to do (`nowindow.rs`). A panic that isn't the graphics driver's has left
its crash report by then. The windows the failed start left on its thread are destroyed first:
they would answer nothing while the message is open, and a program that sends them a message and
waits would be held up. Until the message is closed this copy keeps the lock
and its channel: another launch brings the message forward (or gets it again, when it was just
closing), `/exit` closes it. The program then ends with exit code 1. A test copy
(`MCL_NO_FOREGROUND=1`), and a copy started where nobody sees a window (by a service), only log it.

Every start begins with `win32/first.rs`, before the command line is read: a library that is asked
for by its name alone after that is looked for in Windows' folder only. A library this doesn't
cover on Windows 7 (`UNHEEDING`) is loaded ahead, by its full path. If that fails, a copy with
administrator rights ends (the app says so, a helper only fails) and one without them goes on (the
app logs it, a helper writes nothing); a Windows that hasn't got the library is no failure. Windows
loads the few the program needs from the start before any line of ours, so they are kept few: the
others are loaded at their first use, by their full path (`build.rs`, `LATE`). The linker makes one
table of a library's first uses only when all its import libraries spell its name alike, so
Microsoft's are copied with ours (`one_spelling` there); `tests/late/mod.rs` and
`tools/release/start_libraries.py` check each first use of a finished program, 32-bit and 64-bit.
That copying accepts only a library built up as it knows them, so that one spelling is sure: with a
Windows SDK it doesn't know, the build stops and says which library, what it expected and found and
the SDK's version. That is this check, not a mistake in your setup: please report the message.
`tests/start.rs` has the list of the few and fails when a dependency adds one, or when the Windows it
runs on passes a function on to a library outside it. A library loaded by a full path of its own, as a graphics driver or another program's part in
ours is, comes from where that path says. The window draws with Windows' own OpenGL
(`NativeOptions::wgl_only`), loaded before the window is made; if it can't be, the message about
graphics comes instead. A Windows 7 without update KB2533623 can't limit names to its folder: a copy
without administrator rights then only leaves the working folder out and loads ahead the libraries
known to be asked for by name (`BY_NAME`), and one with them doesn't go on. That is decided right
after the first step, before the command line, the log or anything else: the app says it in a plain
message, a helper fails. This is for this program and its helpers, which are runs of it; another
program started from here looks for its libraries as it always does. `MCL_FIRST_STEP=off` leaves the
first step out, for comparison, `update` starts as an administrator's copy without the update does,
and `MCL_OPENGL=<folder>` names the OpenGL a test copy draws with (both: debug and `dev` builds).

A launch that finds the lock held by a copy that doesn't answer yet (starting, or ending) tries
again for 35 s, longer than the slowest end: a starting copy takes its command once it listens, and
an ending one, which answers `gone` once its window has closed, leaves it the lock, so closing the
window and starting the app again at once still leaves one copy. A launch still turned away after
that (a copy that holds the lock but doesn't take commands) ends, and says why in `logs\launch.log`
in the data folder (`mcl.log` is the running copy's alone). The settings are read only with the lock
held, so a new start never reads them while the last copy still saves. A lock nobody can take (no
data folder, a file in its place, an access rule) is not waited for: the copy runs on its own and
its log says why. The launch passes its right to the foreground on only once the running copy has
taken its command, to that copy; the window tries to come forward for a second, then flashes its
taskbar button.

When the window closes, the channel's gate closes first, under the lock it hands commands over
under, and what came before it is taken: a command is either taken by the window, which then
stays open for it, or answered `gone` and taken by the next copy, never answered `ok` and lost.
The copy lets go of the lock only after the log's last line.

## The log

The log never names what Mister Cleaner cleans: it says counts, sizes and categories. Every line
is also scrubbed of account folders. The folder name after a folder of accounts' folders
(`C:\Users`, as the account's own variables name it) shows as `~` for this account, in its long
or short (8.3) form, and as `<user>` for any other account. The account's folders are also found
by their real paths, links resolved, asked of the disk once when the log starts: a profile moved
to another disk by a junction shows as `~` in the data folder's path too, which is written by its
real path. A share's path is found in either form (`\\server\share\...`, `\\?\UNC\server\...`).

Crash and freeze reports work as Mister Download Manager's do. The app starts a second copy of
itself, the monitor (`--crash-monitor --data <dir> --parent <pid>`), and never writes its own
dump: when it crashes, panics or its window stops answering, it asks, and the monitor writes a
minidump of every thread from outside (`client.rs`, `monitor.rs`), of the app's process only. The
two meet on 127.0.0.1 (`loopback.rs`): the app hands the monitor a random key over the monitor's
standard input, the monitor says its port over its standard output (both pipes only the two
hold), and each connection proves both sides with that key before anything else is said. Each ping
and each dump has a number that its answer gives back, so the late answer of one that was given up is
taken for no other's (#269). The
standard input carries nothing else but the session's end (below), and it also tells the monitor the app
has ended: Windows closes it however the app ends.
The monitor's standard error is always the null device: it never inherits the app's, which can be
no open handle (in a windowed program started from a command prompt on Windows 7), and then the
monitor wouldn't start.
An app gone without its clean mark leaves a report too (kind `exit`, no dump), unless Windows
was ending the session. That holds for one that ended right after it connected, before the monitor
read a word from it (what it sent can be lost with it): the monitor makes that report once the
app's process has been gone for 8 s, with the versions it knows itself and the log as it is then. A
Mister Cleaner started again within those seconds isn't offered that report yet, and its own lines
can be in it. Windows ending the session is told to the monitor first of all, also when it is
connected only after that. The window waits for its answer 1 s at most then (`AT_SESSION_END`), and not
again for a monitor that didn't answer: Windows gives a window five seconds for its question before the
end and five for the end itself, and the settings are saved in them too. The word also
goes over the monitor's standard input (`protocol.rs` `pipe`). What was sent over the connection is lost
when Windows ends the app before the monitor has read it, but a pipe keeps it, so a monitor that hears it
late still makes no report. The monitor holds the app's process open once it has read the
key (`win32.rs` `hold_app`: opened first, then the app's end of the pipe checked to be still open,
so it is the app whatever the clock says), so its id names no other process until the monitor
ends; a dump is tried again only while the app's connection is open, and a report whose dump
failed says why ("No snapshot"), with no file left of it. When that is because the `crashes` folder
was refused, each reason has a plain sentence of its own (`place.rs` `words`, by `mcl_ipc::Cause`), and
what Windows said, with its number, is on the "Details" line under it; a folder still refused when the
report is written leaves both in `monitor.log` only, as the report goes in that folder too. A crash whose own
record can't be read is dumped without it, and its report says so. A dump is written as
`<name>.dmp.part` and gets its `.dmp` name only once it is whole (`dumpfile.rs`): until then the open
file is marked to go when it closes (`win32.rs` `DUMP_FILE`), so Windows removes it when the disk
fills up half way or the monitor is ended, and it is renamed by its handle, never over another file
(no hard link needed: FAT too). What a power cut leaves, a dump's or a report's `.part`, the next
monitor removes when it starts: exactly those names, and nothing else. When the monitor ends while
the app still runs, its standard output closes, and `mcl.log` says that crash reports are off from
then on. When a start makes none (the `crashes` folder can't be made, `win32/own.rs` starts no helper, the
monitor doesn't start), `crash::start` gives the reason and the bar says it (`startup.rs`
`tell_crash_reports`, #222). Closing it writes what it said to `crash-note.txt` in the data folder: the
same isn't said again, another reason is, and so is the same one after a run that had crash
reports. The
`crashes` and `logs` folders follow the data folder's own rule (`place.rs`, through
`mcl_ipc::take_dir`): reached through held handles, passed through a link only when an
administrator keeps it, and held until the monitor ends.
Programs of the same account can end a Mister Cleaner started as administrator, and its monitor:
Windows lets them, as it does with any other program started so. It gives them no rights; it costs
a report. With the app ended, the report says it closed unexpectedly; with both ended there is
none; with the monitor alone ended a later crash leaves none, and `mcl.log` says so. Once the
monitor has left, the account can also rename the data folder as a whole, which is in its own
profile: the next start as administrator uses only a folder that is the administrators' own, and
sets aside one that another program made.
A report (`report.rs`, in
`<data>\crashes\` beside its `.dmp`, both new files) has a stable signature (the first of Mister
Cleaner's own functions on the stack that matters), a freeze's verdict (running, waiting,
starved, over before the snapshot), the stacks named from a release's `.sym` files or the
program's own PDB (`analyze.rs`), the log's last lines, and every account's folder hidden as in
the log. `mcl-symbolicate` reads a `.dmp` with a release's symbols zip; it opens the files the
dump names only with `--native-debug-info`, and only on a local drive. It also reads a report's
text with the `.pdb` kept from its program's build (`kept.rs`), for a copy that has no symbols zip. The
`.pdb` needs line tables, which every release build has (`[profile.release]` in `Cargo.toml`);
`tools/release/build-zip.ps1` keeps it for each zip, and stops while the shell sets a `CARGO_PROFILE_*`.

The app's side is `crash.rs` and `crashui.rs`. Only the running copy starts a monitor, once its log
has started, with the data folder's `crashes` folder made first with the data folder's own rule;
the monitor is the same windowed program, so it has no console and no window, and it runs as the
app does (elevated when the app is). The app attaches crash-handler for native crashes
(`win32.rs`), sets a panic hook that sends the panic's message and place and asks for a dump once
(no backtrace: naming it would load debug info in the crashing app; the dump has the stacks), and
runs a freeze watchdog: each frame is two timed stretches (its logic and its drawing, in `Shell`),
and one running past 8 s is told to the monitor with the window thread's processor time and dumped
while still stuck (a tick that came very late is the computer waking, not a freeze; the panic
hook's own time on the window thread isn't counted). A panic Mister Cleaner catches itself (a
background task's, run through `caught.rs`) is only logged: it closed nothing. The connection stays
open after a dump, so a freeze the window recovers from, a later crash and the close are still
heard (a second report for a second problem). The main window's procedure tells the monitor when
Windows ends the session, and a normal close sends the clean mark. The monitor writes each report
and leaves with the app (`<data>\logs\monitor.log`). The next start offers the newest report not
offered before (`crashes\offered.txt` lists those shown), in a window drawn over the dimmed main
one: what happened, the report to read, select and copy, Open folder, and Report on GitHub, which
opens the bug form, empty, to paste the report into. The link and the folder are opened by the desktop's own shell
(`IShellDispatch2::ShellExecute` of the desktop's shell view, found through `IShellWindows`: the
documented way to start something as the signed-in user, unelevated); with no desktop shell nothing
is started, and the window offers to copy the link instead. Nothing of COM's leaves the calls'
COM scope: a failed call's error is turned into plain text and code before COM ends on the
thread, since releasing its error object later could reach a DLL already unloaded. Nothing of the report is in
the address: GitHub gets that as the page opens, before the person submits anything. With a memory dump
beside the report the window says not to attach files from the folder. Nothing is sent by itself. Debug and `dev` builds
read `MCL_CRASH_TEST=crash|panic|freeze|spin|spin-crash` (the window crashes, panics, deadlocks,
runs for 12 s, or runs for 12 s and crashes 4 s later, once the monitor is connected, with Windows'
error boxes off), `MCL_CRASH_TEST=report` (the report window from a made-up report; `report-admin`:
as a copy started as administrator shows it) and `MCL_CRASH_TEST=monitor-panic` (the monitor itself
panics; its log says why, as its standard error goes nowhere).

## The change engine (`crates/changes`)

Every change Mister Cleaner makes to the system goes through `Engine`, so each one is previewed
and journalled with its old value, and can be undone where the table below names an undo (#18).

**Changes** (`Change`), each with its target, the state the engine reads before and after
(`State`), and its undo (`Change::undo`):

| Change | Old state kept | Undo |
|---|---|---|
| `SetValue`, `DeleteValue` (registry) | the value's raw type and bytes, or "missing"; the keys a write created | exact: the bytes written back, created keys removed again when empty |
| `DeleteKey` | the whole key, exported (values, subkeys, SDDL) to the holding area, with a hash; it goes only if that is still what the preview saw, looked at when it is saved and again right before | exact: imported back |
| `Remove` (file or folder), `RemoveEmptyFolder` | kind, size, write time; the item itself in the holding area | exact until the holding area is purged: moved back |
| `Truncate` (empty a file in place) | size, write time; a copy of the content in the holding area | exact until purged: the copy written back into the same file |
| `ServiceStart` | the start type (delayed included) | exact |
| `Task` | on or off | exact |
| `HideMenuEntry` | the `Blocked` or `LegacyDisable` value | exact (it is a registry value) |
| `RemovePackage` | name, publisher, version, Store family | a Store app, each by the way back found for it and kept in the journal: put back from the files Windows keeps, without its data; one from the Store: tried from the files Windows may still have (it tells only administrators, and nothing is downloaded), else installed again from the Store by the person; or not at all, also when where it came from can't be read. Whether it is back is read from Windows, and a failed try leaves the removal as it was; a removal whose outcome isn't known yet isn't put back, forced or not. A provisioned app or a desktop program: only with the restore point. The preview says so. A Store app goes one by one, only from the side of the account that has it: its intent is written when its turn comes, never before (a crash leaves no word about the ones after it), it is read again right before, judged after by whether it is there, and "not known yet" when Windows doesn't answer in time or the question fails (`settle_apps` looks again; what it then finds gone is said to be gone, not to have been removed here: `StepView::looked`) |

**A batch** (`Engine::run`, from an `Engine::preview` the person saw): a restore point first (if
none can be made, the caller's `Ask` decides whether to go on; "no" changes nothing). A page that
runs a batch (`Engine::run_with_progress`, on a thread of its own) shares a `RunProgress` with it:
the stage to show (asking for the restore point, Windows making it, waiting for it in System
Restore's list, making the changes) and a Cancel, which counts until the changes start and is
refused after. A cancelled batch changes nothing, and its report and the journal say what became
of the restore point (`CancelledPoint`: not asked for, none made, being made, made, unknown). Then the
changes in order, in chunks of up to 256: each target is read again (changed since the preview:
skipped, never touched) and what its undo needs is saved; the chunk's intents are written to the
journal and flushed to the disk; then each change is checked once more right before it is made
(the checks below, nothing remembered from the changes before it) and made through a handle
the system checks against the file id that check read; their outcomes are written and flushed.
Two disk flushes per chunk, not per change: 4,000 file moves take about 0.2 s against the fake.
The registry is put on the disk too (`System::reg_flush`: each hive a chunk wrote in, once) before the
journal says that a value or key is changed, or that a change of it is undone: Windows does that only seconds later, and a power cut in
between would make the journal's word untrue. If it can't be, neither
a change nor its undo gets an outcome: the step stays open and its saved copy is kept. Open steps are settled
at the next start and before the next batch, by the same look at what is there once it is on the disk; until
then a new change at the same place is skipped. An undo of an open step puts back what is there to put back
in the running Windows, and stays open itself until that is on the disk. As long as no write to the disk
succeeds, only the newest of two changes at the same place comes back so: the older one waits, with its saved
copy ([#328](https://github.com/anefzaoui/mistercleaner/issues/328)). Such a write has no time limit: on a slow
disk the engine waits for it.
A change whose undo can't be saved whole (a key whose security can't be read, or that
this program couldn't make again, or couldn't go on with after a cut undo: Windows lets an account remove a key of its own registry that belongs to
the Administrators, and refuses to let it make one, `reg_can_make`) is skipped, not
made without it. Not noticed: a key's own integrity label, which its copy doesn't have, and permissions that change
between that question and the removal.

**Counted, and stopped** (`RunProgress::counted`, `RunProgress::stop`): a preview, a batch, an undo and a
deletion for good each count their changes from 0, those left or failed too, for a page to show
(`preview_counted`, `run_with_progress`, `undo_batch_counted`, `purge_batch_counted`; a `RunProgress` of
its own for each). All four can be stopped, never inside a set. A stopped preview is none: a part would
look like the whole. A batch stops between two changes. An undo and a deletion stop between two chunks,
since a chunk's intents are written first, and what they didn't begin is in their report (`not_begun`):
it stands as before, to be undone or deleted later. What a deletion says it freed (`PurgeReport::bytes`)
is what the drive gets back: a file counts when its last name goes, in a folder too. One whose deletion had begun earlier can't be undone
any more, so it is among the failed ones, for the next deletion.

**Failure halfway:** the first change that fails stops the batch (`Outcome::Halted`). The
changes before it stay made; the rest of its chunk is journalled as not made; the caller offers
`undo_batch`. The engine doesn't undo by itself: the person sees what was done and decides, and an
automatic undo that failed in turn would leave a state nobody chose.
The report has why as a value too (`BatchReport::halt`): the drive is full, or anything else. A stop and
no room among the kept files are values of their own (`Outcome::Stopped`, `EngineError::NoRoom`).

**Asked before a set moves** (`Ask::before_set`): right before the first file of a set
(`Preview::together`) moves, its caller is asked, with the numbers of the changes of it that are to be made. That is the last
moment to see that its program started since the preview. What the caller gives back is kept until the set's last file has moved or was left (a
program's lock file, held open so that it can't start into half a set), and let go before the next set is
asked about. When the caller says no, all of them stay, with its reason, and the batch goes on. After a yes
all of the set is looked at once more, as the caller may have taken its time: when one of its files,
values, services or tasks isn't as it was, that counts as a no for all of them, and nothing of the set is
made. A panic in the caller's code
closes the engine until it is opened again. The question comes
after their intents are on the disk, so it is one more reason among those that leave a change unmade
(`skipped`): no write, flush or move is added or changes its place.

**While nothing of a set is made, one keeps all.** The preview refuses the others of a set with a change that
can't be made (`Refusal::ItsSet`), so that a page doesn't count them. When one was changed, replaced or
refused since, before the intents or right before the first is made, all stay and the caller isn't asked.
The same when the first one can't be moved, because a program has it open for one, and nothing of it was
moved. The journal names the change the others stay for, and they have a word of their own (`Left::ItsSet`):
a page doesn't say "in use" of a file that nobody has open. An engine from before that word can't read a
line with it: to it the journal is damaged, so it doesn't open and changes nothing, and the line is never
passed over. One that is so already, or that wasn't there at the
preview, keeps nobody. The copy of a key
that was saved for such a set is deleted before the journal says that the key stays; one that couldn't be
deleted is no sign of a lost line. **The limit:** whether a file is in use shows only as it is moved, and a file can be
written to after the first one moved. A later file of the set then stays alone and the set ends half made: the
journal and the report name the one that stayed, and an undo brings the others back.

**The administrators' folder** (`win32/admin_home.rs`) is
`%ProgramData%\Mister Cleaner-<16 random hex digits>`: what no program without administrator rights
may change or read. (With UAC switched off, all the programs of an administrator's account have them.)
Every account may add folders to `%ProgramData%`, so one with a fixed name could be made first by any
program and would then be refused for ever. This one is made with its rule in the same call
(Administrators and SYSTEM only; an owner may only read the rule, as what is written there may be the
account's own), never taken over when the name exists, and its name is then written
down in `HKLM\SOFTWARE\Mister Cleaner` (`AdminFolder`), which everyone can read and only
administrators can write. A name there that isn't of this form is ignored. When the folder fails the
check because others can change it by now, nothing in it is used or touched: a new one is made, and
the old name moves to `AdminFoldersBefore`, so that it stays Mister Cleaner's own (nothing cleans
there) and a page can say that something is still held in it. Only that judgement leaves a folder: one
that is busy, or that Windows doesn't let us look at now, stays the one written down, and the copy goes
without it. Two copies take turns, and one that gets no turn (another program may have taken the lock's
name) uses the folder written down but makes none, so no folder in use is lost from the record.
`%ProgramData%` itself is judged and held first: nothing is made through a link in its place, or while
another program keeps it to itself. A copy that gets no folder works without one for that run.

What it doesn't do: a folder found again is checked for who can change it, not for who can read it.
Nothing removes the folders or the key yet, as there is no uninstaller. A start cut off between making a
folder and writing it down leaves an empty one no record names. And when Windows' `%ProgramData%` is
moved, a folder in the old place isn't known any more, since only names are written down.

**Two sides** (`Side`). Mister Cleaner starts with the person's own rights. Their own files and
registry are changed by an engine of theirs (`Side::Person`), what belongs to the computer by one
in a process started as administrator for that job (`Side::Windows`; the rest of this section is
about it unless it says otherwise). Each has its journal and holding area, and their batches of
one run share a number (`Preview::of_run`). The person's engine keeps to the folders it is given
and the account's own registry, in a clean and in an undo, whatever its journal says; it makes no
restore point and leaves a held item's rights as they are. Its folder is in the profile, where any
program of the account can write, so it never opens in a process with more rights than those
programs have (`System::raised`, `EngineError::Raised`). A batch says which account it was made
for: another account sees the person's batches but neither undoes nor deletes them, and doesn't
undo an `HKCU` entry of the computer's journal. The app doesn't open either engine yet.

**The engine's folder** is given to it (`Config::dir`): `changes` in the administrators' folder, which
only administrators can write, as this engine runs elevated and acts on what its journal says (an undo
moves files, a purge deletes them), so a folder any program could write would let it steer those.
`System::secure_dir` creates it owned by Administrators with a protected DACL (SYSTEM and
Administrators only) and refuses one that others can write, or that has a folder others can write,
or a junction, anywhere between it and `%ProgramData%`; the engine doesn't open then
(`EngineError::Insecure`). While another program has something in it open, so that this can't be told, it
doesn't open either, but says so (`EngineError::InUse`: a later try can work). It keeps the folder and its parents open while the engine lives, so none
can be swapped while it works. The export hash catches damage, not forgery: the DACL does that.

**The journal** (`journal.jsonl`): one record per line, only appended, every write flushed
(`sync_data`) before the engine goes on; one engine at a time holds `journal.lock`. A line is its
number in the file, a checksum of the format, the number and the record (FNV-1a, 64 bits: it catches damage, not
forgery) and the record as JSON: `1 <checksum> {"t":"header","format":4}` first (formats 1 to 3
were never released and aren't read), then per batch: `batch` (id, time, title, count, what made it, the account it
was made for, the run's number, and whether its files were to be deleted at once), `restore_point`
(made or failed, and whether the caller went on), per change an `intent` (batch, number, time, the
change, old and new state, created keys, holding item, export hash) and its outcome (`done`,
`failed` with `partial`, or `skipped`, for a file to clean with the reason a page counts), and
`end` (complete, halted, stopped, cancelled, interrupted). Undo and purge are journalled the same
way (`undo_intent` / `undone` / `undo_failed`, `purge_intent` / `purged`), and so is a held item
that couldn't be locked down (`lock`). Times are milliseconds since 1970. A field this
version doesn't know is ignored, so one that changes what may be undone or deleted needs a new
format.

**Reading it.** Opening reads one line at a time and gives each record to the batches in memory before
the next: the file and its lines are never in memory whole. Only a repair and `Engine::compact` keep them, as they write
them again.

**A damaged journal.** Part of a line at the end, without its line end, is what a cut write leaves: it is
saved in `journal.cut-<n>.txt` and taken off when the journal is opened. So are zeros from there to the very
end: the disk had made room for the write, and its bytes never arrived. Anything else that doesn't
read, a line missing or there twice is damage, and so are zeros anywhere else, a file of only zeros, and
zeros at the end while a file is held, or a key's copy whose key is gone, that no line tells of (lines
that had arrived were lost then): the journal doesn't open
(`JournalError::Corrupt`), nothing is changed, and the person is asked. `Engine::open_damaged` then
opens it from its good lines, with the damaged file kept as `journal.damaged-<n>.jsonl`. As a later
line about a change may be lost, each is looked at again: a file found in the holding area by its id is
held, whatever the lines say. Nothing is deleted by that, not even what a purge was about to delete.
A batch whose first line was lost has no account, and what it changed goes back only when the person
says that it is theirs (`force`), but never an account's own registry (`HKCU`). A held item whose own line was lost is listed by
`Engine::stray_items`: where it was isn't known any more. The repair is a line of the journal itself:
`Recovery::damage` tells it at every start until the person has seen it (`Engine::damage_seen`), also when
the app ended right after the repair. `journal::set_aside` still moves a journal
aside, untouched, so that a new one can start.

`Engine::compact` rewrites the journal (beside it, flushed, then one rename) without the batches
nothing is left to do for, so it grows with what can still be undone, not with history.

**After a crash**, opening replays the journal and looks at the system for each change with an
intent and no outcome: as after → applied; as before → not applied; a key partly removed, or put back but for some of its subkeys → partial
(its undo makes only the subkeys that are missing, each first one where nothing is, and looks at the whole
key after it); anything else → unknown (undo needs `force`). A key is only partly
removed when all that is left of it is in its saved copy, unchanged; one that its program wrote into, or
made again, since the crash is unknown, since what is there is newer than the copy. The undo asks the same
again, also right before it writes and after; one that isn't whole then stays unknown, with its copy, also
when a deletion for good comes by. A value, a service or a task whose change failed is never half made: when it is
neither as before nor as changed, a plain undo asks. An undo or purge
cut short is settled the same way. A file or folder that was moved is known by its id in the
holding area, whatever is at its old place by then (a program makes its cache file again at once).
Windows 7 has only the low half of a drive's number, so after an upgrade that half is compared.
A start never begins a deletion; it finishes the ones that were written down, each only for the
file with the id that was held. Batches without an end are ended as interrupted.

**What a cut leaves before a line is written.** A batch's folder is made just before its first line, and keys are
saved just before the lines about them. The next start removes such an empty folder, and such a copy when its batch was cut,
its number is behind every line of the batch, and the key is there just as the copy has it (each copy says which
key it is). Any other stays and is listed by `Engine::stray_items`. Nothing of this is done after a repair of the journal.

**What can't be noticed.** If zeros stand where lines about registry values, services or tasks had already arrived, nothing
in the holding area shows it, and those changes can't be undone any more. That takes a disk that lost what it had
reported as written; the bytes are kept in `journal.cut-<n>.txt`.

**A file to clean that can't go** (`Clean`, `RemoveEmptyFolder`) is left where it is with why
(`Left`: in use, excluded, on another drive, changed, gone, denied, not empty, refused), and the
batch goes on. Only a holding area that takes nothing more (the drive is full, the name is taken)
stops it. Any other change that fails stops its batch.

**Deleted at once** (`Preview::deleting_at_once`, only when the person was asked in so many
words): each file still goes through the holding area. When a chunk's moves are journalled, the
deletion of its files is written down, made, and written down as made. A set (`Preview::together`:
a database and its journal) is never split between chunks, and nothing of it is deleted unless all
of it is held. A stop (`RunProgress::stop`) comes between two changes or sets: finished chunks are
gone, the one it came in stays held. Key exports are kept either way. What is really gone is in
`BatchReport::deleted`, not in `done`: a page counts from there.

**Undo** (`undo_change`, `undo_batch` last change first, `undo_since` a time, newest batch
first) needs only the journal. It refuses, and says why, when a later change on the same target
still stands (undo that first), when the target was changed since by something else (`force`
writes the old state over it), when the holding item was purged, or when the target's place
fails the checks below, made right before each undo with the batch's own exclusions (kept in its
journal record): an undo never puts a file back through a junction made since. An undo that
fails partway is recorded as partly undone: its holding item is kept, and the next undo needs
`force`. An emptied folder that is there again, as a cache's is once its program has run, counts as already
as before when a plain folder is at its place (no link, nothing kept in the cloud) and the held one is
still empty: the new folder stays, with its own rights and dates, the held one is deleted (Windows
refuses that when something is in it), and the change is undone. Its files then go back into the new
folder; one whose name is taken there stays held, by itself. A held folder that something was put into
stays held too, for a person to look at, and isn't in its files' way.

**The holding area** (`<dir>\holding\b<batch>\<n>`, and `<n>.key.json` exports) is emptied only by
`Engine::purge(kind, before)`, for batches of one kind (`BatchKind`: what frees the space of a
clean never ends a tweak's undo) older than a time whose changes are all settled, by
`Engine::purge_batch` for one batch the person names, and by a batch that deletes at once; a change cut by a crash, of unknown outcome, partly undone, or of a batch
that hasn't ended keeps its item. A file that a crash cut before its move and that its program wrote
since is `NotApplied`: nothing of it is held, so it never went. One that is neither at its place nor held
stays unknown, and a purge writes it off, so it doesn't keep its set or its batch for ever. Once a purge's intent is written, the change can't be undone any
more. An item's place is worked out from its batch and number, never read from the journal's text,
so an edited journal can't point a purge or an undo elsewhere. Each batch makes its `b<batch>`
folder when it starts and takes the next number while one is there, so a lost journal never starts
again over items still held.

**Deleted for good** goes for registry values too. What a value held is only in the journal, so a
purge marks it like a held file, and ends with a rewrite of the journal without that batch
(`Engine::compact`). First the removal itself is put on the disk: Windows writes its registry some
seconds late, and a power cut would bring back what nothing knows of any more. A removal that can't
be written stays, with its undo. (A clean whose flush Windows refuses goes on, with a line in the log: a power
cut soon after can leave a part of the key, and its undo then asks for `force`. The saved copy is there.)
What "for good" doesn't reach:

- the copies kept of a damaged journal (`journal.damaged-*`, `journal.cut-*`): they hold the old data
  of values until the person deletes them;
- a batch of which something is left (a held file another program has open, a change that isn't
  settled): the journal keeps all its lines until the rest is purged, and the report says so
  (`PurgeReport::still_told`). After a purge that a crash cut and the next start finished, the
  caller rewrites the journal (`Recovery::found` has `Purged`);
- the disk itself: a deleted file's content stays on it until Windows writes something there.

Changes with nothing to delete (a service, a task, an app) are reported as kept, never passed over.
**Never by age yet:** `Engine::purge` goes by the clock alone, and a clock that stood in the past and is put
right would end the undo of a clean made a minute ago. Nothing calls it. A caller has to count the days
that the app has really seen pass; until there is one, room is made only when the person asks for it.
The files of one set go whole or not at all: their lines reach the disk in one write, one of them
that isn't settled keeps all, and when a cut leaves only the first lines, the next start deletes the
rest too.

A file to clean (`Change::Clean`) goes as the preview saw it, or stays. The preview keeps all the file
system says of it (`System::look`: its id, names, size, three times and the time of any change) and refuses
one that is read-only or kept in the cloud, before anything else opens it. `System::take_file` then does
everything through one handle: the file is opened alone, so one that any program has open stays, and
without waiting for a program that holds a lock on it; it is compared whole with what the preview saw,
its rights with the ones the journal has; its extra streams are opened alone too, and kept open while it
moves (a program can have only one of those open); it is moved, locked, and its names are counted again.
A file whose streams can't be listed or opened stays. A program can also close a file and keep it mapped
in its memory: one that can write there keeps the file where it is, one that only reads doesn't (it goes
on reading what it had). A program that opens its file anew for each write, and has it closed at that
moment, isn't seen; nor is one that has a stream open only for its attributes, or makes a new stream between
the list and the move. A
folder that took a listed file's place is refused, at the preview (`Refusal::NotAFile`) and as it is moved:
it would go with all that is in it. What a tweak removes is still moved in three steps, each checked against the file id.

Only what is on the holding area's volume is taken: a move there is a
rename, which keeps rights, streams, attributes and hard links and can't fill another drive (a
holding folder per volume is for later). A held item is for administrators only while it is held
(`HELD_SECURITY`): its own security descriptor is kept in its step and put back before it moves
back. One that can't be locked down goes back where it was; if that fails too it stays held, the
journal says it isn't locked, and each start tries again. An undo that can't move it back locks it
again. A file with other names (hard links) isn't locked: they share its rights; one that got another
name while it was locked gets its own back, at the next start if the PC stopped in between. An empty folder is
listed on its own handle before it moves and again once it is held: a file made in it on the way
sends it back. `Engine::orphaned` lists the batch folders a set-aside journal left, and
`Engine::purge_orphaned` deletes one when a person says so. A purge deletes by handle, checked
against the held item's file id, and never enters a junction swapped in during it. An emptied
folder is deleted as a folder only (`System::delete_empty_folder`): when a program made a file in
it while it was held, Windows refuses, the file stays, and the change becomes one a person looks
at, as it does when something else is in a held item's place.

**Never its own files, never by pattern, never through a link.** Each change names one exact
target. Every file or folder change is checked in the preview and again right before it is made
(a plan can go stale: a folder swapped for a junction, a file replaced), and is skipped, left
untouched, when:

- a part of its path, or of its declared root, is `.` or `..` (never resolved by text);
- a part of its path ends with a dot or a space: Windows drops them, so `a.tmp.` would send `a.tmp`
  beside it away. By its `\\?\` path the very file goes (only the preview refuses it: an undo of what an
  older journal has goes on);
- a junction, symbolic link or mount point is anywhere on its path, the target included
  (`System::link_on_path`, each part opened without following it);
- it is, is inside, or holds the engine's folder or a folder given in `Config` (the data folder:
  logs, settings, update files; the program's folder), compared by file identity (volume serial
  and file id, `System::file_id`) so short names, trailing dots and `\\?\` forms can't get
  around it, and by its normal spelling;
- the same for the person's exclusions (`Exclusions`, given to `preview_excluding`);
- it is there but its file system gives no file id (FAT, exFAT, a share): nothing above could
  be checked;
- it is on another volume than the holding area;
- it isn't inside the root its cleaner declared (`root`, by identity; when neither is there any more,
  by the names written below it, so an undo makes a cleaned folder again that was removed since);
- it empties a file with more than one hard link (the others would be emptied too).

The file id the preview read is pinned in the change's step: a target swapped for another
file or folder of the same name since the preview is left untouched. A path that names a
stream (`:` after the drive letter) is refused. An undo also checks the place it moves back to:
the nearest folder above that exists is opened without following a link and compared with the
id read in the check, so a junction swapped onto the way back is never entered.

Then the system acts on a handle: it opens the target without following a link and compares the
file id, volume and final path on that handle with what the engine checked, and moves (a rename
by handle), copies, empties or writes back through it. A swap between the check and the call is
`ErrorKind::Changed`: nothing done, the change skipped. Within a batch, two changes overlap when
their paths do or their file ids do (a short 8.3 name and the long one are one place).

**No database by mistake.** Every file to clean has its first 16 bytes read on the handle that moves it
(`System::take_file`), and one that starts like a database (SQLite, a registry hive, ESE) stays
(`Left::Changed`), as does one that can't be read (`Left::Refused`): its log or its index would stay
behind. It can have become one since the files were sorted, or have a size for which `group` below doesn't
open a file. Only the files of a real set go without this look, and the caller has to name them
(`Preview::known_database`): forgetting it keeps a file and never loses one. A browser's other file
(`Kind::BrowserFile`) is a set of one and is never named so.

**Too recent, asked of the file itself.** An item's limit (24 hours for most) is given to the engine with
the changes it is for (`Preview::settled_before`), which asks it of what `System::look` read: a file made,
written or changed in any way after it stays (`Refusal::Recent`), as does one without all three dates. The
time of any change is the file system's own: an old file that a program put there today has a new one. The
file that moves must still have the very times the limit was asked of, so the limit holds for it too. A
folder that was moved in today, with old files in it, isn't seen here: its files keep all their times.

**Written by another program meanwhile.** A chunk is checked together and made one after another, and
so is its undo, so each place is looked at again right before it is written. A registry value, a
service or a task that isn't what the undo would bring back is left (`Left::Changed`, `Left::Gone`)
and the batch goes on. A file to empty must have the size and write time its copy was made at, read
from the handle that empties it. The copy gets that write time last, after its content is on the disk: one
without it was cut by a crash, before anything was emptied, and is never written back, forced or not. An undo that finds something new in its place leaves it
(`UndoError::Drifted`; only `force` writes over it), and three calls refuse by themselves at the very
last moment: a file is never moved onto another, a key has to be newly made, and an emptied file must
still be empty on a handle that lets no one else write. A key goes from its subkeys up, and each of
them is compared with the saved copy again right before it goes (`System::reg_delete_key_as`). When
something newer is found after a part went, the batch stops there, the key is "unknown", and only the
person can say that the copy may be written over what is there. Three gaps stay, since Windows has no
call for them: a registry value written between that last look and the write, a value written into a key
between its last look and its removal, and a line that a program adds to its own open log between the
look and the emptying.

**Registry keys** are compared in one spelling (`hives.rs`): `HKCU` as `HKU\<SID>` (the SID from
`System::user_sid`), `HKCU\Software\Classes` as `HKU\<SID>_Classes`, the 32-bit view as
`WOW6432Node` where WOW64 redirects (Microsoft's table of shared and redirected keys, Windows 7
and later) and WOW64's compatibility links folded, `CurrentControlSet` as the control set
`SYSTEM\Select` names (an unreadable or invalid `Select\Current` keeps the engine closed),
its `Hardware Profiles\Current` as `Hardware Profiles\0001` (what `HKCC` shows). Only `\`
separates a key's parts: `/` is part of a name. The engine hands the system only these real
keys, and the system opens each part with `REG_OPTION_OPEN_LINK` and refuses a link key anywhere
on the way (`KeyLink`). Own keys and exclusions are matched in both views. Changes through `HKCR`
or `HKCC` are refused (views of other keys, where a write can land in another hive than the one
read; an exclusion through them holds for every key they show). Registry changes are refused for
the program's own keys and for excluded keys, and a key is never removed when an exclusion lies
under it. A hive (`HKLM\SOFTWARE`, `SYSTEM`, `SAM`, `SECURITY`, `HARDWARE`, `BCD…`,
`COMPONENTS`, `DRIVERS`, `HKU\<SID>`, `HKU\<SID>_Classes`), a control set, and the trunks every
program's keys hang from (`HKLM\SOFTWARE\Microsoft`, `\Classes`, `\Policies`, `\WOW6432Node`,
`HKCU\Software`, a control set's `Services`, …, in both views) are never removed whole. An
undo removes only created keys that are the value's own key or above it, never a trunk,
whatever the journal says; a journal with one batch started twice is damage. A key whose
security
descriptor can't be read isn't removed, and its export keeps its class and whether it is
volatile. The registry side of `System` never follows a symbolic key, and a key's removal opens
each subkey with `REG_OPTION_OPEN_LINK` (not `RegDeleteTreeW`, which follows link subkeys).

**Apps:** a desktop program whose uninstaller is registered for the account (`HKCU`) isn't
removed: anything the account runs could have written that command, and Mister Cleaner would run
it as administrator. Only `HKLM` uninstall commands run, never through a shell. A desktop
program's id is read strictly (`PackageId::desktop_app`: `<name>` or `HKLM32\<name>`, one key
name, nothing else); any other is refused.

**The log** gets batch numbers, counts by kind (`Preview::summary`), and error kinds and codes.
Never a path, key, value or error text. The journal has them (undo needs them); it stays in the
engine's folder and never goes into a crash report.

**The Windows side** is the `System` trait (`crates/changes/src/system.rs`), whose documentation
is the contract its implementation in the app (`Win32System`, `win32/changes.rs`) keeps: exact targets only, all or
nothing where possible, "missing" as `Ok(None)`, Windows error codes, no elevation of its own,
Unicode only, a moved folder's links moved as links, no restore point reported that Windows
didn't make (it makes at most one a day), file operations on a handle checked against the
engine's file id, moves only within one volume, no file id where the file system has no stable
one, an admin-only engine folder. Its module documentation ends with the checklist the
implementation is reviewed against, point by point, each with a VM test. Tests use `FakeSystem`
(feature `fake`), an in-memory Windows
with failures, crashes and other programs' steps (`before_op`, `after_op`) on demand.

**`Win32System`** (`crates/app/src/win32/changes.rs`, a part of `win32.rs`'s module kept in a
file of its own) is that implementation. Files and folders are reached from their volume's root
one name at a time, each opened relative to the folder above (`NtCreateFile` with a root
directory) without following a link, so a junction swapped in anywhere on the way is refused
rather than entered; every change is then made through the handle that was checked against the
engine's file id (id, volume, final path, hard links): a move is a rename by handle into a
destination reached the same way, a purge lists and deletes by handle, deepest first, links as
links. A file to clean is opened with no sharing at all, for deletion, reading and writing (neither is
done; asking for it finds a running program and a loaded library too), in
`crates/app/src/win32/changes/take.rs`; there too is what tells a file kept in the cloud: its marks, its
folder's own list (opening some of them would fetch them) and Windows' word on synced folders, asked
first: without its sync program running, such a folder isn't even listed. Registry keys are opened one part at a time from their hive with `REG_OPTION_OPEN_LINK`,
each part checked not to be a link key; values are read and written raw (`NtQueryValueKey`,
`NtSetValueKey`: the `Reg*` calls change a string without its NUL), keys removed by handle
deepest first. A security descriptor is set on the item alone (`SetKernelObjectSecurity`, an
owner given back with the right to restore), so a held item's rule comes back exactly. The
engine's folder is checked from `%ProgramData%` down (for `%ProgramData%` itself, only that
others can't rename it or remove what it holds), made where missing for the Administrators and
the system only, and held open without delete sharing while the engine lives. A restore point
is asked of a helper run of the app itself (`mistercleaner --restore-point <description>`,
no window, no console): `SRSetRestorePointW` needs its caller's COM security opened first
(`CoInitializeSecurity`, one setting for a whole process, which the app itself never makes).
In a program people get the helper answers only once an act that takes a restore point is switched on
(`RESTORE_POINT` in `crates/app/src/abilities.rs`); until then it ends at once and asks Windows nothing.
Windows finishes the point's snapshot for the process that asked, after it was ended, and drops it
if that process is gone; it may have deleted the oldest point to make room by then. So the helper
stays until the app says that the point is listed. When the app is closed or crashes, waits no
longer for an answer, or can't read the list, the helper isn't ended: it looks at the list itself,
stays until the point is there, and leaves it, as nobody cancelled it. A shutdown, a sign-out or a
power cut while Windows works can still cost the point and the older one it made room with: no
program can fully prevent that. A point is reported only when System Restore's own list (WMI, through `win32.rs`'s one helper, `wmi`) has a new one with its description;
Windows' one-a-day limit is reported as skipped, and a point not listed in ten minutes as
not listed in time, with its number, never as made. A read of the list that times out meanwhile
counts as not listed yet; any other error ends the wait. The list is read once before the point is
asked for too (a read that times out is tried again for a minute): without it no point is asked
for. The log says how long each step took. A Cancel is looked at throughout and the call returns
about a second later at most, never cutting a point Windows is making: the helper, told on its
standard input with the numbers of the points there were before, finishes it, waits until it is
listed, then tries to remove it (`SRRemoveRestorePoint`), with nobody
waiting (`win32/changes/cancel.rs`).
It removes only its own: Windows' daily limit answers with an older point's number, so a number
from before, one the helper saw itself right before it asked Windows, or one listed with another
description is left alone, and when the helper couldn't read the list it removes nothing. The list
counts only whole: one point in it that can't be read is an error.
One helper works at a time (a named lock; without it Windows isn't asked), so a point asked for next
is never taken for the one being removed. An app that is gone gives up a point Windows wasn't asked
for yet.

How long it can all take, when everything is as slow as it is waited for: the list from before,
under four minutes; the helper's answer, thirty (its turn, fifteen at most, and its own read of the
list in them); the new point in the list, under sixteen: about fifty minutes. A Cancel ends that at
any moment, so the limits are kept long: a slow disk took up to nine minutes to make a point and
more than a minute to list it, and one given up on too early is a point the person doesn't have, or
doesn't know of.

A helper whose point isn't listed yet outlives the call, and the app when it is closed: for twenty
minutes at most, then it ends whatever Windows does; one that isn't stuck ends by itself a last look
at the list earlier (under three minutes) and says that its point is left to Windows. The time the
PC sleeps doesn't count: the time from one look to the next counts for no more than a look can take,
and the process's own end is waited for in steps of five seconds, as a wait goes on during a sleep up
to Windows 7. Until it ends it runs from the program's file, which can't be
replaced or renamed meanwhile. So an update, which has to end the app first (`win32/own.rs`), has to wait for
the helper too, or try again later; it must not end it, as Windows would drop the point half made.
The helper's own end isn't sooner for the same reason: the half made point may have cost the last
older one.

Nor should another program end it: Windows may let a normal program of the same sign-in end an
elevated process. So an elevated app starts the helper with a rule on its process and first thread
(`win32/changes/start.rs`): only administrators and the system have any right to them, from the
first moment. Tried in test machines, a normal program of the same sign-in ended an elevated process
without the rule, and was refused at every helper it tried: 28 on Windows 7 SP1, 22 on Windows 10, 20
on Windows 11. Nothing else relies on the rule.

Windows keeps restore points within a storage limit, and may delete the oldest to make room for a new
one, before it shows or a few seconds after (System log, Volsnap event 33). So a cancelled point is
removed only when every point the helper saw before it asked is still there beside it, and again in a
look at the list begun thirty seconds later (a slow read isn't time gone by: its answer may date from
its start; nor is a standstill, the PC asleep or a disk that hangs, when Windows deletes nothing
either: the time from one look to the next counts for ten seconds at most, and the time up to a look
whose list couldn't be read not at all); else it stays, in the
place of the one it cost. What nothing here prevents: that deletion itself, and that Windows, on a
slow disk, may drop them all (event 25).

Each question to
WMI runs on a thread of its own with a limit for all of it (connecting, starting the query, its
rows: under three minutes), as Windows gives starting a query none. A call that never comes back
leaves its thread behind, which owns all it uses. There are four places for such threads, taken
before a thread starts: with none free a question waits for one within its limit, and with all four
held by calls left behind WMI isn't asked again until one comes back. Its tests run on this PC
in a test folder and key of their own; the `vm_*` ones (HKLM, System32, `%ProgramData%`,
restore points, FAT and exFAT disks, owners given back) run only in the test machines, elevated,
with the rest of the module.

Still to do on the Windows side: services, scheduled tasks and app removal (they answer
`Unsupported`, "not supported yet", so the engine refuses those changes in the preview); a
holding folder per volume (admin-only) so files on other drives can be taken; running an
account's uninstaller de-elevated instead of refusing it.

**Custom Clean's hand-over (#19):** a `File { path, size, truncate }` target becomes `Remove`
(or `Truncate` when `truncate`), with its declared root as `root`; a `Folder` target
`RemoveEmptyFolder` (in the plan's order, deepest first), the files of one database as one set
(see "A database goes through the change engine" below); a `RegistryValue` `DeleteValue`; a
`RegistryKey` `DeleteKey` (keys named in their hive, never through `HKCR`). The person's
exclusions go to `preview_excluding`.

The app's own files:

| File | What it holds |
|---|---|
| `main.rs` | the program: calls `lib.rs`'s `main`, nothing else |
| `lib.rs` | start: the command line picks the role (the app, `--measure`, `--dump-icons`, the `--crash-monitor`); the app's options (`--section`, `--theme`, `MCL_POS`, `MCL_THEME`, and in debug builds `MCL_ZOOM` for high-DPI shots), fonts, window, icon |
| `startup.rs` | the folders' access rule, the link check and the hold, the log's start (its first lines: version, Windows, elevation, the data folder; the temporary folder when there is none) and its end |
| `instance.rs` | one running copy: a second launch's hand-over, and the commands the window takes at each frame |
| `nowindow.rs` | the window that can't be made: how it ended, the message's words, and the wait while it is open (the box itself is `win32/message.rs`) |
| `crash.rs` | crash reports, the app's side: starting the monitor, the panic hook, the freeze watchdog, the crash tests, and the monitor's own role |
| `crashui.rs` | the crash report window: the report to offer, the new issue's address, the window itself |
| `app.rs` | the main window: header, sidebar, the selected section, bottom bar; picks the theme each frame (the user's choice or Windows' app mode) |
| `nav.rs` | the sections and their sub-pages, with their ids and labels |
| `abilities.rs` | six acts that change a PC (cleaning, fixing the registry, switching startup entries, uninstalling, removing Store apps, deleting for good), a constant for each: whether the app does it for people, all `false` today; the pages check them at build time. One more, `SETS_PROVEN`, says whether files that belong together may go |
| `metrics.rs` | every measured size and position of the window's frame |
| `fit.rs` | a small screen: the window put inside its free space, and how much smaller the pages are drawn where they wouldn't fit |
| `prefs.rs` | the settings kept between runs: opens mcl-settings' store, only in the copy that holds the single instance's lock; hands over what the person changed at each frame (never what the command line asked for); says what is wrong with the file or a save in the notice bar; saves at the end, before the lock goes (the closing window waits 5 s at most and a save that fails then is tried once more; what isn't done is waited for up to 8 s more once the window is gone, and the log says when the change is lost), and when Windows ends the session (a second at most at its question, three at the end itself). A start doesn't reopen a section whose pages ask devices (`Section::asks_devices` in `nav.rs`: System Info), nor any after a crash or a freeze |
| `notice.rs` | the bar above the page for what the person has to know about Mister Cleaner's own data ([docs/spec/notice-bar.md](spec/notice-bar.md)); debug and `dev` builds read `MCL_SETTINGS_BAR` for screenshots |
| `theme.rs` | every colour, one table per theme: light (the measured colours of the reference screens) and our own dark palette |
| `pages/` | one file per section (`custom.rs`, `registry.rs`, `sysinfo.rs`, ...) |
| `list/` | the one list behind every list, tree and table (#112, behaviour from Mister Download Manager's): `mod.rs` the rows, their scrolling, the keys, the focus and the wheel; `selection.rs` the selection, kept by id; `scrollbar.rs` the classic scroll bar; `menu.rs` the context menu; `header.rs` the column headers, which sort (#111); `sort.rs` the sort itself, each key worked out once per sort; `access.rs` the list and its rows for screen readers (AccessKit); `dev.rs` switches that show a state in a screenshot. A page gives it the rows in order and paints each row in its own layout |
| `caught.rs` | panics Mister Cleaner catches itself (a background task's): marked so the crash reports log them and report nothing |
| `cleaning/` | Custom Clean's adapter to `mcl-cleaners` (the page never sees where an item comes from): `catalog.rs` the two lists' rows, `icons.rs` what each row's program or Windows item is, for its own icon (a test profile's rows use only the profile's files), `account.rs` the folders, registry and Windows version Detect and Analyze look at, `task.rs` detection and Analyze on threads of their own (progress, cancel), `state.rs` the page's ticks and Analyze's run |
| `navlist.rs` | what the window's two lists of places, the sections (`app.rs`) and a section's pages (`pages/mod.rs`), have in common for screen readers and the keys (#130): each place's name, state and number, and the focus mark |
| `facts.rs` | the one view of System Info's pages: foldable sections (some start folded, each remembered by its key), chips, tables (across the card in a frame, a dim dash with its reason on hover for a missing fact), each listed item's own icon (through `appicons.rs`, from the key `pages/sysinfo.rs` turns into what the icon layer needs), share bars, small graphs of the last minute, hover explanations, copy buttons, the selection, Ctrl+A and Ctrl+C, the context menu; `facts/sorting.rs` its tables' sort (#111): each table's state, by its page and section, on the shared list's headers and sort; `facts/stops.rs` the places the keys stop at (a heading, a fact, a table's row, and the chips and cells in them), each known by what it is and not by where it is; `facts/keys.rs` the keys that go through them (one stop for Tab; arrows, Enter, Ctrl+C, the menu), with or without a screen reader; `facts/access.rs` the page for screen readers (#130), made only while one listens: headings, facts, tables with their rows and cells, in words of `mcl-sysinfo`'s `speak.rs`, the focused one keeping its words while the values change, and announced when asked for again. The page is drawn, selected and copied as `mcl-sysinfo`'s `order.rs` puts its rows |
| `text.rs` | text drawn by GDI (ClearType) and shown 1:1, until the egui fork can (#2) |
| `bottom_bar.rs` | the bottom bar: the version, and the "Check for updates" link, which runs mcl-update's check on a thread of its own and says in the bar how it goes; debug and `dev` builds read `MCL_UPDATE_FEED`, `_WEB` and `_RAW`, and `MCL_UPDATE_BAR` for screenshots of its states |
| `widgets.rs`, `icons.rs` | pixel-exact rectangles, small controls; the icons: masters in `assets/icons/ui/` (built by `tools/icon/build_ui_icons.py`; the fallback icons by kind of program in `kinds/` drawn by `tools/icon/draw_kind_icons.py`), resampled to the screen's exact pixel size and cached per display scale |
| `appicons.rs` | the own icons of what MCL lists (#87): where each item's icon comes from (`Source`: a file and index, the shell, a stock icon, a device or its class, a packaged app's logo, a browser extension's icon from its profile's own folder, our own drawing by kind), the resolver that orders an item's sources (what was found for it: its program, its `DetectFile`; then what names it elsewhere: its Uninstall entry's `DisplayIcon`, App Paths, install folder; then a Windows item's stock icon, then ours; local paths only, never a network or device path; a file read from a package's or an extension's folder is opened first and checked where it really is, on the handle it is read from), a loader thread that resolves items and reads icons off the window's thread, holding the window's loader only weakly, and caches by item and by source and size in physical pixels (bounded), drawn one texel per pixel; `GENERIC_USES`, where a generic icon is still shown; `--dump-icons <folder>` (debug and `dev` builds) writes a fixed list's icons as PNG files |
| `win32.rs` | the only module with `unsafe` (crash test programs aside, see below): Windows calls (the icons of files, the shell's stock icons, devices and packaged apps, as pixels at the size asked, with what Windows 7 lacks looked up at run time; GDI text, registry reads, Windows' app mode, the title bar's theme (kept after Windows' settings change), the folders' access rule, links and folders kept from the user's unelevated programs, the data folder's hold, elevation, the running mark, the window coming forward, the session's end, the crash handler, the clipboard, links and folders opened by the desktop's shell, unelevated; System Info's readers, among them `LiveReader`, which `pages/sysinfo.rs` runs on a thread of its own about once a second while the page is on screen, and `OsWin`, `RamWin` and `BoardWin`, read once per visit on threads of their own (Windows Update's times on one more, with a limit of their own, so the other slow facts don't wait for them; a read past its limit is read anew on the next visit), `win32/storage.rs`'s `StorageWin`, asked with the live values while the Storage or the Summary page shows, on threads of its own: `LiveReader` asks no drive, and `win32/network.rs`'s `NetWin`, read once when the Network page opens and then with each live sample while that page is on screen (wlanapi.dll looked up at run time; from Windows 11 24H2 on it never makes the Wi-Fi calls that ask the user for the PC's location, and asks for the connection's quality instead, which needs no permission); WMI goes through its one helper, `wmi`, with COM started per thread, a time limit (its method calls too) and `Win32_Product` refused) |
| `registry/` | the Registry section's work behind its page (#20): the scan on a thread of its own (progress, cancel), the issues with their ticks, `place.rs` whether something is at a path (behind a link to another drive, or on a disk mounted on a folder, nobody can tell), `save.rs` the list as a text file, written on a thread of its own, `demo.rs` a made-up PC. A debug or `dev` build scans only that one unless `MCL_REGISTRY_REAL=1` says otherwise, for a test machine; `MCL_REGISTRY_DEMO` shows the page's states |
| `win32/leftovers.rs` | part of `win32.rs`'s module: what the Registry scan asks this PC, for reading only: keys and values as the change engine reads them (no link key is followed; `mcl-registry` asks for the account's classes by their real name), files as the Tools pages judge them, and whether the account's profile roams (userenv.dll's `GetProfileType`, looked up at run time) |
| `own_changes/door.rs` | the one door to the change engine with the person's own rights, for every act on the account's own (switching a startup entry and removing apps today; fixing the registry comes through it). Each act has its constant in `abilities.rs`, asked each time, and its own list of changes: one that isn't on it is neither shown, made nor undone. Never as administrator. One act at a time in a process, stopped and waited for as the app ends; the journal is where `own_places.rs` says. Beside the constant, debug and `dev` builds open an act in a test machine when its variable asks for it. Whether this is one says `win32.rs`'s `in_a_virtual_machine`, from the maker and the model in the firmware's own table: the registry's copy of them is empty on Windows 7 there |
| `own_changes.rs` | a session behind that door for a page without a thread of its own: one order after the other. Right before and right after each change it looks again at what the record belongs to; a switch that hit another entry is taken back at once, also one that Windows couldn't put on the disk; that one is told as open, never as made or as unchanged |
| `pages/tools/startup/switching.rs` | Startup's Enable, Disable and Undo: the questions, the orders to `own_changes.rs`, and what came of them. What a switch writes, and what an entry is at one moment, is in `tools/startup/switch.rs`, from the exact entry (`tools/startup/exact.rs`) |
| `win32/changes.rs` | part of `win32.rs`'s module, in a file of its own: `Win32System`, the change engine's Windows side (#18; see above), and its tests (`win32/changes/tests*`: on this PC in a test folder and key; `vm_*` in the test machines only) |
| `win32/apps.rs` | part of `win32.rs`'s module, in a file of its own: this account's Store apps (#30), from WinRT's `PackageManager`, only read. Its factory is looked up in combase.dll at run time, so that the app still starts on Windows 7, which has no WinRT: windows-rs's own constructors would import it. `apps/removal.rs` is the change engine's way to one app: read, removed for this account, or registered again from the files Windows keeps. Only administrators are told which files it keeps, so without rights an app is never said to come back from them. An app other packages add to (optional packages) or run on, or of which that can't be read, stays: what becomes of them isn't known. `apps/linux.rs` tells which apps are Linux systems (WSL), by Windows' notes of them (`HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`) and by a disk in the app's own data; they stay, as every file in them would go too |
| `win32/first.rs` | part of `win32.rs`'s module, in a file of its own: the first step of every start, where Windows' libraries are taken from, and its tests |
| `win32/own.rs` | part of `win32.rs`'s module, in a file of its own: the one way the app starts its own helpers (#124), and its tests |
| `own_places.rs` | this copy's own places and the fixed ones every copy shares, one list for Analyze and the change engine (#19) |
| `win32/admin_home.rs` | part of `win32.rs`'s module, in a file of its own: the administrators' folder (#177), and its tests |

Outside `win32.rs` (with the files in `win32/`, parts of its module) the workspace denies `unsafe` (`unsafe_code = "deny"`). The one exception
is a test program that has to crash or attach on purpose, such as `crates/crash/examples/crashy.rs`
(the crash monitor's end-to-end test): it may use `unsafe` in the functions that do it, each
marked `#[allow(unsafe_code)]` with a comment saying why.

The window is laid out by measured pixel positions, not by egui's flowing layout, so it can match
its reference screens exactly (see [spec/](spec/README.md)). Text is drawn by Windows' GDI, which
is what makes the exact pixels possible; System Info's pages, which follow our own design, use
egui's text so every character can be selected (`facts.rs`). Nothing in the app changes the system yet: every page
shows placeholder or read-only content. The Debloat section's pages, and what goes on
which, are in [debloat.md](debloat.md). Its Apps page (`pages/debloat.rs`) reads the list once per
visit on a thread of its own (`pages/debloat/read.rs`, through System Info's `Once`), then measures
each app's folder on another, two minutes at most in all; an app not measured by then has no size.

Removing apps from that page (not open in a version people get, [debloat.md](debloat.md)) has five
parts in `pages/debloat/`: `removing.rs` keeps the step it is at and the ticks, `question.rs` and
`removed.rs` are the question and the list of results, `words.rs` has the sentences, and `work.rs`
speaks to the change engine. Each order opens the engine on the person's own journal, on a thread of
its own, and closes it again; `closed` is asked by the page and again before the engine is opened.
One page at a time has the engine (`own_changes/door.rs`). While another one has it, `removing.rs`
keeps the order and looks every half second whether the place is free: a look at the journal and the
question wait as long as it takes, a removal and "Put back" ten seconds at most. After an error in a
removal the place is kept until the journal was read again, so that no other page comes in between.

## Custom Clean's definitions and Analyze (`crates/cleaners`)

The items come from three open sources, each kept unchanged in `crates/cleaners/data/` with its
licence beside it, at the commit `sources.rs` and ATTRIBUTION.md name: BleachBit's own cleaners
and its community cleaners (CleanerML, XML) and Winapp2.ini. Only Windows definitions are
vendored, and only their Windows actions are read. Each source is read into one model (`Item`):
the application, the item, its file rules (a folder pattern, name masks, recursion, which
folders go once empty), its registry keys and values, the Windows versions, whether it starts
ticked, how its application is detected, and its source. Edits inside a file (a browser's
history database, a JSON setting) are named, not measured: each needs its own handler later.
Each item has a kind (`kinds.rs`, #149), sorted by reading what it deletes, in
`crates/cleaners/kinds/*.txt`, beside the vendored files:

| Kind | What it is | What Custom Clean does |
|---|---|---|
| safe | a cache, a log or a temporary file: it comes back by itself | offers it; the page may tick it by default. A line can add what is good to know (`Item::note`), and keep Analyze to files left alone for a day (`Item::min_age`, Windows' temporary files: one opened from a mail can be the only copy of what was typed in it) |
| loses something | history, sign-ins, sessions, settings, unfinished downloads | offers it, never ticked by default; its sentence says what goes (`Item::loses`), and Run Cleaner has to ask first |
| not offered | what the person made (saved games, recordings, replays, exports, projects, notes, playlists, bookmarks), whatever a sentence could say about losing it; a way back to it (bookmark backups, file history, unsaved documents); a security program's quarantine or backup | `Definitions::items` leaves it out, so no row, id or saved setting reaches it; Analyze lists nothing for it either |

What nobody has sorted is never taken for safe. A CleanerML option isn't offered until it is
sorted. Most of Winapp2's 4,068 entries are unread (`tests/winapp2-unread.txt`, `Item::unread`):
such an entry is a loss with a general sentence, or not offered when

- it names a file in which Firefox, Thunderbird and the programs made from them keep saved
  passwords, or the keys and certificates that open those and encrypted mail (`kinds::KEYS`:
  `key4.db`, `logins.json`, `cert9.db` and their older names), or
- its name or a path in it has a word for a way back ("backup", "quarantine", "undo", an
  IntelliJ editor's `system\caches`, whose loss takes its local history along), or
- it deletes in the person's own folders (Documents, Pictures, Videos, Music, Desktop, Downloads,
  Saved Games) or everything a Store app keeps (its whole `LocalState`: alarms, drafts; its whole
  `LocalCache`: what a desktop program from the Store keeps in `AppData`), its name or a path in it
  has a word for conversations, mail, unfinished downloads or work not saved yet (open sessions,
  drafts, a database's `-wal` file), or it deletes the logs of a program for conversations or mail.

**One rule of an entry can be left out**, when only that rule reaches something the person made: a
line `without FileKey2=...` below the entry's own in `kinds/winapp2.txt`, the vendored line word for
word. `kinds::sort` alone acts on it, when the definitions load, so the page, Analyze and Run Cleaner
all get the entry already without it. The rule becomes an exclusion of the entry: another rule that
reaches the same files, a folder removed whole above them and a registry key around a value all
leave them alone, and a folder that holds something excluded isn't listed. If the line isn't in the
entry any more, by number and text, the entry counts as unread and isn't offered. Its sentence ends
with what stays.

Where the line left out is a Store app's `TempState` (a program that records, scans or edits), the
same is done by itself for the app's ordinary temporary folder, `AC\Temp`: the entries empty all of
`AC`, and no source says which of the two an app keeps unsaved work in.

What one entry leaves out, no other offered item may list either: a test puts every such file, key
and value on a made-up account and analyzes all offered items at once. A rule that would take only
a part of a database, whose rest stays, is left out as well.

**The logs of a registry hive need no line.** `*.log*` means logs, and also takes
`settings.dat.LOG1`, the newest changes of a Store app's settings. `sort` gives every item, read or
not, whose rule's names take such files (`kinds::HIVE_LOGS`) and not the hive itself, an exclusion
of them in that rule's folder. A rule that takes the whole folder is left as it is: the hive's set
(below) decides there.

`unread` goes with the item into the page's rows (`catalog::Row`): Run Cleaner has to refuse it.

`Item::close_first` names the programs BleachBit's files say to close first (`<running>`), for Run
Cleaner to warn with. Winapp2 names none, and a name proves nothing about a file: whether a database
is in use is found out by opening it, as below.

Three things the items can't say, which Run Cleaner (#19) has to look at itself: which files are
one database, whether its program has it open, and whether a folder is empty. Databases are decided
on first, each as a whole; then come the other files, one by one; then the folders. "Listed" below
means: a rule of an item ticked in this run names the file, and no exclude, age limit or refusal
keeps it. What Analyze found only says where to look: each folder is read again for the preview.

**A database goes through the change engine like everything else, as one set.** Nothing is deleted
when an item is cleaned: each file is a `Remove`, moved to the holding area, and gone for good only
at the purge. The changes of one database carry the same set, which the engine doesn't know yet
and gets with Run Cleaner:

1. **All or none.** The set is never split over two chunks: its intents are written and flushed
   together before its first file moves. A chunk is at most 256 changes, and a LevelDB folder can
   hold more files than that: a set that doesn't fit in what is left of a chunk starts a new one,
   and one of more than 256 changes is a chunk of its own, as large as the set. Each intent in the
   journal has the set's id, so that a later start, an undo and a purge know what belongs together
   without looking at names. The system then does the whole set in one call: it opens
   every file **for itself alone** (`DELETE` and read rights, no sharing, a link never followed),
   checks each against its file id, and only when all are open moves them, one after the other,
   each by the handle it holds. **Any** failure to open one, whatever the error (in use, access
   denied, a bad path), means leave the set: nothing moved, all of it skipped, the batch goes on
   with the next change. An open that shares, as the engine's single moves use, isn't enough here:
   a program may let others delete a file it has open (`FILE_SHARE_DELETE`), and it would go from
   under it.
2. **One that can't be moved** after others were: those are moved back at once, the last one
   first, each with its own `undo_intent` and `undone` record, and the set counts as skipped. This
   is the one case where the engine undoes by itself: half a database is a state nobody chose. If
   one can't be moved back either, the batch halts, the set is partly undone, and its held files
   stay for the person's undo.
3. **After a crash**, opening the engine finds which files of the set moved. All: applied. None:
   not applied. Some: the moved ones go back, as in 2, but only when **every** place is free, looked
   at for all of them before the first goes back, by the same test as an undo (4). A program may have
   started before Mister Cleaner did and made a new database, and SQLite may have deleted a `-wal`
   left without its database. If a place is taken, nothing moves: the set is partly undone, its
   files stay held, and the person is told which file is in the way.
4. **Undo** takes the whole set, also when one change of it was asked for, the last moved first, so
   that the file its program looks for comes back last (LevelDB's `LOCK` is the exception, below).
   All the places must be free, and no other file with one of that database's names (below) may be
   there, also one the set never had: an old `a.db` beside a new `a.db-wal` would be read together
   with changes that aren't its own. When the program has made a new database there since, or only
   a part of one, nothing is moved back, `force` or not, and the person is told what is in the way.
   What the set itself left in place, after a crash or a move back that failed, isn't in the way:
   the journal has its file id.
5. **A purge** takes the whole set or none of it, and nothing of it before all its changes are
   settled.
6. **A file that came since the preview.** The set also says which names belong to it (below). One
   that is there right before the move and isn't in the set (a `-wal` made meanwhile) means the
   database changed: the set is skipped.
7. **A read-only file.** Checked for the preview, before anything goes: a set with a read-only file
   in it is left and reported. A move wouldn't mind the attribute, but somebody set it to keep the
   file as it is.

**The holding area on another drive.** A move is a rename, and only one volume has the holding area
today. A set on another volume is refused whole in the preview, as any file there is, and the page
says that it is on another drive: never copied over and then deleted, since a copy cut short is
neither here nor there. With a holding folder on each volume (planned) nothing in the steps above
changes. A set can't lie on two volumes: its files are
in one folder, or in folders side by side, and no link is followed.

**A full drive.** A rename copies nothing, so a set needs no room for its size. The journal does
need room, on the engine's own drive: when the intents can't be written, what was written of them is
taken off again, nothing has moved, and the batch stops with "the drive is full" (`EngineError::Full`
when none of it was begun). An undo (which frees no room: its files go back as they came), a deletion for good and the start after a
crash need lines too, and the drive may be full by then. The journal keeps room for them beforehand
(`journal.spare`): 1 MB, and 256 bytes for each change that can still be undone, 13.8 MB for the 50,000
files that can be held at most. A clean whose undo doesn't fit in there is refused before it starts
(`EngineError::Full`). When Windows says that the drive is full, the lines get of it what they need, and no
more; it is filled up again at every start and after every batch, undo and deletion, as far as there is room.
It is filled with bytes that can't be packed, so it takes its place in a compressed folder too. A clean never
uses it for what it is about to do. What it doesn't cover: the content of an emptied log, which is copied
back, and what is written back into the registry, need room of their own; without it they fail, are said to
have failed, and can be tried again. When a rename fails because the holding folder can't grow,
2 applies: going back needs next to no room. When an outcome
can't be written after its move, the engine stops, and 3 settles the set at the next start; the error then
has the batch's report with it (`EngineError::NotWritten`), and says that something was made. The
page must not promise free space for what is only held: it comes with the purge.

**Which files are a set** is told by `mcl_cleaners::sets::group`, which only reads. It gets the files
that all ticked items list, and what has to stay (excluded, too recent, Mister Cleaner's own), and
gives back sets, single files, and files that stay with the reason. A file's first bytes decide, not
its name alone: `SQLite format 3` and a zero byte, `regf`, or `0x89abcdef` at byte 4 (ESE). It
opens every file that is long enough to start like a database, and never one that is only in the cloud.
A file that has a side file's name beside it and doesn't start like a database may still be one
(encrypted, or empty): if all of them are listed they go together, else all stay. Where the main
file can't be read or is only in the cloud, all stay, and so does a file by itself that can't be
read.

**Not while the browser is open.** A browser opens some databases only when a website needs them, so
that nobody has a file open proves nothing. A set inside a browser's profile names the profile's
lock file, and stays while it is held or can't be judged: Firefox's `parent.lock`, which stays on
disk and can't be opened while Firefox runs, and Chromium's `lockfile`, there only while it runs. It
has to be looked at again right before the move. The lock files themselves stay where they are
recognised. One that isn't (its folder has no `Local State`, and its only profile isn't named `Default`)
is held while the browser runs, and only a leftover after. A `lockfile` counts only where a Chromium browser keeps its profiles: a folder named `User Data`, or one with a
`Local State`, or with a profile's `Preferences` in it, in its `Default`, or on the way to the file.
Another program's `lockfile` in a folder above says nothing.

Where a lock file can't tell, the set stays:

- A program built on Chromium may never make a `lockfile`. That none is there means closed only in a
  folder named `User Data`, where Chrome's own code makes one; elsewhere (a folder with a `Local
  State`, or a profile with `Preferences` and nothing known above it) it says nothing.
- Firefox's folder under `Local` has no lock file: the one of the same profile under `Roaming`
  counts. Everything below a folder named `Profiles`, caches too, stays when neither place has a
  `parent.lock` (a `Local` folder that was moved, for example).
  A folder there that holds `AppData` or `NTUSER.DAT` is an account's own (`D:\Profiles\<name>`), not
  a browser's profile, and doesn't count.
- IndexedDB, `Service Worker`, `File System` and a website's folder in Firefox are only a browser's:
  they stay when there is no lock file at all.
- Firefox's `Profile Groups` lies beside `Profiles` and belongs to all of them: it names every
  profile's `parent.lock`, and stays when there is none. `profiles.ini` can name profiles elsewhere:
  theirs count too. It stays when one of those has no `parent.lock`, is a network path
  (`\\server\...`) or has a `..`, or when `profiles.ini` can't be read or understood.

**The other files of a browser** need no other file, but they need the browser closed. In a cache
one file tells where the others are (Chromium's `index` and `data_*` for its `f_*`, the `index` of
`Code Cache` and of Firefox's `cache2`), and a cache that nobody has open now may be opened a moment
later: of the same caches, Chrome held some that Edge didn't when both were looked at (#19). So each
of them is a set of one file (`Kind::BrowserFile`) with the browser's lock files, stays while one is
held or can't be judged, and is looked at again before its move. It goes when the browser is closed,
whatever becomes of the others. This takes every file in a browser's profile, not a list of cache
folders, which would age. `group` looks only at the locks of such a file: whether it is a link,
read-only or excluded is checked by the engine, as for any single file, right before the move.

A cache with no lock file that can tell (Opera's, which lies apart from its profile, or an Electron
program's) asks its own `index`, when it is built of blocks (`index` with `data_0` beside it): a program
holds it while it uses the cache. A cache with one file for each entry holds nothing. There such a
program's files go, as those of any other program do.

**What came later.** Right before the move the set's folders (`Set::folders`) are searched again for
files that the set knows (`Set::claims`) and that weren't there at the first look. One of them keeps
the set. For SQLite these are `-wal`, `-shm`, `-journal`, `-mj*` and a folder `1.files` beside
`1.sqlite`, for a hive its logs, for LevelDB another of its files, for IndexedDB, `Service Worker` and a
website's folder in Firefox any file in them, the `.blob` folder's too. A `.log` beside a database that
is no hive is another program's and keeps nothing.

**What has become a database** (planned, with the engine's side of Run Cleaner). A single file, or a
browser's file that is no database, may have changed since it was sorted. So right before its move its first bytes are read once more, from the file that is about
to move (`starts_like_a_database`). If they are a database's, or can't be read, the file stays.

**The plan** (the app's `cleaning/plan.rs`) turns what Analyze listed for the ticked items into the
engine's changes, and changes nothing itself. In this order: files, item by item and a set's next to
each other; folders, the deepest first; registry values; keys. A change's number is its place. A set is
handed over with its first and last number, its lock files, and where and how to look for what came
later. The rest is decided there:

- An item's own exclusions count for its own files; the person's count for all. A file nobody listed
  that belongs to a listed database is asked about the exclusions and the age limit of the items that
  take something in its folder, and whether it is Mister Cleaner's own.
- What an item of an open program lists stays, also when another ticked item lists it.
- An item nobody has read, or whose exclusions can't be placed, takes nothing, and the plan says so.
- A folder or key that holds something known to stay stays. A value or key inside a key that goes
  isn't told again: the engine would refuse the second change to the same place.
- A list that Analyze didn't finish gives a plan that says so (`cut_short`); a cancelled one gives none.
- A plan has at most 50,000 files and folders, fewer when the engine has less room. A database that
  doesn't fit waits whole, and the plan counts what waits for the page.
- **Databases stay for now** (`SETS_PROVEN` in the app's `abilities.rs`, the one switch), and with
  them every file named like a part of one: `-wal`, `-journal`, `-shm`, a LevelDB log or table, a hive's
  logs, also where an item lists it by itself or its database isn't there. Each says that reason and no
  other: closing its browser changes nothing yet. So every file that is long enough is opened to read
  how it starts, whatever its size. Undo, a crash or a file in
  use could still part a database from its newest changes. The switch is turned on in the change that
  makes the engine keep a set whole in all four cases: moved whole or not, in use, a crash, undo.
- Before anything is looked at, `mcl_cleaners::reach` tells from an item's definitions how much of
  its job a clean does meanwhile: nothing (all it names is in databases, or an edit inside a file), only
  files beside its main job, all but some databases, or all. The first two can't be ticked and say why.
  The main job of each item of the page that names a database is marked there; a test fails without a mark.
- An item's age limit goes with each of its changes, as a moment (`Step::older_than`): a file made,
  written, or changed in any way after it stays. The file system's own time counts too, as a file that
  is moved keeps its other dates. In the temporary folder so does that of the topmost folder below the
  item's own: what is in a folder that was moved there today is as old as before, and stays.
  It is asked when the plan is made, once more after the plan has noted how a database's files are,
  and has to be asked by the engine of what its preview saw and of the file it holds open for the move.
- What is gone since Analyze, or is behind a link now, says so (`Why::Gone`).
- The page's numbers of what goes come from the engine's preview, not from the plan: it can still refuse
  a file.
- Two names in a folder that differ only in large and small letters: nothing in that folder goes.
- Where a folder or a link has taken a file's place before the plan is made, nothing goes. The engine
  still has to refuse a folder where the plan has a file.
- What Windows moves, replaces or deletes at its next start (`PendingFileRenameOperations` and its
  second list, only read) stays: in the temporary folder with everything in the same folder there. When
  the lists can't be read or understood, all of the temporary folder stays.
- The plan has the person's own places only: files by the nearest folder that a variable names, the
  registry by its hive. Windows' own, those that all accounts share and those that can't be told are
  listed with the reason, are in no count of what goes and take no room.
- Two items can list the same file. It counts for the first, and the plan names every ticked item that
  would take it (`CleanPlan::takers`), so that what is lost is told for each.
- A database in a folder that is kept in the cloud stays whole, and so does an empty folder there. Of
  each file by itself the engine asks it; before it runs a plan, a file of a set that it refuses has
  to keep the whole set.
- Mister Cleaner's own places, those of other copies it met too, go to the engine, which refuses them
  again right before each change (`CleanPlan::protected`).

**The last look at a set** (the app's `cleaning/hold.rs`), right before its first file moves. Its lock
files are opened so that no other program can open them, and held until the last file has moved; one
that isn't there isn't made. Then all its files are opened the same way, held together, and compared
with what the plan saw. Then the lock files that weren't there are looked for once more, and its folders
for files that came since. A program that has one file open keeps all of them, also one that shares it
and has only locked some of its bytes; so does a browser that was started meanwhile, a file that came
later, and anything that can't be read. The files are let go at the end, as the engine opens each alone
again; until the engine moves them by the handles they were held by, another program can open one in
between, and the engine then finds it in use.

**A SQLite database** starts with `SQLite format 3` and a zero byte. It may have side files beside
it, which have its name and
`-journal`, `-wal`, `-shm` or `-mj` and more after it (`a.db-mj5C2E1A90F`). A journal holds what to
put back after a crash in the middle of a write, a `-wal` the newest changes, which aren't in the
database yet, a `-shm` is an index of the `-wal`, and an `-mj` file ties together the journals of
databases written in one go. A database without side files is a set of one: its browser's lock file
counts for it too. A `1.sqlite` with a folder `1.files` beside it (Firefox's IndexedDB, its large
values) stays, unless the whole website's folder goes (below).

1. The database is listed: it and every side file there is, listed or not, are the set, in this
   order: the database, `-journal`, `-wal`, `-shm`, `-mj*`. The preview counts them all with their
   database. An exclude, the age limit or a refusal that keeps one side file keeps the set.
2. An `-mj*` file that isn't empty keeps the set: a crash left it, and other databases, in other
   folders maybe, need it to put themselves right.
3. Only side files are listed and the database is there: all stay, empty ones too. An empty one frees
   nothing, and a running program may be about to use it.
4. The database is already gone: its side files hold changes to nothing. Each listed one goes like
   any other file, opened as in the set's step 1; one that isn't listed stays, and so does an `-mj*`
   that isn't empty. "Gone" is only the answer "not found" for the database's **own name**, opened
   without following a link: a link whose target is missing is there, and any other error means it
   may be there, so the side files stay.

**A LevelDB database** is a folder with a file named `CURRENT` or one named `MANIFEST-*`. Its files
are `*.ldb`, `*.sst`, `*.dbtmp`, `*.log` with only digits before the ending (`000003.log`),
`CURRENT`, `LOCK` and `MANIFEST-*`. They all go or all stay. A numbered log isn't a log: it holds
the newest changes, as a `-wal` does. `LOG` and `LOG.old` are real logs and go like other files.

1. If one of its files isn't listed, all of them stay, the listed ones too. The rules of every
   ticked item count together: the caches of a Chromium browser name `*.ldb`, `CURRENT`, `LOCK` and
   `MANIFEST-*` in each folder of `User Data`, its telemetry names `*.log` there, so one of the two
   alone takes no database.
2. `LOCK` is opened first, without sharing, and held until the whole set has moved, so no program
   can start on the database meanwhile. That it exists says nothing: it stays on disk after the
   program closed. Any failure to open it leaves the set.
3. Without a `LOCK` (a copied folder, or half a database) the set stays: nothing would keep a
   program out.
4. The order: `CURRENT` first, then the numbered logs, then `MANIFEST-*`, the tables and the rest,
   `LOCK` last. Without `CURRENT` the program starts a new database, and it would read numbered
   logs left from the old one into it: if the PC stops halfway and the program starts before
   Mister Cleaner, as little as possible is there to be mixed up.
   Going back (an undo, a crash, a move that failed) is this order backwards: `LOCK` comes back
   first and is held, without sharing, until `CURRENT` is back, so no program can start on half a
   database. A `LOCK` that can't be held leaves everything where it is.
5. No `CURRENT` and no `MANIFEST-*`: there is no database (any more). `*.ldb`, `LOCK` and numbered
   logs go like other files.

**Folders that are one set with everything in them.** One file not listed, excluded or read-only, or
a link inside, keeps them all:

- `<site>.indexeddb.leveldb` and `<site>.indexeddb.blob` beside it, Chromium's IndexedDB of one
  website: the second holds the large values that the first names.
- The folder with a `.metadata-v2` in Firefox's `storage`, or any folder in the `default`,
  `permanent`, `temporary` or `private` of a profile's `storage`: all that it keeps for one website.
- `Service Worker` anywhere (Qt's browser part has no `Local State`), and `File System` below a
  `Local State` or in `User Data`. How their parts depend on each other isn't documented: this is
  caution.

**An ESE database** (Windows' own kind, `WebCacheV01.dat`) and its logs, checkpoint and flush map
stay: only one that was closed cleanly may be moved, and one row of logs can belong to several
databases. A folder is known to hold one by a `.jrs`, `.jtx`, `.jcp` or `.jfm` file, or by a `.chk`
with a `.log` of the same name.

**A registry hive** is a file that starts with the four letters `regf`, whatever its name:
`settings.dat`, `NTUSER.DAT`, `Amcache.hve` or Visual Studio's `privateregistry.bin`, but not a
program's own `foo.dat`. Beside it are files that have its name and more after it: `.LOG`, `.LOG1`
and `.LOG2`, and `{<id>}.TM.blf` and `{<id>}.TMContainer<number>.regtrans-ms`. The `.LOG*` files
hold changes that aren't in the hive yet, as a `-wal` does; the others hold its open transactions.
Where such files are beside a file that can't be read, it counts as a hive, and the set stays. A hive
with none of them is a set of one, whatever its size.

1. The hive is listed: it and every file of its own beside it, listed or not, are the set. The hive
   goes first, then the others: left without a hive, they hold changes to nothing. Going back is
   this order backwards, the hive last, so it is never loaded without its changes. An exclude, the
   age limit or a refusal that keeps one of them keeps the set.
2. Only the others are listed and the hive is there: they all stay, empty or not.
3. The hive is gone, by the answer "not found" for its own name as in 4 for SQLite: each listed one
   goes like any other file.
4. The hive is opened first, without sharing, and held until it moves. Windows holds a loaded hive
   open, so that fails while its account or app uses it, and leaves the set.

What has to come out, each a test with files made for it ("held" is opened by the test without
sharing, "denied" can't be opened for another reason; "gone" is moved to the holding area, and
every case with "gone" is undone in the test, after which all is as before):

| Before | Listed | After |
|---|---|---|
| `a.db`, `a.db-wal` | `a.db` | both gone |
| `a.db`, `a.db-wal`, `a.db-shm` | all, `a.db` held | all there |
| `a.db`, `a.db-wal` | both, `a.db` denied | both there |
| `a.db`, `a.db-wal` | both, `a.db-wal` held | both there |
| `a.db`, `a.db-wal` | both, `a.db-wal` read-only | both there |
| `a.db`, `a.db-wal` | both, the second move fails | both there, the set skipped |
| `a.db`, `a.db-wal` | both, the second move fails and the way back too | the batch halts, partly undone |
| `a.db`, `a.db-wal` | both, a crash after the first move | both there after the next start |
| `a.db`, `a.db-wal` | both, a crash after the first move, then a new `a.db` made | the new `a.db` and the `a.db-wal` there, the old `a.db` still held, partly undone |
| `a.db`, and `a.db-wal` made after the preview | `a.db` | both there |
| `a.db`, `a.db-wal` | `a.db`, `a.db-wal` excluded | both there |
| `a.db`, `a.db-wal` on another volume | both | both there, refused in the preview |
| `a.db`, `a.db-wal` | both, the journal can't be written | both there |
| `a.db`, `a.db-journal` with something in it | `*-journal` | both there |
| `a.db`, `a.db-journal` of 0 bytes | `*-journal` | both there |
| `a.db`, `a.db-wal` with something in it, `a.db-shm` | `*-shm` | all there |
| `a.db`, `a.db-shm` | `*-shm` | both there |
| `a.db`, `a.db-mj5C2E1A90F` of 0 bytes | `a.db` | both gone |
| `a.db`, `a.db-mj5C2E1A90F` with something in it | `a.db` | both there |
| `a.db-journal` with something in it, no `a.db` | `*-journal` | gone |
| `a.db-journal`, `a.db` a link to a missing file | `*-journal` | both there |
| `a.db-wal`, no `a.db` | `a.db` | `a.db-wal` there |
| the set gone, then a new `a.db` made | undo | the new `a.db` there, the set still held |
| `a.db` alone gone, then an `a.db-wal` made | undo | the new `a.db-wal` there, `a.db` still held |
| LevelDB folder, `LOCK` not held | all its files | all gone |
| LevelDB folder | all but `000003.log` | all there |
| LevelDB folder | `*.log` | all there |
| LevelDB folder, `LOCK` held | all its files | all there |
| LevelDB folder, `000005.ldb` held | all its files | all there |
| LevelDB folder without `LOCK` | all its files | all there |
| LevelDB folder of 300 files | all its files | all gone, one chunk, one set id |
| LevelDB folder of 300 files | all its files, a crash after the 260th move | all there after the next start |
| LevelDB folder gone, then a new `000001.log` made | undo | only the new one there, the set still held |
| LevelDB folder gone | undo, stopped before `CURRENT` is back | `LOCK` there and held till then |
| `000003.log` in a folder with no `CURRENT` or `MANIFEST-*` | `*.log` | gone |
| `settings.dat`, `settings.dat.LOG1`, its `.TM.blf` and `.regtrans-ms` | the whole folder | all gone |
| `settings.dat`, `settings.dat.LOG1` | the whole folder, `settings.dat` held | both there |
| `settings.dat`, `settings.dat.LOG1` | `settings.dat` | both gone |
| `settings.dat`, `settings.dat.LOG1` of 0 bytes, `app.log1` | `*.log*` | only `app.log1` gone |
| `settings.dat.LOG1`, no `settings.dat` | `*.log*` | gone |
| `notes`, `notes-journal`, neither starts like a database | both | both gone |
| `notes`, `notes-journal`, neither starts like a database | either alone | both there |
| `a.db` encrypted or empty, `a.db-wal` | `a.db` | both there |
| `a.db` or `settings.dat` that can't be read, a side file | any | all there |
| `cookies.sqlite`, `parent.lock` held | `cookies.sqlite` | both there |
| `Cookies` below a `Local State`, no `lockfile`, not in `User Data` | `Cookies` | there |
| `index`, `data_0`, `f_000001` of a browser's cache, `lockfile` held | all three | all there |
| the same in a program without a lock file, `index` held | `f_000001` | all there |
| `cache2\index`, `cache2\entries\A1`, `parent.lock` under `Roaming` held | both | both there |
| `cache2\entries\A1` below `Profiles`, no `parent.lock` found | the file | there |
| `App\a.tmp`, another program's `lockfile` in a folder above, held | `a.tmp` | gone |
| Firefox's `Profile Groups\1.sqlite`, one profile's `parent.lock` held | the database | there |
| the same, `parent.lock` held in a profile that `profiles.ini` names elsewhere | the database | there |
| a database in Firefox's folder under `Local`, `parent.lock` under `Roaming` held | the database | there |
| `X.indexeddb.leveldb`, `X.indexeddb.blob` | one of the two folders | all there |
| a website's folder in Firefox | all but one file | all there |
| `WebCacheV01.dat`, `V01.log`, `V01.chk` | the whole folder | all there |
| `foo.dat` that doesn't start with `regf`, `foo.dat.log` | `foo.dat` | only `foo.dat` gone |
| `foo.dat` that doesn't start with `regf`, `foo.dat.log` | `*.log*` | only `foo.dat.log` gone |
| `foo.dat` denied, `foo.dat.LOG1` | the whole folder | both there |
| `privateregistry.bin` that starts with `regf`, its `.LOG1` | `*.log*` | both there |

**Folders.** `FolderPolicy::SubfoldersAndSelf` removes a folder only when it is empty, for every rule
and not only for one with file names (`FancyZones|*.log|REMOVESELF`: settings stay beside the logs).
It is checked at the moment of deleting, by a call that fails on a folder with something in it
(`RemoveDirectory`), never from the list Analyze made: a file can have been added or left since.

An entry names no process, so opening the file is the only test of "its program runs". It says so
only of a file the program holds open at that moment: one that opens and closes its database for
each write isn't seen.

`tests/kinds.rs` fails when a definition brings an option that is in neither list, or a list names
one that is gone. An item is sorted for what it deleted when it was read: `tests/kinds-read.txt`
keeps a fingerprint of each sorted item's rules (and of the rules left out, with the numbers of the
entry's rules), and an update that changes them fails the same
tests, by name, until the item is read again.

`page.rs` maps the Custom Clean page's own items onto the definitions; the ones with none need
Mister Cleaner's own code (Recycle Bin, clipboard, DNS cache and the others).

**The page** (the app's `cleaning/`): the Windows tab shows `page.rs`'s own items, the same on
every PC. The Applications tab shows the page's browser groups (Firefox, Chrome) when their
browser is found, then every Winapp2 entry whose application is found and which applies to this
Windows, one check box each under its heading (other browsers, then Applications, Internet,
Multimedia, Utilities, Windows, then the rest by name). An entry a page item already names, or
whose heading a page group covers (`APP_GROUPS`, `WINDOWS_TAB_HEADINGS`), isn't listed twice.
Winapp2 entries start unticked, as Winapp2 means them. Finding the applications runs on a
thread of its own, the first time the Applications tab opens or Analyze is clicked; Analyze
runs on another, sharing a `Progress` (items started, entries looked at, a cancel) the window
reads each frame, and its report sums each ticked row's files, bytes and registry entries (a
definition two rows name counts for the first), and what it had to leave out (unreadable
folders, links, Mister Cleaner's own folders, paths it couldn't use), shown beside the row so a
"0 bytes" isn't taken for empty. A panic inside either thread is caught and answered as a
failure, and a thread that ends without an answer counts as one too: the log says why, the page
says so in its own words, and the tab (or Analyze) tries again; nothing waits forever. Both
threads, like the icon loader's and System Info's, fail a call on a drive with no media in it
quietly (`win32::quiet_thread_errors`, for the calling thread only) instead of raising Windows'
"No Disk" box. Run Cleaner stays off until the change engine is wired to the system.

Each row that names a program or a Windows item shows its own icon (`icons.rs`, then
`appicons.rs`): a group heading's in the left column, an item's between its check box and its
name ([spec](spec/custom-clean.md)). The icons are Windows' own programs' and stock icons on
the Windows tab; on the Applications tab, the browsers' and each application's, from the file or folder its
detection found (`mcl_cleaners::detected_paths`) and, on this PC's own account, its App Paths and
Uninstall entries. A group of a kind (System, Utilities) keeps our drawing, and a part of a
program's group (Firefox's Cookies) shows none under its program's icon.

The page looks at the account Mister Cleaner runs as. Where its folders are is asked once
(`account_env`):

- the folders every account shares (Windows, Program Files, ProgramData, Public) and the account's
  profile come from the machine's own record of them, which only administrators can change;
- where the profile's own folders are (AppData, Temp, Documents, Music, Pictures, Videos) is the account's
  setting, so each is taken only when the place it is really at, links followed, is inside the
  profile. A temporary folder must also hold none of the others, nor the desktop or the downloads;
- a folder that isn't taken has no value in the map: the items that need it count it as skipped, and
  the results name it ("Not looked at: your Documents folder. ..."). A folder a person moved to
  another drive is left out this way too, until Mister Cleaner can tell that it is only theirs.

The map filled, `win32.rs`'s `LiveRegistry` answers the registry's questions (whether
a key or value is there, opened for reading values only, always in 64-bit Windows' native view,
the one the definitions mean). Another account's folders and its
`HKEY_USERS\<SID>` are for later. A development copy can look at a test profile instead
(`MCL_TEST_PROFILE=<folder>`, debug builds and the `dev` feature only): every variable then
names a folder inside it, the registry is the list in its `registry.txt`, and the Windows
version the one its `windows.txt` names (10.0 without it). Its other switches show the page's
states without a click: `MCL_CUSTOM_TAB=applications`, `MCL_CUSTOM_SCROLL=<row>`,
`MCL_CUSTOM_TICK=<row>,<row>` (what Space on those rows does), `MCL_ANALYZE=1`. The two that start
work (the tab and Analyze) refuse, and log why, unless `MCL_TEST_PROFILE` names
an existing folder: no switch reads the real profile.

**Ticks are remembered** (`crates/app/src/cleaning/ticks.rs`, #19), at the click, in the settings'
`custom_ticks`: an entry's id with a word, and only where the box differs from how it starts, so a
default changed later reaches everybody who never touched that box. A Winapp2 entry goes by its
definition's id, one of the page's own items by the fixed id in `crates/cleaners/src/page.rs`,
never by its label. Any program of the account can write that file, and an entry can change between
two versions, so a tick counts only for what it was given to:

| Saved | At the next start |
|---|---|
| nothing | the entry's default |
| `off` | not ticked |
| `on:` and a mark, and nobody has read the entry | not ticked |
| `on:` and a mark, and the entry is safe now | ticked, also when its rules changed |
| `on:` and a mark, and it loses something now | ticked while the mark is the same |
| `on:nothing`, given while the entry did nothing | ticked once it does something, when it is safe; not ticked when it loses something |
| anything, and the entry isn't built yet | not ticked, and it can't be; what is saved counts once it is built |
| anything else | not ticked, also where the default is ticked |

The mark (`crates/cleaners/src/mark.rs`, which describes its fixed form) is a short hash of what the
person agreed to: whether something is lost, the sentence the page says, and every rule and exclusion
of the definitions. A safe entry keeps its tick when they change: it deletes only what comes back by
itself, and an update of the definitions would otherwise untick harmless boxes for no reason a person could
see. An item of the page that does nothing yet has the mark `nothing`; `OWN_CODE` in `page.rs` ends
that on the day our own code does its job. Whether an item is built is asked in one place, `built` in
`page.rs`: it goes by the rules of its definitions, and by `OWN_CODE`. Files and registry entries can be
carried out; an edit inside a file can't yet (`Rule::not_built`). So an item is built by itself once a
definition of files does its job, one that is only such edits isn't, and one that is partly such edits
says which part is missing. The change that writes an edit takes its command out of `Rule::not_built`.

What isn't used stays in the file: another word, an id of a newer version, an application that
isn't on this PC. When the list itself can't be used, the bar above the page says so:

- **An earlier copy of the settings is in use** (the file is damaged or gone): it may have ticks the
  person has taken away since. Only what it has as unticked counts, and its ticks aren't saved again.
  A safe box unticked since that copy may be ticked again: it deletes only what comes back by itself.
- **More than 20,000 ids**: no list of ours. It isn't used and stays in the file; ticks set in that
  run aren't kept.
- **No list at all** (`null`, a text): only the ticks are lost, not the other settings.

A copy started as administrator never uses the person's ticks (`carry.rs`): they decide what is
cleaned. It has its own.

Variables (`%LocalAppData%`, `%ProgramFiles%` with its two values on 64-bit Windows) expand
through an environment map the caller fills for the account being cleaned, never from the
process's own environment: the app may run as administrator, maybe as another account.
Values from the map are always literal; only the definition's own text has wildcards.

Analyze lists what the selected items would clean (files and sizes, folders, registry values)
and changes nothing. It never follows a reparse point (junction, symbolic link, mount point),
never leaves the folders an item declares (it only goes down from them and refuses `.` and `..`,
and names ending in a dot or a space), never lists anything in or above Mister Cleaner's own folders
(below), and stops at its limits (entries looked at, targets, depth, time), saying
which. Every path it builds is the folder's real one (long names, never a short 8.3 name or a
`\\?\` form), and exclusions are made real the same way, so another spelling
can't slip past them. The registry is asked through a `RegistryView` the caller passes. A whole
key is never a target when one of the item's exclusions lies inside it, nor when it is too broad
(fewer than two names under its root, or a root Windows and other programs share); Analyze says
so instead.

**Mister Cleaner's own folders** (`mcl-cleaners`' `own.rs`, #48) are left out by the engine, not
by the definitions. `analyze` takes them as an argument of their own, `OwnFolders`, which can't be
made without the program's folder and has no default; a folder that isn't a full path, or that
passes through a link that can't be followed, refuses the whole analysis (`NotProtected`) rather than
leaving it unprotected, and the page shows which folder and why. The app hands over one list
(`own_places.rs`), which the change engine takes too as the paths it never touches, checked again
right before each file goes: the program's folder; the data folder, a portable copy's beside the
program, and the fixed places in the profile that an installed copy uses; the administrators'
folders (the earlier ones too); the change engine's folder for the person's own changes; the places
used when the data folder can't be written; and the folder of a log that had to go elsewhere. A place
that can't be told is an error, never a shorter list. When the names of the administrators' folders
can't be read, the whole `%ProgramData%` is on the list. A second copy's folder somewhere else, such
as a portable one's, isn't on it: nothing tells this copy where it is. Analyze knows such a
folder by the file `mistercleaner.portable` in it (`Copies`, #239) and leaves out what a copy brings and
saves there: that file, `mistercleaner.exe`, the whole `data` folder and the files of the zip. Other files
beside them are cleaned as anywhere, so neither a copy unpacked straight into Temp nor a false marker
keeps a whole folder. `Plan::own` names what was met, for the change engine. What makes the comparison hold:

- each own folder counts as it was given and by its real path. One that can't say its real path
  keeps its name under the real path of the nearest folder above it that can: it isn't there yet,
  this account may not open it (the administrators' folder), or its
  drive has no real paths to give (some RAM disks);
- a drive letter that stands for a folder of another drive (`subst`) is treated as a link;
- a folder or file whose name ends in a dot or a space (made through `\\?\`) is left out: Windows
  would open another one in its place;
- a hard link has nothing in its path to show it. Before the first file is listed, Analyze looks at
  the own folders' files for ones with more than one name. Normally there are none, and nothing more
  is asked; else each file about to be listed is compared by its identity (volume and file id),
  read by the app (`HardLinks`). When the own files can't all be read, or are more than 5,000
  entries, every file with several names is left out. The change engine's holding area isn't looked
  through and doesn't count: what is in it was the person's, and cleaning another name of a held
  file only moves that name;
- a registry value whose name or text names a place in an own folder is left out, and so is a whole
  key whose default value does. A key that only lists such a value among others (Explorer's list of
  the programs that ran) is still cleaned. A text is free-form, so this covers the usual ways to
  write a path (any case, `/`, a variable's first value, short names, links on the same drive), not
  all: a space written as `%20` in a `file:///` address, a bracket right after the folder's name or
  a variable's second value (`%ProgramFiles%` as the 32-bit folder) goes unseen, and the value is
  cleaned. Only the registry value is then lost, never a file of ours.

The edits an item makes inside a file (`in_file`: a browser's database, for one) aren't checked
against the own folders: Analyze only names them and nothing applies them yet. What applies them
has to check first.

The definitions' thousands of file rules start from the same few folders and mostly name programs
that aren't there. So within one analysis (or one search for the installed applications), Analyze
remembers which folders it found and which it didn't, and asks the file system about each place
once. `Analysis::disk_questions` counts what it asked, and the tests limit that count, not the time.
Only folders on the way to an item's own are remembered; a folder's contents are listed afresh for
each rule, but count towards the limit on entries only the first time: that limit is on how much there
is to look at, and listing again costs time, which has its own limit. What is listed for an item counts
each time, as it takes memory each time. An analysis cut short says so (`Analysis::stopped`), for each
item it wasn't through with (`ItemReport::cut_short`) and in the plan (`Plan::cut_short`), so that a
clean of it is never taken for all there is. The folders can change meanwhile:

- a folder reached through a remembered answer is checked again right before it is listed: still a
  folder, with its real path unchanged, so neither it nor a folder above it became a link. If not,
  everything remembered is dropped and the path is walked afresh;
- a folder created after it was found missing is not seen until the next Analyze: it is left out of
  the list, so nothing in it is cleaned.

The list is no staler than before for the change engine, which checks every target again (below).

The hand-over to the change engine is `Analysis::plan()`, asked for when cleaning starts: it checks
every target against Mister Cleaner's own folders again, as they are then, and gives the ones still
sure (`targets`), the ones that no longer are (`left_out`), and the own folders for the change
engine to protect too (`own`). The targets come each once, in the order to apply them: files (delete, or empty with `truncate`), then folders deepest first
(each removed only if empty by then), then registry values, then keys (with everything under
them). The change engine backs each one up before it applies it.

Analyze's list can go stale before it is applied: a folder may have been swapped for a junction,
a file replaced or hard-linked meanwhile. So the change engine checks every target again at
apply time, without trusting the list:

- it opens each target and each folder above it without following links, and refuses a reparse
  point anywhere on the way;
- it re-checks that the target is still inside a folder its item declares and not in or above a
  protected folder, by the opened handle's real path (and its file identity, where it has one);
- it refuses to empty (`truncate`) a file with more than one hard link, which would empty the
  other names too (Analyze asks for a file's link count only when one of Mister Cleaner's own files
  has several names);
- for a registry key, it re-checks that no exclusion lies inside it and that it isn't one of the
  shared roots, and it opens keys without following registry links.

## Edits inside a browser's files (`crates/browserdata`)

Some of Custom Clean's rows can't delete a file: Download History is a few rows of the database that
also holds the history. The way there, for each file:

1. `rows.rs` names each row's files in the profiles of Chrome, Edge and Firefox. `sets::group`
   (above) says which files are one database and lets it go only while the browser is closed.
2. `prepare.rs` copies the set into a folder of ours and never writes to the browser's. What changed
   between the start and the end of the copying, or has a journal with something in it, stays.
3. `sqlite.rs` applies the edit to the copy, or `settings.rs` cuts the setting out of the text of
   `Preferences`.
4. The copy is checked. Before the edit every table is summed up without the rows that go; after it
   every table has to give the same sum, the ones no edit names included. The schema, the header's
   settings and SQLite's own check have to be right too, and nothing may lie beside the copy. A
   difference anywhere means that the file stays.
5. `swap.rs` holds the old files and puts the copy in, or puts the old ones back. **It is switched
   off** (`SWITCHED_ON`), and nothing calls it.

What goes and what stays, with the sources it was read in, is in `edits.rs`:

| Row | File | Goes | Stays |
|---|---|---|---|
| Download History (Chrome, Edge) | `History` | entries of finished and cancelled downloads | the files; downloads that can go on; pages visited |
| Download History (Firefox) | `places.sqlite` | the visits that were downloads, what is noted about them, addresses nothing else needs | the files; bookmarks; other visits; downloads that can go on |
| Last Download Location (Chrome, Edge) | `Preferences` | the folder last saved in | the download folder the person chose |
| Saved Form Information (Chrome, Edge) | `Web Data` | form entries; addresses, cards and bank account numbers saved in this browser | what the account keeps; search engines |
| Compact Databases (all three) | databases that grow | free space | every row |

Files of saved passwords and their keys (`rows::NEVER`) are never opened, not even to compact them.

**Versions.** An edit goes by what the file has, not by the browser's number. A table or column it
needs that is missing, a trigger, or a version above the one that was read for this (Chromium's
`last_compatible_version`, the `user_version` of Firefox's `places.sqlite`) means that the file stays. A
table it doesn't know that would lose rows along with the known ones fails the check.

**What stays though the browser's own removal clears it.** What Chromium's newer form filling keeps in
the `autofill_ai_*` tables; and in Firefox the address of a removed download in `favicons.sqlite`, if
its page had an icon.

**Synced form entries stay.** The browser would fetch them again from the account, or keep notes about
entries that are gone. The person deletes them in the browser, which deletes them everywhere.

**SQLite.** The databases' format has many cases (a `-wal` to read in, indexes, pages freed), so an
editor of our own would be the greater risk. `rusqlite` brings SQLite itself, compiled in: MIT, SQLite
in the public domain. A file is treated as made up by somebody: no trigger and no function in its schema
runs. What is deleted is overwritten in the file.

**What is missing before a row can work:** a change of the change engine that takes a set away and puts
a file in its place, with the old file's owner and access rules, written to its journal first; then
Analyze's count from `Prepared` (`entries`, `freed`), the row's word in `OWN_CODE`, and a switch in
`abilities.rs`. An undo has to say that it brings back the state from before the clean, and is refused
once the browser has written to the file.

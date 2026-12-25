---
name: verify
description: How to verify a change to Mister Cleaner for real before it's called done - build, tests, run the app in isolation, compare its window side by side with the reference screen, VMs for anything that changes the system, and cleaning up. Use before every commit you call finished, and in every agent brief ("follow the verify skill").
---

# Verify a change to Mister Cleaner

Unit tests aren't proof that a feature works. A change is verified when it ran the way a user
runs it, and the evidence (screenshots, numbers, logs) is written down. Check what the diff
touches against [REVIEW.md](../../../REVIEW.md) as well.

## 0. Isolation first

- A test copy of MCL gets its own data folder: `MCL_DATA_DIR=<empty folder>`.
- Nothing may open a window on the maintainer's screen or take his focus: no terminal, dialog or
  app window. A test copy opens on the maintainer's test monitor, never activated, as
  `tools/dev/shot.ps1` starts it; check a new kind of test process for windows before running it.
- Anything that deletes, cleans, fixes, uninstalls or tweaks runs **only in a VM** (under
  the maintainer's VM folder), never on the maintainer's PC. The UI with placeholder content may run on the PC.
- Custom Clean's Analyze, and its search for installed applications, look only at a test
  profile on the maintainer's PC, never at his own folders or registry:
  `MCL_TEST_PROFILE=<folder of fixture files>` (its `registry.txt` lists the registry keys it
  has, its `windows.txt` the Windows version). Its states are shown by switches, never by
  clicks: `MCL_CUSTOM_TAB=applications`, `MCL_CUSTOM_SCROLL=<row>`,
  `MCL_CUSTOM_TICK=<row>,<row>` (what Space on them does), `MCL_ANALYZE=1` (debug
  builds and the `dev` feature only; the ones that start work refuse without a test profile).
  `tools/dev/shot.ps1 -KeepLog` keeps the copy's log beside the shot; `-Data <folder>` gives it a
  data folder that stays, to close a copy and open it again on what it saved.
- The settings and the bar above the page: `tools/dev/shot.ps1 -Seed <folder>` puts a
  `settings.json` (or its backups) in the test copy's data folder first; `MCL_SETTINGS_BAR=rights`
  shows a folder this copy may only read, `place` a copy started as administrator without a folder; `MCL_SETTINGS_BAR=unsaved`
  shows a save that failed, `fresh` clicks "Start with new settings" (with a seeded file from a
  newer version), `alone` shows a copy that may not be the only one (debug and `dev` builds).
- System Info's states are shown by switches too: `MCL_FACTS_SCROLL=<points>` scrolls,
  `MCL_FACTS_DEMO=mask` hides the identifying values (for a shot that is published; look at it
  all the same). Its Summary and Storage pages ask this PC's drives while
  they show: with `MCL_FACTS_DEMO=storage` a made-up PC's are shown instead (both:
  `mask,storage`); with `bitlocker` that PC has a volume for each thing the BitLocker row can
  say. `keys` in that list shows the mark of where the keys are. A table's sort:
  `MCL_LIST=sysinfo-<its section's title, in lower case with dashes>` (`sysinfo-cores`, `sysinfo-modules`; `sysinfo-pci-devices-2` is that section's second
  table), then `MCL_LIST_SORT=<column>[,desc]` and `MCL_LIST_HEADER=<column>,hot|pressed`, the
  columns counted from 0 as the table first shows them (the cores' Load comes a second later).
- Tools > Startup (`-Section tools/startup`): `MCL_TOOLS_DEMO=1` lists made-up programs instead of what
  starts on this PC (use it for every shot; a copy on a test profile does so by itself); `none`,
  `reading`, `late`, `failed`, `unread`, `tasks`, `menu` and `services` show its other states. Its list's
  name for `MCL_LIST` is `startup`. When the app can switch entries: `ask` shows the question before a
  switch, `switched` what is said after one. A real switch needs a debug or `dev` build,
  `MCL_STARTUP_SWITCH=1` and a Hyper-V test machine; made-up programs are never switched.
- Debloat > Apps lists the Store apps of the account it runs in: a shot that is published uses made-up
  ones, `MCL_APPS_DEMO=apps`, or a state of the page (`win7`, `none`, `account`, `error`, `reading`).
  `MCL_APPS_SEARCH=<words>` fills the search box, and `MCL_APPS_ICONS=<folder>` holds the made-up
  apps' icons (`Paper Boat.ico`); debug and `dev` builds. The real list is compared with
  `Get-AppxPackage` in a test machine (the ignored test `vm_the_real_list` in `win32/apps.rs`).
- Tools > Uninstall, when the app has the page (`-Section tools/uninstall`): `MCL_TOOLS_DEMO`
  again, with `1`, `none`, `reading`, `late`, `failed` and `unread`; `search` and `nomatch` fill
  its search box. Its list's name is `uninstall`.
- Build with `. tools/dev/env.ps1` first (it applies this machine's `tools/dev/local.ps1`).
- Test copies are **debug builds**, started through `tools/dev/shot.ps1`. A plain release
  hands its launch to a copy of Mister Cleaner that is already running, whatever
  `MCL_DATA_DIR` says, and that copy, if it is a plain release too, ignores `MCL_NO_FOREGROUND`
  and comes to the front. A release built with `--features dev` (`shot.ps1 -Release`) reads both,
  as a debug build does, and hands over only to a copy with the same data folder. Before starting
  a copy, check for running ones (`Get-Process mistercleaner`) and leave alone every copy you didn't start.
- `shot.ps1` doesn't build: it shoots the program that is in the target folder. Build
  (`cargo build -p mcl-app`) before every round of shots, and give each worktree a
  `CARGO_TARGET_DIR` of its own: two that share one overwrite each other's program, and cargo can
  still call the other branch's up to date.

## 1. Cheap checks

```
. tools/dev/env.ps1
rustup update stable --no-self-update   # CI's clippy is the newest stable's; an older one misses its lints
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --workspace
```

The end-to-end crash tests (`crates/crash/tests/e2e.rs`) run `examples/crashy.exe`. `cargo test -p
mcl-crash` and `--workspace` build it; `cargo test -p mcl-crash --test e2e` doesn't, nor does adding
`--example crashy` (that builds another program). To run them alone, or to see one fail with its fix
taken out, run `cargo build -p mcl-crash --example crashy` first, each time the code changed: else the
old program is tested.

A change to Windows calls (`win32.rs`), a dependency or the build's settings is also built for
Windows 7 ([docs/windows-7.md](../../../docs/windows-7.md)): its x86 check compiles 32-bit, where
a reference into a struct only 32-bit Windows packs is an error, and the import check fails on a
function Windows 7 SP1 lacks (CI's `windows-7` job runs both). CI builds without link-time
optimisation (`CARGO_PROFILE_RELEASE_LTO=off`, `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`), which
keeps more imports: set both to check what CI checks.

```
tools/win7/cargo.ps1 -Arch x86 check --locked --workspace --all-targets
tools/win7/cargo.ps1 -Arch x64 build --locked --release -p mcl-app
python -I tools/ci/win7_imports.py check <target folder>/x86_64-win7-windows-msvc/release
```

The debug programs and the tests' own import more than the app: a call only a test makes is in no
release build. CI checks them too, so do it before the push, for both (x86 needs NASM on the PATH):

```
tools/win7/cargo.ps1 -Arch x86 build --locked --workspace --all-targets
python -I tools/ci/win7_imports.py check --deep <target folder>/i686-win7-windows-msvc/debug
tools/win7/cargo.ps1 -Arch x64 build --locked --workspace --all-targets
python -I tools/ci/win7_imports.py check --deep <target folder>/x86_64-win7-windows-msvc/debug
```

A change to the guard on Claude Code sessions ([.claude/hooks](../../hooks/README.md)) is run as a
plain script, never by turning it on in a session where others work:
`python -I -m unittest discover -s .claude/hooks/tests`, and one command judged with
`python -I .claude/hooks/guard.py --command "<command>"` (add `--powershell` for PowerShell). It only
reads the command; nothing runs.

A test that fails now and then is a bug: never rerun it until it passes. Find why, or delete it
and say why.

## 2. Run it for real

`cargo run -p mcl-app -- --section <id>` opens the app on the section a change touches. Click
through it; check every state the change adds.

The change engine's Windows side (`crates/app/src/win32/changes.rs`) is run by its tests: on the
PC they use a test folder in the temporary folder (on a disk with access rules: point `TMP` and
`TEMP` at one) and a key of each test's own (`HKCU\Software\MisterCleanerTest-...`), and remove
both. Its `vm_*` tests (HKLM, System32, `%ProgramData%`, restore points, FAT and exFAT disks) run
only in a VM: build the test binary (`cargo test -p mcl-app --lib --no-run`; for Windows 7, its Windows 7 build) and the app
(the restore point helper), copy both in, set `MCL_VM_APP` to the app's path there, and run
elevated: `<binary> win32::changes --include-ignored --test-threads=1 --skip
win32::changes::tests::vm:: --skip win32::changes::tests::apps::vm_`, then each other `vm_*` test on its own (`--exact --include-ignored
--nocapture`, so each prints its own failure), first with System Restore off and
`MCL_VM_SR=off`, then with it on, `MCL_VM_SR=on` and the VM's
`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore\SystemRestorePointCreationFrequency`
set to 0 (DWORD; in the VM only: Windows allows one restore point a day). Stop Windows Update in
the VM first (`wuauserv`, `UsoSvc`): it installs and restarts during a run. Revert the VM after.

When the app has `--ask-admin-job <how many> [<made up>]` (debug and `dev` builds), it asks for
administrator rights through Windows' own prompt and starts a helper that only counts and changes
nothing. Use it only in a test machine, on its signed-in desktop, never on a PC in use. It writes
how the helper ended.

Removing Store apps has `vm_*` tests of its own (`crates/app/src/win32/changes/tests/apps.rs`), only in a
Windows 10 or 11 VM with its network off, never on a PC someone uses. They run as the VM's ordinary
user on its signed-in desktop, not elevated, each on its own (`--exact --ignored --nocapture`):
`MCL_VM_APPS` lists the apps to remove by full package name, separated by `;`, and `MCL_VM_DIR` is an
empty folder of that account. Name each app on purpose, and give `vm_a_kill_in_the_middle` other apps and
another empty folder. `vm_another_account_notes_nothing` is the exception: it runs afterwards as another
account of the VM, with `MCL_VM_DIR` the first one's folder.

## 3. Side by side with the reference (every visible change)

The reference screens and the measured spec are private, outside the repository
(`SPEC-SUMMARY.md`, per-screen PNGs). Our written spec in our own words is `docs/spec/`.

1. `tools/dev/shot.ps1 -Section <id> -Out <png>` starts a test copy of MCL off every screen, not
   activated, captures its client area (PrintWindow) and closes it: nothing shows on the desktop.
   `MCL_THEME=light|dark` picks the theme; in debug builds `MCL_ZOOM=1.25` draws the window as a
   125 % display would, to check that text, icons and lines stay sharp at high DPI. On the
   maintainer's PC use **1.25 at most**: from `1.5` up the window doesn't fit a 1080-pixel test
   monitor, the bottom of each page is missing from a shot, and its frame reaches onto the
   monitors next to the test one, where people work. Prove 1.5 and above without a window: render
   what the change draws offline at those scales (text: `MCL_TEXT_RENDERS=<folder> cargo test -p
   mcl-app renders -- --ignored` writes before and after images at 100 to 250 %), or run the
   app in a VM with that display scale.
   A change to a page's layout is also shot at other window sizes (`-Size WxH`, debug and
   `dev` builds): at the reference screen's `-Size 1008x669` the page matches its shot from
   main pixel for pixel, and at the default and a larger size (`-Size 1400x900`) its lists
   reach as close to the bottom bar as at the reference size ([docs/spec/resizing.md](../../../docs/spec/resizing.md)).
2. `python -I tools/dev/compare.py <ours.png> <reference.png> -o <diff.png>` writes a diff image
   and the share of differing pixels; look at the diff, not only the number. Expected
   differences (our own icons and logo, the real system line, placeholder data) are listed, the
   rest is fixed.
3. Never send real mouse or keyboard input on the maintainer's desktop, and never scan or
   analyse with a reference app there: other people and agents work on it. Reference screens are
   captured passively (the maintainer clicks) or in a VM.

## 4. In a test VM (another Windows, or anything that changes the system)

The test machines are Hyper-V VMs named `hv-mcl-*` (Windows 7 SP1 64-bit and 32-bit, Windows 10,
Windows 11), each with a `clean` checkpoint; their accounts and the helper script's place are in
the maintainer's private notes. The helper (`HvGuest.ps1`) gives `Start-HvGuest <vm> -CpuCap 50`,
`Copy-ToHvGuest`, `Invoke-HvGuest` (a command without a desktop), `Copy-FromHvGuest` (the log
back), `Get-HvGuestShot` (the VM's screen as a PNG, from Hyper-V's thumbnail) and `Stop-HvGuest`.
The app itself runs on the guest's signed-in desktop through a scheduled task (`schtasks /create
... /it`, then `/run`). Headless only: never open a VM's console. One VM at a time, never beside
the machine it was copied from. After every run, stop it and revert:
`Restore-VMSnapshot -VMName <vm> -Name clean`. Windows 7 runs the Windows 7 build
([docs/windows-7.md](../../../docs/windows-7.md)), the 32-bit one on the 32-bit machine. Name the
machines in `Verified:`.

Two things to settle before the machine starts, or the run is lost:

- **The C runtime.** An ordinary build imports Microsoft's `VCRUNTIME140.dll`, which a clean
  Windows doesn't have: the program ends at once with 0xC0000135 (a DLL not found). Build the copy
  for a test machine with the runtime inside it: `-C target-feature=+crt-static` in `RUSTFLAGS`
  together with `--target x86_64-pc-windows-msvc`, for that build only and in a target folder of
  its own (the Windows 7 build has it already). With `--target`, only the program is built that
  way, not the helpers cargo runs while it builds; the program is then in `<target
  folder>/x86_64-pc-windows-msvc/debug`. Then read its imports: `python -I
  tools/ci/win7_imports.py list <program>` must name no `VCRUNTIME140.dll`.
- **OpenGL.** A machine without a real graphics driver has only OpenGL 1.1, so the app shows a
  message that says so instead of its window. To see the window, give the machine a software
  OpenGL before the app starts: Mesa's `opengl32.dll` and `libgallium_wgl.dll`, of the program's
  own architecture, in the machine's system folder. Mesa's `opengl32.dll` takes the place of
  Windows' own there (as administrator: `takeown /f <file> /a`, `icacls <file> /grant
  *S-1-5-32-544:F`, rename it, copy Mesa's two files in). Going back to `clean` undoes it. Only
  in a test machine, never on a PC. A debug or `dev` build takes them from any folder instead,
  named by its full path in `MCL_OPENGL`; the log says which one the window draws with. It is test equipment, no part of Mister Cleaner: name it in
  `Verified:`.

## 5. Say what was and wasn't verified

```
Verified: <how: real window side by side / VM (which Windows) / tests only>
Not verified: <what wasn't: an OS, a scale, a screen reader> (or "nothing left")
```

## 6. Three strikes

If the same check fails three rounds in a row, stop: report what you tried, what you saw and what
you think is wrong, and ask. No fourth blind attempt.

## 7. Clean up

Quit every MCL you started (by its process id), close windows you opened, move reference apps'
windows back where they were, and leave VMs as you found them.

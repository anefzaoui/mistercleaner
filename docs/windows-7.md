# Windows 7

Mister Cleaner is made for Windows 7 SP1 to Windows 11. Rust's usual Windows targets need
Windows 10, so the build that also runs on Windows 7 SP1 is made with Rust's own Windows 7
targets, the way [Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager)
makes its Windows 7 build. That build runs on every Windows from 7 SP1 to 11, 64-bit and 32-bit.

## What Windows 7 needs

- **Service Pack 1.** To start it without administrator rights, nothing else: the C runtime is built
  into the program, so it needs neither Microsoft's Visual C++ runtime nor the Universal C Runtime
  update.
- **To start it as administrator, one update more:** the one Microsoft calls KB2533623, or a later
  one that has it too (KB3063858 should; that wasn't tried). Without it Mister Cleaner says so in a
  plain Windows message and ends.
- **A graphics driver with OpenGL 2.0 or later.** Mister Cleaner draws its window with OpenGL
  (Windows 7 has no Direct3D 12). Windows' own OpenGL 1.1, which a PC without its graphics
  driver or a virtual machine without 3D support gets, can't draw it: Mister Cleaner then says so
  in a plain Windows message, with what to do, and ends. Drawing without the driver comes later
  ([#99](https://github.com/anefzaoui/mistercleaner/issues/99)); the ways to do it are compared in
  [Drawing without a graphics driver](drawing-without-a-graphics-driver.md).

## Crash and freeze reports on Windows 7

They are made as on newer Windows, but can say less:

- **Threads have no names**, only numbers: Windows keeps a thread's name from Windows 10 on.
- **A frozen window's report may leave out the function that was waiting** and name the one that
  called it, in its list and in its signature (seen on 64-bit Windows 7). The line "When it
  stopped answering, the window was at" still says what the window was doing.

## For developers

The Windows 7 targets are `x86_64-win7-windows-msvc` and `i686-win7-windows-msvc`
([their page](https://doc.rust-lang.org/nightly/rustc/platform-support/win7-windows-msvc.html)).
They are tier 3: Rust ships no standard library for them, so it is built from source with the
program (`-Zbuild-std`), which takes a nightly toolchain and its `rust-src`. The nightly is pinned
in `tools/win7/toolchain.txt`, the same one as Mister Download Manager's, and moved on on purpose.
Day-to-day work and CI's main job stay on stable (`rust-toolchain.toml`).

```
tools\win7\cargo.ps1 -Arch x64 build --release --locked -p mcl-app
tools\win7\cargo.ps1 -Arch x86 build --release --locked -p mcl-app
python tools\ci\win7_imports.py check target\x86_64-win7-windows-msvc\release
```

`tools/win7/cargo.ps1` installs the pinned toolchain when missing and passes the target and
`-Zbuild-std`; `.cargo/config.toml` gives these targets their flags (the C runtime built in, and
windows-rs's errors without Windows 8's WinRT error report). The 32-bit build needs
[NASM](https://www.nasm.us/) on the `PATH` for AWS-LC, the cryptography library of the update
check.

This is the build for other people, on every Windows from 7 on. A plain `cargo build` isn't for
passing on: it takes the C runtime of the computer it runs on, which another one may not have.
`tools/release/start_libraries.py` refuses such a program.

A program keeps the paths of its sources, to say where it crashed. For a program other people get,
`-ToShare` before cargo's command takes this computer's folders out of them, from an empty target
folder; then `python -I tools/release/private_paths.py <the program>` says whether any is left:

```
tools\win7\cargo.ps1 -Arch x64 -ToShare build --release --locked -p mcl-app
```

### The import check

A program that imports a function Windows 7 doesn't have doesn't start there ("The procedure entry
point ... could not be located"). `tools/ci/win7_imports.py check` reads the import tables, normal
and delay-loaded, of every program and library it is given (a folder stands for every `.exe` and
`.dll` in it), and fails on any import `tools/ci/win7-imports.tsv` doesn't list as Windows 7's:
each function the programs import, with the first Windows that has it from Microsoft's
documentation ("Minimum supported client"), or a note for what the documentation doesn't cover.
It also fails on a program whose header asks for a newer Windows than 7, and on one that names
Windows 8's `ProcessPrng` (which some cryptography libraries load by name). CI's `windows-7` job
runs it for x64 and x86 whenever Rust code changes. A new import fails it until it is looked up and
added (`win7_imports.py docs` fills the rows from a checkout of
[MicrosoftDocs/sdk-api](https://github.com/MicrosoftDocs/sdk-api)).

CI builds its release programs without link-time optimisation and with 16 code units, to build
faster. Less unused code is dropped then, so they import more than a full release build; the list
holds those imports too. To see what CI sees, build with `CARGO_PROFILE_RELEASE_LTO=off` and
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`.

CI checks the debug programs and the tests' programs too (`check --deep` on the target's `debug`
folder: every program below it). They import more than the release programs: developer
switches such as `--dump-icons` are only in debug builds, and a release build drops their code with
its imports. They run in the Windows 7 test machines, so Windows 7 must have those functions as
well. The check fails when it finds no test program there, so a cargo that puts them elsewhere
can't pass by leaving them unread.

A function only newer Windows has is never imported: it is looked up when it is needed
(`GetProcAddress`), with Windows 7's way beside it, as `win32.rs` does for packaged apps.

### combase.dll

windows-rs links a few COM functions from Windows 8's `combase.dll` (`CoTaskMemFree`, and
`CoCreateFreeThreadedMarshaler` for the screen reader objects AccessKit makes). windows-link, the
crate that names each function's DLL, comes from a fork,
[anefzaoui/windows-link](https://github.com/anefzaoui/windows-link), patched into the workspace
and pinned by commit, the same commits as Mister Download Manager's: on the Windows 7 targets only,
it links them from `ole32.dll`, which has had them since Windows 2000. A patch can't be limited to
one target, so the fork's crate is compiled into every build (where it does what windows-link
does), and CI's `windows-link` job checks that each pinned commit holds the published crate with
that one change and nothing else (`tools/ci/check_windows_link.py`). An unpatched windows-link
shows as a `combase.dll` import in the import check.

The fork's branches that hold the pinned commits, `mdm-win7` (0.2.1) and `mdm-win7-0.101`
(0.101.0), must never be rewritten or deleted. `Cargo.toml` names the commits, not the branches,
but GitHub may remove a commit no branch holds any more, and then neither this project nor Mister
Download Manager builds, their old versions included. A new version of the crate gets a new commit
on top, or a branch of its own.

### Screen readers

Mister Cleaner tells screen readers, and other programs that ask, what its window shows through
Windows' UI Automation; AccessKit does it. The UI Automation that Windows 7 came with doesn't know
some of the newer properties, and refuses an event about one. AccessKit's published Windows part
(`accesskit_windows` 0.35.2) ends the program then, so on Windows 7 Mister Cleaner closed while such a
program listened ([#345](https://github.com/anefzaoui/mistercleaner/issues/345)).

AccessKit therefore comes from a fork, [anefzaoui/accesskit](https://github.com/anefzaoui/accesskit),
patched in and pinned by commit, the same commit as Mister Download Manager's (`Cargo.toml` says what
it changes and when the patch can go). A refused event is left out, and the log says once which one:
`UI Automation refused ...: left out`. All of AccessKit's crates come from that commit, so there is one
version of each; a test of the app fails when one of them comes from elsewhere. The fork's branch
`mdm-windows-refused-events` must never be rewritten or deleted, for the reason above.

It may not be Windows 7's alone: upstream saw Windows Server 2016 not know another, newer property, so
Windows 8, 8.1 and older Windows 10 versions may refuse one too. After an update of egui or AccessKit, run
a program that listens beside Mister Cleaner on Windows 7.

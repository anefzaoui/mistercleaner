# Drawing without a graphics driver

Mister Cleaner draws its window with OpenGL 2.0 or later, which a PC gets with its graphics driver. A
PC without one (a fresh Windows 7, a virtual machine, some remote sessions) or with a very old
graphics card gets a message instead of the window
([#99](https://github.com/anefzaoui/mistercleaner/issues/99)). This page compares the ways to draw the
window on the processor there. Nothing of it is built yet.

## In short

**Recommended: Mesa's software OpenGL (llvmpipe), downloaded only after the person agrees**, as
[Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager) does. It is the only way
here that has been seen drawing on Windows 7, 64-bit and 32-bit, and it needs no second way to draw in
our own code. It waits for signed releases
([#44](https://github.com/anefzaoui/mistercleaner/issues/44)) and the checked download
([#17](https://github.com/anefzaoui/mistercleaner/issues/17)).

**Worth measuring first if an offline PC matters more:** a small renderer inside the program. It needs
no download and no foreign DLL, but it is real work in the egui fork, and nobody has measured it.

## The ways

| | Mesa, downloaded | Mesa, shipped with the program | A renderer inside the program | Windows' own (WARP) |
|---|---|---|---|---|
| **What it is** | Two DLLs that take the place of Windows' OpenGL in our process | The same two DLLs, in every download | Rust code that fills egui's triangles in memory and hands Windows the picture | Direct3D drawn by Windows on the processor |
| **Windows 7** | Works, 64-bit and 32-bit | The same | Should: it needs only GDI. Not tried | Not with egui's Direct3D way, which needs Direct3D 12 |
| **Size** | Program unchanged; 15.5 MB download (64-bit), 13.0 MB (32-bit) | The same added to every download; about 59 MB unpacked | Expected to be small. Not measured | None for WARP, but wgpu would have to be built in |
| **Speed** | First picture after 3 to 5 s in a virtual machine; idle, 0.02 to 0.11 of a core | The same | Not measured | Idle, 0.3 to 7 cores, growing with the window |
| **Licence** | Mesa MIT, LLVM Apache-2.0 with its exception: both fine beside GPL-3.0 | The same | `egui_software_backend`: MIT or Apache-2.0 | Part of Windows |
| **Work** | Middle: the offer, the download, the check, loading it. Mister Download Manager's code shows how | Smaller | Large: see below | Large, and no help on Windows 7 |
| **Without internet** | No | Yes | Yes | Yes |

Where the numbers come from:

- **Download sizes:** the files of
  [anefzaoui/mesa-dist-win](https://github.com/anefzaoui/mesa-dist-win/releases), version 26.3.1-2. The
  unpacked size is a 64-bit copy used in our test machines.
- **First picture:** Mister Download Manager on a Windows 7 test machine
  ([its #2651](https://github.com/anefzaoui/misterdownloadmanager/issues/2651)), with another build of
  the same Mesa version than the one whose sizes stand here.
- **Idle load:** measured by a user of Mister Download Manager on a server with 8 virtual processors, at
  three window sizes ([its #476](https://github.com/anefzaoui/misterdownloadmanager/issues/476)). That
  program redrew about once a second then; ours may differ.
- **Nothing here was measured on an old PC.** That is the first thing to do before building any of it.

## What egui offers

eframe, which opens our window, draws with OpenGL (glow) or with wgpu. It has no way of its own to draw
on the processor. egui itself hands out plain triangles and textures, so a renderer can be written for
it, and one exists: [egui_software_backend](https://github.com/DGriffin91/egui_software_backend).

- It is young (0.0.3, March 2026) and made for egui 0.34; we use 0.37.
- It doesn't plug into eframe. Its own window loop takes another kind of app than ours. We would either
  leave eframe on these PCs, and redo what it does for us (screen readers, the window's icon, size and
  closing), or teach our fork's eframe a third way to draw, beside two that are about 2,500 and 1,600
  lines each.
- Mister Download Manager shares that fork, so a change there has to leave it as it is.

That isn't small, so it wasn't built with this comparison.

## If Mesa is built

- **Ask first, with the size.** The message that is there now becomes the question. "No" leaves today's
  advice.
- **Loaded before the first OpenGL start.** Windows gives a process one `opengl32.dll`. Mesa's has to be
  loaded by its full path before anything loads Windows' own, so the program's import of it has to be
  delay-loaded, and the program starts again after the download.
- **Checked each time against a signed list,** the archive and each file in it.
- **Never from a folder others can change when running as administrator.** A DLL runs with the program's
  rights. A copy started as administrator may load it only from a folder that only administrators can
  change, the same rule as for the crash monitor
  ([#124](https://github.com/anefzaoui/mistercleaner/issues/124)).
- **The graphics card comes first again** once its driver has OpenGL 2.0.
- **The ordinary way stays untouched:** a PC whose driver can draw the window never asks, downloads or
  loads anything.

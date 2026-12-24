# Coming from another debloater

**Planned, mostly not built yet.** Mister Cleaner debloats nothing today: Debloat > Apps lists
your Store apps and doesn't remove them yet. This page says where each menu
of the tools people use now is planned to be, on the layout agreed on
[#143](https://github.com/anefzaoui/mistercleaner/issues/143). What each page holds is in
[Debloat: where everything goes](debloat.md); what is built is in the [roadmap](../ROADMAP.md).

A page named alone is a page of the Debloat section. The tables hold each project's main menus, as
its public files or pages showed them in December 2026; they may have changed since. Mister Cleaner
isn't affiliated with any of them.

## What is different here

- **Nothing runs everything at once.** Each tweak is its own switch, previewed, with an exact undo.
  Before an app is removed, the preview says whether and how it can come back.
- **Protections are never turned off**, only shown and turned back on. That holds for every menu
  below, also where a row doesn't repeat it.
- **Security updates are never blocked, hidden or uninstalled** by a setting of ours. Update
  settings has Windows' own pause, which ends by itself, and one switch that can delay them:
  turning off the daily automatic installation of updates. It is off by default, warns first,
  reminds you while it is active, and one click turns it back.
- **It installs no new programs.** Tools > Software Updater updates the ones you have.
- **Only what fits your Windows.** An item says which versions it works on, and why it isn't for
  your PC when it isn't.
- **No tweak that only sounds good.** What does nothing or harms, such as memory cleaners and TCP
  tables, is left out: [Tweaks that do nothing, or do harm](tweaks-that-do-nothing.md) says why.

## WinUtil

| Its menu | Planned in Mister Cleaner |
|---|---|
| Install | Installing new programs is not offered. Updating installed ones: Tools > Software Updater |
| Essential Tweaks | Privacy, Performance, Services and tasks, Taskbar and Start, File Explorer, Update settings. Temporary files: Custom Clean. Restore point: Tools > System Restore. Turning BitLocker off is not offered |
| Advanced Tweaks | The page of each part of Windows, with a risk mark. Hiding the warning about unsigned remote desktop files is not offered |
| Customize Preferences | Taskbar and Start, File Explorer, Desktop and input, Performance |
| Performance Plans | Performance |
| DNS | Network |
| AppX Removal | Apps |
| Features | Windows components. Registry backup: Tools > System Restore |
| Fixes | Windows' files, Windows Update and the network: Tools > Repair. The others are not in the plan |
| Remote Access | Windows components, which holds OpenSSH Server |
| PowerShell Profile | Not offered |
| Legacy Windows Panels | Not offered: they only open Windows' own pages |
| Updates | Update settings, which can turn off only their daily automatic installation, with a warning. Turning updates off altogether, or its Recommended choice's fixed delay of security updates, is not offered |
| Win11ISO | Not offered |

## Win11Debloat

| Its menu | Planned in Mister Cleaner |
|---|---|
| App removal | Apps. Removing the Microsoft Store is not offered |
| Privacy & Ads | Privacy |
| AI | AI features |
| Browsers | Edge and other programs. AI in browsers: AI features |
| Start Menu & Search, Taskbar | Taskbar and Start. Bing and search suggestions: Privacy |
| File Explorer | File Explorer |
| Appearance, Multitasking, Keyboard & Mouse | Desktop and input. Visual effects: Performance |
| System | Desktop and input, Performance, Taskbar and Start, File Explorer. Turning automatic device encryption off is not offered |
| Gaming | Apps |
| Windows Update | Update settings |
| Windows Features | Windows components |
| Other (Settings' home page) | Desktop and input |

## Sophia Script

| Its section | Planned in Mister Cleaner |
|---|---|
| Privacy & Telemetry | Privacy |
| Scheduled tasks | Cleaning on a schedule: Options > Scheduling and Custom Clean |
| UI & Personalization | Taskbar and Start, File Explorer, Desktop and input |
| OneDrive, UWP apps | Apps |
| WSL | Windows components |
| System | Desktop and input, File Explorer, Performance, Update settings, Network, Windows components |
| Windows AI | AI features |
| Gaming | Apps, Performance |
| Microsoft Defender & Security | Security, where protections such as SmartScreen and administrator approval are only turned back on. DNS: Network |
| Context menu | File Explorer |
| Update Policies | Not offered: it only shows the policies already set in the Group Policy editor |

## Atlas

These are the folders in the Atlas folder it puts on the desktop.

| Its folder | Planned in Mister Cleaner |
|---|---|
| Software | Removing Edge: Apps. Installing new programs is not offered |
| Drivers | Drivers through Windows Update: Update settings. Its links to driver tools are not offered |
| General Configuration | Performance, Privacy, AI features, Update settings, Network, Taskbar and Start, Services and tasks. For automatic updates, Update settings only turns off their daily installation, with a warning. Turning System Restore off is not offered |
| Interface Tweaks | File Explorer, Desktop and input, Taskbar and Start, Performance. Replacing the Start menu with another program is not offered |
| Windows Settings | Not offered: they only open Windows' own pages |
| Advanced Configuration | Services and tasks, Network. Graphics driver: Edge and other programs. Removing the Microsoft Store or stopping all updates is not offered, nor are most start-up settings: a mistake there can leave a PC unable to start |
| Security | Security. Turning Defender, core isolation or the processor mitigations off is not offered |
| Additional Tools | Not offered: links to other programs |
| Troubleshooting | Windows' files and the network: Tools > Repair. The others are not in the plan |

## Optimizer

| Its tab | Planned in Mister Cleaner |
|---|---|
| General | Privacy, Performance, Services and tasks, Edge and other programs, Desktop and input, Taskbar and Start, Security. Turning SmartScreen or System Restore off is not offered |
| Windows 10 or Windows 11 | Privacy, AI features, Taskbar and Start, File Explorer, Desktop and input, Performance, Update settings. Games: Apps. For automatic updates, Update settings only turns off their daily installation, with a warning. Turning virtualization-based security or the TPM check off is not offered |
| Advanced | Desktop and input. Removing OneDrive: Apps. Registry backup: Tools > System Restore |
| UWP Apps | Apps |
| Startup | Tools > Startup |
| Apps | Installing new programs is not offered. Updating installed ones: Tools > Software Updater |
| Cleaner | Custom Clean |
| Network, Hosts | Network. The pinger is not offered |
| Registry | Tools > Repair |
| Hardware | System Info |
| Integrator | File Explorer |

## Bloatynosy

| Its group | Planned in Mister Cleaner |
|---|---|
| Ads, Privacy | Privacy |
| AI | AI features |
| Edge | Edge and other programs |
| Explorer | File Explorer |
| Taskbar | Taskbar and Start |
| Appearance | Desktop and input, Taskbar and Start, File Explorer, Performance. Bing in Start: Privacy |
| System | Desktop and input, Performance, File Explorer. Turning automatic device encryption off is not offered |
| Gaming | Performance, Apps |
| Updates | Update settings |
| Installed apps | Apps |

## privacy.sexy

| Its category | Planned in Mister Cleaner |
|---|---|
| Privacy cleanup | Custom Clean |
| Disable OS data collection | Privacy |
| Configure programs | Edge and other programs. Programs' own services and tasks: Tools > Startup. Stopping Edge's updates is not offered |
| Security improvements | Security, Windows components |
| Block tracking hosts | Network |
| Privacy over security | Mostly not offered: it turns protections and updates off. Security shows the protections and turns them back on |
| UI for privacy | Privacy, Taskbar and Start, File Explorer |
| Remove bloatware | Apps, Windows components. Parts Windows needs are not removed |
| Advanced settings | The page of each part of Windows |

## Winhance

| Its menu | Planned in Mister Cleaner |
|---|---|
| Software & Apps | Apps, Windows components. Installing new programs is not offered |
| Optimize | Privacy, AI features, Performance, Services and tasks, Update settings. Notifications: Taskbar and Start. Sound: Desktop and input. Account control (UAC) and memory integrity: Security, never lowered or turned off |
| Customize | File Explorer, Taskbar and Start, Desktop and input |
| WIMUtil, Unattend | Not offered |

## RemoveWindowsAI

| What it does | Planned in Mister Cleaner |
|---|---|
| Copilot, Recall and other AI settings | AI features |
| AI apps | AI features, Apps |
| AI in Edge, Paint, Notepad and Office | AI features |
| An update package that blocks AI parts, and forced removal from Windows' component store | Not offered: both can break Windows' updates |
| Disable Defender's AI | Not offered: it is part of a protection |
| Install classic apps | Not offered. Windows' own Photo Viewer can be brought back in File Explorer, under default apps |

## Windows10Debloater

| Its button | Planned in Mister Cleaner |
|---|---|
| Remove bloatware, all or by list; uninstall OneDrive | Apps, each app chosen. Parts Windows needs, such as Windows Security, are not removed |
| Remove bloatware registry keys | Registry |
| Disable telemetry and tasks; Cortana | Privacy |
| Edge PDF | File Explorer, under default apps |
| Unpin tiles from Start | Taskbar and Start |
| Dark theme | Desktop and input |
| Install .NET 3.5 | Windows components |
| Revert registry changes | The undo of each item |

## O&O ShutUp10++

It is closed source, so this comes from its public pages only.

| Its area | Planned in Mister Cleaner |
|---|---|
| Telemetry, diagnostics, advertising | Privacy |
| App permissions, camera, microphone, location | Privacy |
| Windows search, ads in the Start menu | Privacy |
| Copilot, Recall | AI features |
| Its recommended settings, applied all at once | Not offered: each setting has its own switch |

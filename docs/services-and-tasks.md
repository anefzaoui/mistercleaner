# Services and tasks: what is offered, and what never is

What Debloat's Services and tasks page is made of ([#32](https://github.com/anefzaoui/mistercleaner/issues/32)).
The entries themselves, with every Windows range and source, are data:
[services.toml](../crates/tweaks/data/services.toml). This page adds what their format has no field for:
who needs a service, and what depends on it. The page only shows them so far; nothing can be switched yet.

- **Little here makes a PC faster.** Windows starts most of these only when something asks for them, and
  no entry says otherwise. They are for people who don't want the function.
- **Off, or by hand?** Most are "manual" in Windows already, so the only thing left to offer is off. By
  hand is offered where Windows starts a service with every start and nothing important waits for it.
- **What shows on which Windows** is the entry's range: a version nobody has proven stays out until it
  was tried there.

## Services

| Tweak | Services | Windows' default | Set to | Who needs it | What depends on it |
|---|---|---|---|---|---|
| Offline maps | MapsBroker | Automatic (delayed) | Off | Apps that use downloaded maps | Not known |
| Link tracking | TrkWks | Automatic | Manual | People who rename or move files that shortcuts point to | Not known |
| Search index | WSearch | Automatic (delayed); Microsoft's table for Windows 10 and 11 Enterprise says Manual | Off, after a question | Search in Start, File Explorer and Outlook | Not known |
| Printing | Spooler | Automatic | Off, after a question | Everyone who prints or faxes | Fax, LPD Service (Windows 7) |
| Fax | Fax | Manual | Off | Owners of a fax modem or a shared fax | Not known; it needs Spooler itself |
| Sensors | SensrSvc; from Windows 10 also SensorService, SensorDataService | Manual | Off | Tablets and laptops that turn the screen or adapt its brightness | None for SensrSvc (Windows 7); the others not known |
| Bluetooth | bthserv; from Windows 10 also BTAGService, BthAvctpSvc, BluetoothUserService (per user) | Manual | Off, after a question | Bluetooth mice, keyboards, headphones, controllers, phones | Not known |
| Mail, contacts and calendar sync | OneSyncSvc (per user) | Automatic (delayed); Microsoft's Enterprise table says Automatic | Off, after a question | Mail and calendar apps that sync through Windows | Not known |
| Xbox network | XblAuthManager, XblGameSave, XboxNetApiSvc, and the tasks below | Manual | Off, after a question | Games that sign in to the Xbox network, cloud saves | Not known |
| Xbox accessories | XboxGipSvc | Manual | Off | Xbox controllers and headsets | Not known |
| Media sharing | WMPNetworkSvc | Windows 7 Pro: Automatic; from Windows 10: Manual | Off | TVs and consoles that play this PC's Windows Media Player library | Not known |
| HomeGroup | HomeGroupListener, HomeGroupProvider | Manual | Off | Homes that share through a homegroup (Windows 7) | None for HomeGroupProvider; HomeGroupListener not known |

"Not known" means that no source used here says it. It is to be read from Windows itself in a virtual
machine, before the switches are turned on.

**Per-user services** (BluetoothUserService, OneSyncSvc): Windows makes a copy for each account at the
sign-in, from a template. The tweak sets the template, so it is for every account and shows after the next
sign-in. The entry's search words say "per-user service".

**Services Windows turns back on:** none is marked, because no source used here proves it for one of these.
A large update of Windows may set any of them back; that is to be tried in a virtual machine.

## Scheduled tasks

| Tweak | Task | What it does | Proven on |
|---|---|---|---|
| Offline maps | `\Microsoft\Windows\Maps\MapsToastTask` | Shows messages about downloaded maps | Windows 10 1607 |
| Offline maps | `\Microsoft\Windows\Maps\MapsUpdateTask` | Updates downloaded maps | Windows 10 1607 |
| Mobile operator | `\Microsoft\Windows\Mobile Broadband Accounts\MNO Metadata Parser` | Reads what a mobile operator sends about its connection | Windows 10 1607, 1803, 1909 to 22H2 |
| Xbox network | `\Microsoft\XblGameSave\XblGameSaveTask` | Syncs saved games | With its services |
| Xbox network | `\Microsoft\XblGameSave\XblGameSaveTaskLogon` | The same, at the sign-in | Windows 10 1607 |

## Never offered

[never.tsv](../crates/tweaks/data/never.tsv) names the services and tasks that no tweak turns off, whatever
file it is in; a test refuses them. They are what security, updates, the basics of the network and the
sign-in need, what the rest of Windows stands on, backups, the checks of the drives, and the protection of
children. Only an item that turns a protection back on may name one.

Looked at and left out:

| Left out | Why |
|---|---|
| SysMain, DPS, diagsvc, DsmSvc, DusmSvc | Microsoft says not to turn them off |
| Biometrics, smart cards, Microsoft account sign-in | The sign-in needs them |
| Offline Files (CscService) | Changes not synced yet would be out of reach |
| WinSAT, DiskFootprint | Only one of the projects looked at turns them off |
| UnistoreSvc, UserDataSvc, PimIndexMaintenanceSvc, MessagingService | They start only when an app asks, and at most one of the projects turns each off |
| WalletService, SEMgrSvc, PhoneSvc | Manual already, and at most one of the projects turns each off |
| RetailDemo | Meant for shops; Microsoft's table and the projects disagree on how it starts |

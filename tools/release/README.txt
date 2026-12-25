Mister Cleaner {version} ({bits}-bit): a test version

Thank you for trying it. This is an early version, made for testing. It is not finished and it is
not a release: parts are missing, and there will be faults.

START IT
1. Right-click the zip and choose Extract All. Don't start the program from inside the zip.
2. Open the new folder and start mistercleaner.exe. Nothing is installed.
It is made for Windows 7 (with Service Pack 1) to Windows 11. There are two zips: "x64" for 64-bit
Windows and "x86" for 32-bit Windows. This one is {bits}-bit.

WINDOWS MAY WARN YOU
This version isn't signed yet, so Windows can't tell who made it, and it is right to warn you.
{warnings}
The only place we give it out is {where}
Before you go on, compare the zip's SHA-256 with the one given there. In a Command Prompt:
certutil -hashfile <the zip> SHA256
If they differ, or if you aren't sure, don't start it. If they are the same, you have the file we
made; that is all it shows, it doesn't replace a signature. Leave your antivirus and Windows'
protection switched on, also if they block it: tell us instead.

WHAT WORKS, AND WHAT DOESN'T YET
This version only looks at your PC. It keeps its own settings, log and crash reports.
* Nothing is cleaned yet: Run Cleaner is grey.
* Nothing in the registry is fixed yet.
* What starts with Windows can't be switched off yet.
* No program is uninstalled yet.
* Store apps can't be removed yet.
* Nothing is deleted for good yet.

What works:
- Options: Settings. The theme: light, dark, or as Windows has it.
Check for updates, in the bottom bar, asks GitHub for the latest version. It never offers a test
version: a newer one of these comes only from where you got this one.

What only reads and shows:
- Custom Clean. Tick items and choose Analyze: it lists the files each item would remove, and their
  sizes.
- Tools: Startup. The programs that start with Windows. Its other three tabs are empty.
- Tools: Uninstall. The installed programs. Its Uninstall button is off.
- System Info: Summary, Operating System, CPU, RAM, Motherboard, Storage, Network. What is in this PC.
- System Info: Graphics, Optical Drives, Audio, Peripherals. Few facts so far, or none.
- Debloat: Apps. Your Store apps, with their sizes.
- Options: About. The version, the licence and where the source is.

What isn't built yet: each page says so, and what it will do.
- Health Check.
- Registry.
- Tools: Software Updater, Browser Plugins, Disk Analyzer, Duplicate Finder, System Restore, Drive
  Wiper.
- Debloat: Windows Components, Privacy, AI Features, Edge and Others, Update Settings, Performance,
  Services and Tasks, Network, Security, Taskbar and Start, File Explorer, Desktop and Input.
- Options: Cookies, Include, Exclude, Scheduling, Smart Cleaning, Users, Updates, Advanced, Privacy.

KNOWN LIMITS
* The window needs a graphics driver with OpenGL 2.0 or later. Without one, in many virtual machines
  and some remote sessions for example, a message says so and the program ends.
* Everything is in English.
* Analyze stops at a limit when there is very much to look at. The page then says so and marks the
  items it didn't finish: tick fewer of them and analyze again.
* Before Windows 10 version 1607 (so on 7, 8, 8.1 and the first versions of 10), a copy started as
  administrator from an ordinary folder makes no crash reports. A bar in the window says so. Start it
  normally instead.
* Of the screen readers, only Narrator was tried, and only in part. If you use one, we would like to
  hear how it goes.
{known}

WHAT WAS TESTED
{tested}

REPORT A PROBLEM
After a crash, the next start offers a crash report. Read it first: the name of your account's folder
is hidden, but look at it yourself. "Report on GitHub" opens a page with the report filled in, and
nothing is sent until you send it there. The .dmp file beside a report can hold private data: never
attach it to a public page. If the program doesn't start at all, the reports are in
%APPDATA%\MisterCleaner\crashes
Every other problem, and every idea: https://github.com/anefzaoui/mistercleaner/issues
Say which version this is ({version}, {bits}-bit), your Windows, what you did and what you saw. That
page is public: look at a picture for names and folders before you add it.

REMOVE IT
Close it, delete its folder, and delete %APPDATA%\MisterCleaner (its settings and reports).

IF YOU STARTED IT AS ADMINISTRATOR
It doesn't ask for that when it starts, and it starts and works without it. System Info: Storage shows
two things only then: whether a volume is encrypted with BitLocker, and whether it needs a check. A
drive may refuse other facts too; the page says so at each. If you did start it that way yourself
("Run as administrator"), that copy keeps its settings, log and crash reports in another place, which
only administrators can open:
%ProgramData%\Mister Cleaner-<16 letters and digits>
Your account's folder in it has a name that starts with S-1-5-, and the crash reports are in the
folder crashes of that one; the crash report's window shows the whole path. To remove it all, delete
the "Mister Cleaner-" folder (Windows asks for administrator rights).
Its name is also noted in the registry. This version can't clear that note itself, which we want to
change (https://github.com/anefzaoui/mistercleaner/issues/249). It does no harm if it stays. To remove
it, type this in a Command Prompt that was started as administrator:
reg delete "HKLM\SOFTWARE\Mister Cleaner"

LICENCE AND SOURCE
Mister Cleaner is free software under the GPL, version 3 or later (LICENSE.txt), with no warranty.
What others made is in ATTRIBUTION.txt, THIRD-PARTY.txt and the licences folder. This program was
built from this source:
https://github.com/anefzaoui/mistercleaner/tree/{commit}

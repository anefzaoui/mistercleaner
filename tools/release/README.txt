Mister Cleaner {version} ({bits}-bit): a test version

Thank you for trying it. This is an early version, made for testing. It is not finished and it is
not a release: parts are missing, and there will be faults.

START IT
1. Close an older Mister Cleaner first. While one is open, starting this one only shows the older one
   (unless just one of the two runs as administrator: then both are open).
2. Right-click the zip and choose Extract All. Don't start the program from inside the zip.
3. Open the new folder and start mistercleaner.exe. Nothing is installed. The version you are using is
   at the bottom of the window.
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
This version changes one thing on your PC, when you ask it to: Tools > Uninstall starts a program's own
uninstaller. Else it only looks, and keeps its own settings, log and crash reports.
* Nothing is cleaned yet: Run Cleaner is grey.
* Nothing in the registry is fixed yet.
* What starts with Windows can't be switched off yet.
* Store apps can't be removed yet.
* Nothing is deleted for good yet.

What works:
- Options: Settings. The theme: light, dark, or as Windows has it.
- Tools: Uninstall. The installed programs. Its Uninstall button starts the selected program's own
  uninstaller, after a question each time.
Check for updates, in the bottom bar, asks GitHub for the latest version. It never offers a test
version: a newer one of these comes only from where you got this one.

What only reads and shows:
- Custom Clean. Tick items and choose Analyze: it shows for each item how many files and registry
  entries it would remove, and their size. It doesn't name the files.
- Registry. Tick what to look for and choose Scan for Issues: it lists entries that lead nowhere, says of
  each why, and can save the list as a text file. Nine of its checks aren't there yet.
- Tools: Startup. The programs that start with Windows. Its other three tabs are empty.
- System Info: Summary, Operating System, CPU, RAM, Motherboard, Storage, Network. What is in this PC.
- System Info: Graphics, Optical Drives, Audio, Peripherals. Few facts so far, or none.
- Debloat: Apps. Your Store apps, with their sizes.
- Options: About. The version, the licence and where the source is.

What isn't built yet: each page says so, and what it will do.
- Health Check.
- Tools: Software Updater, Browser Plugins, Disk Analyzer, Duplicate Finder, System Restore, Drive
  Wiper.
- Debloat: Windows Components, Privacy, AI Features, Edge and Others, Update Settings, Performance,
  Services and Tasks, Network, Security, Taskbar and Start, File Explorer, Desktop and Input.
- Options: Cookies, Include, Exclude, Scheduling, Smart Cleaning, Users, Updates, Advanced, Privacy.

HOW TO UNDO
Mister Cleaner can't undo what a program's own uninstaller does: the question before each start says
so. To have the program back, install it again. Settings and files the uninstaller removed may be gone
for good, so keep a copy of what you need first.

KNOWN LIMITS
* The window needs a graphics driver with OpenGL 2.0 or later. Without one, in many virtual machines
  and some remote sessions for example, a message says so and the program ends.
* Everything is in English.
* Analyze stops at a limit when there is very much to look at. The page then says so and marks the
  items it didn't finish: tick fewer of them and analyze again.
* Some items in Custom Clean are grey and can't be ticked: they aren't built yet, or what they clean is
  in a database (Cookies, Internet History, Compact Databases), and this version leaves databases
  alone. Point at one to see which.
* Before Windows 10 version 1607 (so on 7, 8, 8.1 and the first versions of 10), a copy started as
  administrator from an ordinary folder makes no crash reports. A bar in the window says so. Start it
  normally instead.
* On Windows 7 without Microsoft's update KB2533623 (or the later KB3063858) it doesn't open as
  administrator: a message says so. Start it normally, or install the update first.
* Of the screen readers, only Narrator was tried, and only in part. If you use one, we would like to
  hear how it goes.
{known}

WHAT WAS TESTED
{tested}

REPORT A PROBLEM
After a crash, the next start offers a crash report. Mister Cleaner sends nothing by itself. (Windows
has its own error reports, which follow your PC's settings.) To help us:
1. Read the report. The name of your account's folder is hidden. It does name your Windows, your
   processor, the folder the program is in and the programs that load parts of themselves into it,
   and it has the last lines of the log in it, under "What Mister Cleaner was doing".
2. Click Copy report, then "Report on GitHub", which opens an empty form in your browser.
3. Paste the report there and take out what you don't want to show. It is public once you submit it.
Don't attach files from the report's folder: a .dmp file there can hold private data.
If the program doesn't start at all, a report may be in the first of these, and its log is the second:
%USERPROFILE%\AppData\Roaming\MisterCleaner\crashes
%USERPROFILE%\AppData\Roaming\MisterCleaner\logs\mcl.log
Every other problem, and every idea: https://github.com/anefzaoui/mistercleaner/issues
Say which version this is ({version}, {bits}-bit), your Windows, what you did and what you saw. That
page is public: look at a picture for names, folders, serial numbers and addresses before you add it.

REMOVE IT
Close it, wait a few seconds, and delete its folder. Then delete these, where they exist. They hold its
settings, its log (with up to three older ones) and its crash reports, which it never deletes by itself:
%USERPROFILE%\AppData\Roaming\MisterCleaner
%USERPROFILE%\AppData\Local\MisterCleaner
%TEMP%\MisterCleaner-<16 letters and digits>   (there can be several, or none)

IF YOU STARTED IT AS ADMINISTRATOR
It doesn't ask for that when it starts, and it starts and works without it. System Info shows three
things only then: under Storage, whether a volume is encrypted with BitLocker and whether it needs a
check; under Operating System, the facts of the security chip (TPM). A drive may refuse other facts
too; the page says so at each. If you did start it that way yourself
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

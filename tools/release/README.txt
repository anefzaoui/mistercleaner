Mister Cleaner {version} ({bits}-bit): a test version

Thank you for trying it. This is an early version, made for testing. It is not finished and it is
not a release: parts are missing, and there will be faults.

START IT
1. Right-click the zip and choose Extract All. Don't start the program from inside the zip.
2. Open the new folder and start mistercleaner.exe. Nothing is installed.
It is made for Windows 7 (with Service Pack 1) to Windows 11. There are two zips: "x64" for 64-bit
Windows and "x86" for 32-bit Windows. This one is {bits}-bit.

WINDOWS WILL WARN YOU
This version isn't signed yet, so Windows can't tell who made it, and it is right to warn you.
{warnings}
Before you go on, compare the zip's SHA-256 with the one given beside the download. In a Command
Prompt:  certutil -hashfile <the zip> SHA256
If they differ, or if you aren't sure, don't start it. If they are the same, you have the file we
made; that is all it shows, it doesn't replace a signature. Leave your antivirus and Windows'
protection switched on, also if they block it: tell us instead.

WHAT WORKS, AND WHAT DOESN'T YET
Nothing is cleaned yet. This version only looks: it deletes no file of yours, fixes nothing in the
registry and changes no Windows setting. It keeps its own settings, log and crash reports.
What you can try:
- Custom Clean: tick items and choose Analyze. It lists the files each item would remove, and their
  sizes. Run Cleaner is grey.
- System Info: what is in this PC. Some of its pages show only a few facts so far.
- Debloat, page Apps: your Store apps, with their sizes. It can't remove them yet.
- Options: light or dark, or as Windows has it.
- Check for updates, in the bottom bar: asks GitHub for the latest version. It never offers a test
  version, so a newer one of these comes only from where you got this one.
What is only a first form, without content or work behind it: Health Check, Registry, every page of
Tools, the other pages of Debloat, and the rest of Options. Their buttons do nothing.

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

LICENCE AND SOURCE
Mister Cleaner is free software under the GPL, version 3 or later (LICENSE.txt), with no warranty.
What others made is in ATTRIBUTION.txt, THIRD-PARTY.txt and the licences folder. This program was
built from this source:
https://github.com/anefzaoui/mistercleaner/tree/{commit}

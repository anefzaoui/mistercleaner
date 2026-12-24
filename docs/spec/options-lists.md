# Options: Exclude, Include, Cookies and Scheduling

Our own layout, in the app's palette, buttons and table; it has not been compared with a reference
screen. What the lists mean for a clean is `crates/lists` (`mcl-lists`); this page says what the four
pages show and do. The settings keep the lists as `exclude`, `include` and `kept_cookies`, and the plan as
`schedule` (`crates/settings/src/settings.rs`).

When a start found the settings unreadable, or took an earlier copy of them, an entry may be missing. The
three lists then say so, and nothing is analyzed until the person presses "They are right" there; this is
kept for the next start (`lists_unsure`).

A change is kept at once. "Remove" (or the Delete key) takes the selected rows off a list, and "Put back"
beside it brings them back until the list changes again. An entry this version can't read stays on its list,
says so, and can be removed. Something that isn't a list at all stays as it came too, and nothing is added
beside it.

## Exclude

What is on this list, no clean touches:

| Kind | What it covers |
|---|---|
| File | that file, there or not yet |
| Folder | the folder and everything in it |
| Kinds of files | names such as `*.pst; *.ost`, in a folder and below it, or on every drive |
| Registry | a key with everything below it, or one value of it, under every name Windows shows it by |

Analyze lists nothing of it, the plan of a clean asks again, and the change engine gets the same files,
folders and keys (a kind of file has no path to give it: there the plan's check counts). An entry that
can't be read stops Analyze: nobody knows what it was to keep. A kind typed without its star (`docx`) is a
file with that very name, and the page says so.

## Include

The person's own files and folders. They are what "Custom Files and Folders" of Custom Clean does: that
row starts unticked and loses something. For a folder: only some kinds of files or all, with the folders
in it or not, and the folder itself too (only when everything in it goes).

Refused, with the reason on the page, when it is added, when the page opens and again at each Analyze:

- a whole drive, and a file at the top of one;
- Windows, the programs' folders, `ProgramData`, `AppData`, and folders with such a name at the top of
  another drive;
- the profile, other accounts' folders, and the main folders as a whole (Desktop, Documents, Downloads,
  Pictures, Saved Games...), wherever Windows says they are, on another drive too; a folder inside one may
  be chosen. When Windows doesn't say it of one of them, everything is refused;
- OneDrive's folder and those like it, and the main folders kept in them (`OneDrive\Desktop`);
- names in the profile that start with a dot, where programs keep keys and settings;
- a folder that holds a program (a library beside an `.exe`, or an uninstaller), in its folders too when
  they go with it; and one with more than 50,000 files and folders, which isn't looked through;
- an entry whose drive letter another drive has now: the volume's number is kept with it;
- Mister Cleaner's own folders;
- a link, or anything behind one; a drive that stands for a place elsewhere; a network share;
- what any of these places really is, when it lies behind a link;
- anything Windows doesn't let Mister Cleaner look at, or can't say.

Wildcards are for the kinds of files only; a path means itself.

## Cookies

Left: the sites that have cookies in this account's browsers, with how many and in which browser. Right:
the sites to keep. "Keep" and "Drop" move the selected rows; a site can be typed too. F5 reads again. A
name in other letters is kept as browsers write it (`xn--...`) and shown as it is read.

The browsers' files are read when the page is opened, and nothing of a cookie but its site. To keep a site
is to keep every cookie the browser would send to it, or to a site below it. Mister Cleaner can't take
single cookies out of a file yet, so a cookie file with one to keep stays whole, with the files beside it;
so does one that can't be read. The page says both.

## Scheduling

Never, every day, a day of the week, a day of the month (1 to 28) or its last; a time; whether to catch up
and whether to run on battery. The next three times are shown.

"Start by itself" is off (`SCHEDULE` in `abilities.rs`) and says why. The task it would make is written
(`crates/lists/src/schedule.rs`): in the form Windows 7 takes, for the account that made it, only while it
is signed in, with no more rights than it has. Still to come: the switch it starts the program with, making
and removing the task through the change engine, and trying it on each Windows version.

## Made-up lists for pictures

`MCL_OPTIONS_DEMO=1` (debug and `dev` builds) shows made-up entries, reads no browser's file and saves
nothing; `empty`, `reading`, `late`, `unread` and `unsure` show the other states.

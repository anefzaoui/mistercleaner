# Health Check

The guided check behind the Start button, as `crates/app/src/pages/health.rs` draws it
([#29](https://github.com/anefzaoui/mistercleaner/issues/29)). The start page's circle, title and
button are where they were; the other screens have no reference screen and follow Mister Cleaner's
own design. Pixels are client-area pixels at 100 % display scale; what stands at the right or the
bottom keeps its distance from that edge ([A larger window](resizing.md)).

## What it looks at

It uses what the other sections know, and it only looks. Nothing is cleaned or changed.

| Card | Its number | Where it comes from |
|---|---|---|
| Privacy | the size of what browsers keep of the pages visited | Custom Clean's Analyze, the rows under a browser |
| Space | the size of the leftover files | Custom Clean's Analyze, every other row |
| Speed | how many programs start with Windows; "?" when none is known to and some of it couldn't be read | the list of Tools > Startup: the Run keys and the Startup folders, not scheduled tasks or services |
| Security | how many of Windows' protections are on, of those Windows told about | below |

**Only the safe items of Custom Clean are looked at:** ticked as they start, losing nothing, and read by
somebody. An item that loses something (cookies, history, the Recycle Bin) is never among them, also
when it is ticked on Custom Clean. One the person unticked there is left alone, and the card counts it.
With every one unticked, or none there, the card's number is "?": not looked at is never "0".

**The protections**, as Windows itself reports them:

| Protection | Asked |
|---|---|
| Antivirus | the Security Center's products, and Microsoft Defender's own state. Where the list has none that is on and Defender says it is, Defender's word counts, and both are told. Its word is on only with its antivirus and real-time protection on and signatures of the last 7 days. An empty list counts only while the Security Center's service runs |
| Firewall | the setting of each kind of network, whether the service runs, and another maker's firewall in the Security Center |
| Windows updates | the policies and settings that switch them off or pause them, and when Windows last looked |
| User Account Control | its three settings |

**Programs with updates** have a row that says "Not built yet" until Software Updater
([#24](https://github.com/anefzaoui/mistercleaner/issues/24)) has a list.

## Rules for its words

- No score, no colour that alarms, no urgency. A number is a number.
- What couldn't be looked at says so on its card. A card whose check gave nothing has a "?", and a
  protection Windows didn't tell about is in neither of the two numbers ("3 of 3", not "3 of 4").
- "0 files to clean" is said only when everything was looked at.

## Layout

- **The start page:** the circle's middle is 170 px under the content area's top, the title 290, its
  line 322, the button (160 x 40) 390, and a line under it 424: that the check only looks, or that
  the last one was cancelled.
- **While it checks:** the same circle and title, a bar (420 x 12) at 354, the three steps with what
  each is doing from 382 (20 px each), and Cancel at 476. Escape cancels too. Nothing is kept of a
  cancelled check.
- **The summary:** four cards, two by two, from (122, 124) to (992, 570) with 14 px between them. Each
  has its icon and name, its number, what it counts, what couldn't be looked at, what was looked at,
  and the button to its page.
- **The page behind a card:** what couldn't be looked at, the table (from y 126, or 156 under a
  note) and Back at the bottom left. Escape goes back too. The tables are the program's own
  (`crates/app/src/pages/table.rs`): sorting, keys, the menu, an icon for each row, and a bar before each
  size, its length the share of the largest.
- **The buttons at the bottom** are Custom Clean's: Check again at x 122, and at the right Run Cleaner,
  off with its reason. Speed has "Open Tools > Startup" there, Security "Open in Windows", which
  opens Windows' own page for the selected protection. Mister Cleaner changes none of them itself.

Windows' pages: the Windows Security app for the antivirus and Settings for updates on Windows 10 and
11, the Action Center and Windows Update on 7 and 8.1, and the Control Panel's firewall and User
Account Control windows on all of them.

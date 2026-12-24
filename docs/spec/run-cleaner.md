# Run Cleaner and Past cleans

What Custom Clean shows when it cleans: the question, how far it is, the result, and the earlier
cleans. The place of the buttons is the reference's; the rest is our own design, in the app's
palette, light and dark. Code: `crates/app/src/pages/custom/` (`question.rs`, `clean.rs`,
`past.rs`), the words in `crates/app/src/cleaning/clean/words.rs`.

No build people get can clean yet: there Run Cleaner is off and says so, and Past cleans isn't
shown. A development build shows each state below with made-up files when `MCL_CLEAN_DEMO` has its
name. Deleting for good is behind one switch, `DELETING_FOR_GOOD` in
`crates/app/src/cleaning/clean.rs`, off until a deletion has been through its own power cuts. Off, the
page offers and mentions no deletion; `MCL_CLEAN_DELETES=1` shows a development build with it. "Put
back anyway" has a switch of its own beside it, `PUT_BACK_ANYWAY`, off until the engine looks at each
file again right before. The page takes both from there; only its tests and made-up states have more.

A clean is always started by the person, in the window. Nothing cleans by itself, on a schedule or
when Windows starts.

## Rules

- Run Cleaner always looks first and always asks. No setting takes the question away.
- The number in the title and on the button is what will be tried, and "You lose" comes from the
  same plan. What stays is in neither.
- Everything the person loses is named, never "and 4 more". The box scrolls for it.
- Everything that goes is named, item by item, with its number and size, also what costs the person
  nothing; the numbers add up to the title's. "Show the files" lists every file before the yes: the
  question waits, everything else is off, and Back asks it again.
- An item that isn't built as a whole says what stays of it, and only "part of" what it loses is under
  "You lose". One that nothing can be done of isn't in the question.
- This version leaves every database whole. The question and the result say once how many files stay for
  that ("24 files belong to databases and stay"); they are in no other number.
- That a clean went to its end says nothing of what it did. The result goes by the numbers: what went,
  what stayed, what was skipped, what was left half done and what nobody knows about. "Nothing was cleaned"
  is said only when nothing was begun either.
- Emptied folders are counted as folders, never as files. A folder that isn't empty stays itself; no
  file is said to stay for it.
- Room for kept files comes back only when a whole clean is undone or deleted: until then the record
  tells of each of its files.
- Keeping is chosen first in every question, also after "Look again"; no answer is remembered. With "Delete them now" the title
  and the button say "Delete 412 files", and nothing in the box promises a backup.
- Registry entries are counted wherever files are: "0 files" never stands alone when entries changed.
- "Freed" is said only of files that are deleted. Kept files are "kept": no space is free yet.
- What stayed adds up: the first line of a result has the files left for running programs and those
  its rows name, together.
- Mister Cleaner never closes or touches a program. One with a window is called open, and the
  person is asked to close it. One without a window (Edge for a while after its last one closed) is
  "still running in the background", never open.
- What can't be undone asks every time, names the number of files, and isn't done by Enter alone.
- No day or date says how long a clean can be undone, until the engine ends that time by the person's
  own setting.
- A deletion that was begun on and failed can't be undone any more: such files are "couldn't be deleted
  yet", never "still kept", and only "Delete for good now" is offered for them.
- An undo of several cleans goes from the newest to the oldest, however the list is sorted.
- One order at a time for the whole page. While one runs or a question is open the others are off, and
  a dim line beside Run Cleaner says why.
- Every order has a number, and so has its answer. One that nobody waits for is dropped when it only
  looked; when something was changed it goes to the log and the list of cleans is read anew. After an
  undo or a deletion the old list takes no orders until the new one is there.
- Run Cleaner finds the installed applications first, as Analyze does: before, nobody knows what is
  ticked of them. When that fails nothing is looked at, and the page says so.
- "Look again" and "Try again" are about what is ticked then, not when it was looked at before.
- A new Analyze ends the last result.
- What a stop left is counted, registry entries too, and is as it was. "Delete them now" keeps first and
  then deletes: stopped while it keeps, it deletes nothing; stopped while it deletes, the result has
  both numbers, and what is still kept can be undone.
- Each reason an order can't be done has its own words. "Try again" is there only where that can help:
  not for a damaged record, one of a newer Mister Cleaner, or one that only a new start can read.
- Run Cleaner starts only when `abilities::CLEAN` says so. The order asks that itself, not only the
  button; the stand-in alone cleans without it.
- "Nothing was changed" is said only of an order that never started.
- The clean that runs is the one the question was about: the order names the look it came from.

## The buttons under the panel

121 x 32 px, at y 582 at the reference size, and as far from the window's lower edge in a larger
one. Analyze is at x 330, Past cleans at x 461 once there is an earlier clean, Run Cleaner at x 877,
which keeps its distance from the right edge. While something is under way Analyze's place has
Cancel (nothing was changed yet) or Stop: a clean, an undo and a deletion each end after what they are
at. Pressed, it is off and the first line says "Stopping..." until the answer is there. For half a
second after it, Analyze in its place takes no press: it was meant for Stop. The others are
off meanwhile, and the boxes in the list can't be ticked.

## The question

The shared box (`crates/app/src/pages/dialog.rs`): 600 px wide, as high as its words, 480 px at
most, 16 px from the window's edges in a small one. Then its words scroll; title and buttons stay.
The window behind it is dimmed. It is closed in the same frame as its answer. For half a second after
it opens, or after its title or button has changed, no click presses anything in it: the second click of
a double-click would answer what nobody has read.

| Line | When |
|---|---|
| Goes | first, how many items, and "Show the files"; at the end a line for each item |
| Keep them, so you can undo. | always, "it" for one file; a choice only with deleting for good |
| Delete them now. | only then, never chosen beforehand |
| You lose | everything, by its name |
| Stays | one for each running program, with its files and their size; "Look again" makes the question new |
| Stays | one for each reason, four at most, "and 2 more reasons" opens the rest |
| Also | files that no item listed and that go all the same, as they belong to a database: Analyze doesn't count them |
| Later | more files than can be kept at once: how many go now |
| Later | the look ended before it had seen everything: there may be more |
| Also | registry entries, whose backup is kept |
| Also | folders that are removed, as they are empty |
| Goes | the same with "Delete them now": no backup stays |

A choice's circle or box has an outline of at least 3:1 (`choice_border`).

## The panel

Its first line is bold, at x 345 and y 116; a line every 18 px, broken where it has to. Its buttons
are 24 px high and 8 px apart; one that can't be used now is there, but off, and Tab passes over it.
A dim line above them says what they do or what they wait for, as text a screen reader has too.
Tables start under them and are the shared one (`pages/table.rs`), rows 18 px high.

| State | `MCL_CLEAN_DEMO` | What it shows |
|---|---|---|
| Asking | `question`, `delete-now`, `one`, `registry`, `too-many`, `long`, `background` | the question |
| Nothing to clean | `nothing`, `only-background`, `full` | why; "Look again" for a running program, "Past cleans" when no more files can be kept. Beside a running program it says that the other ticked items have nothing |
| Finding the applications | `finding` | that they are looked for |
| Looking | `checking` | the bar, the item, how many are done of all: files and registry entries together, as the engine counts them, so neither is named |
| Cleaning | `cleaning` | the same |
| Not done | `failed` | why, that nothing was changed, and "Try again" where that can help |
| Result | `result`, `deleted`, `deleted-partly`, `delete-now-stopped`, `stopped`, `broke`, `all-skipped`, `clean-unsettled`, `background-result` | what went, what stayed, how many files weren't looked at any more, Undo and (with the switch) "Delete for good now", then the items with their icons from the list and the reasons behind their names |
| Files | `files`, `question-files` | each file, its size, what became of it, its folder |
| Past cleans | `past`, `past-selected`, `past-registry` | date, files, size, registry entries and state of each. Undo and (with the switch) "Delete for good now" are always above the list, off until a clean that still keeps something is selected; then the line above says what deleting frees, or without it what is still kept |
| The second question | `delete-kept`, with the switch | the number of files, and of cleans when there are several, the date and size of each clean, what it frees, that it can't be undone |
| Deleted for good | `delete-partly`, `delete-unsure`, with the switch | how many are gone, and a line for each reason something is still there, with whether it can be undone |
| Putting back, deleting | `putting-back`, `deleting` (with the switch) | the bar, how many are done of all |
| Stopped | `undo-stopped`, `delete-stopped` (with the switch) | what was done, and that the rest wasn't begun: it is still kept, and can be undone |
| After an undo | `put-back`, `cut`, `cut-many`, `undo-refused` | how many are back, and a line for each reason a file stays kept |
| Not undone | `undo-failed` | why, and that nothing was changed; the list stays usable |
| Not finished | `clean-unfinished`, `undo-unfinished` | that it couldn't be finished, and why, above the list, which is read again. Never that nothing was changed, and no "Try again" |
| The list can't be read | `list-unread` | what was done stays said, then why; no order until Past cleans has read it again |

With several cleans selected, both buttons are for all of them that still keep files.

"Put back anyway" is there only for a file that an earlier undo was cut off in, when its kept copy
is whole (`cut`). It asks first, as what was written there since is replaced, and names every file,
however many (`cut-many`): the box scrolls. Exactly those are ordered, and the engine looks at each
again right before. Any other newer file stays, and the person can move it away and undo again.

A partly undone clean counts only what it still keeps: that is what a deletion names and frees.

## After a crash or a power cut

The next start of Mister Cleaner says it once in the [notice bar](notice-bar.md), above whatever section is open. It
never opens a section by itself and never asks over the window.

| Found | `MCL_CLEAN_DEMO` | Buttons beside Close |
|---|---|---|
| A clean was cut off: how many files and registry entries had been cleaned, and that they are still kept | `start-clean` | Undo, if there were any |
| An undo was cut off: how many files and registry entries are back | `start-undo` | Go on |
| A deletion for good was cut off, and is finished for this clean now | `start-deletion` | none |
| The same, but the start couldn't finish it either, as a program has a file open: so many couldn't be deleted yet, and can't be undone any more | `start-deletion-stuck` | Past cleans |
| A clean was cut off in the middle of a registry key: it was left half done, and its backup is kept | `start-half` | Undo, which leaves that key |
| A deletion for good was cut off with more to do: a start finishes only the part that was under way. How much is gone, and how much is still kept | `start-deletion-cut` | Past cleans |
| The list of the kept files is damaged | `start-damage` | Past cleans |
| A newer Mister Cleaner wrote that list | `start-newer` | none |

The start says only what the engine's record proves. That has steps and no orders: an undo or a deletion
that was cut off between two steps, or between two cleans, isn't told (`start-untold`). The list of
earlier cleans has the true numbers of each, what is done and what is still kept, and goes on from
there.

Files that aren't as Mister Cleaner left them are counted in a last sentence; they weren't touched.
A button leads to Custom Clean. While something is under way there, or a question is open, also one
that nobody sees from another section, the button is off, the notice says why, and Close still works.
When the list of cleans couldn't be read it shows the list, which is asked for again, and the notice
stays. An order for the same clean, wherever it came from, takes the notice away once it was carried
out; one that never started doesn't.

The window can be closed at any time. A clean, an undo or a deletion is stopped first, the page says
"Stopping, then Mister Cleaner closes...", and the window closes when it has ended. Closed again after
ten seconds of that, it closes at once. After ten seconds the page says so. It waits in the same
way for what the start itself still settles. Which of a crash, a power cut or a forced end cut something
off isn't recorded, so the notice names all three. Signing out of Windows stops the order too, and
when Windows calls the shutdown off, it has ended as a stopped one.

A clean with "Delete them now" keeps everything until it is through and deletes only then. Cut off
before that, it is told as any clean, and can be undone; cut off after, as a deletion.

## Keys and screen readers

- The question is a dialog named by its title and described by its lines. Tab stays inside; Escape,
  Cancel and the cross close it, and the keys are back where they were.
- Enter or a double-click opens an item's or a clean's files. Backspace and Alt+Left go back.
- The panel's first line is read when it changes. Progress is a progress bar with its value, read at
  each quarter, never for each file.
- Each answer's words are a paragraph of their own under its circle, as a description reaches no
  reader on Windows 7 and 8.1.
- Every button and row has its words as its name; one that is off is found, as off.

# Run Cleaner and Past cleans

What Custom Clean shows when it cleans: the question, how far it is, the result, and the earlier
cleans. The place of the buttons is the reference's; the rest is our own design, in the app's
palette, light and dark. Code: `crates/app/src/pages/custom/` (`question.rs`, `clean.rs`,
`past.rs`), the words in `crates/app/src/cleaning/clean/words.rs`.

No build people get can clean yet: there Run Cleaner is off and says so, and Past cleans isn't
shown. A development build shows each state below with made-up files when `MCL_CLEAN_DEMO` has its
name.

## Rules

- Run Cleaner always looks first and always asks. No setting takes the question away.
- The number in the title and on the button is what will be tried, and "You lose" comes from the
  same plan. What stays is in neither.
- "Freed" is said only of files that are deleted. Kept files are "kept": no space is free yet.
- What stayed adds up: the first line of a result has the files left for running programs and those
  its rows name, together.
- Mister Cleaner never closes or touches a program. One with a window is called open, and the
  person is asked to close it. One without a window (Edge for a while after its last one closed) is
  "still running in the background", never open.
- What can't be undone asks every time, names the number of files, and isn't done by Enter alone.

## The buttons under the panel

121 x 32 px, at y 582 at the reference size, and as far from the window's lower edge in a larger
one. Analyze is at x 330, Past cleans at x 461 once there is an earlier clean, Run Cleaner at x 877,
which keeps its distance from the right edge. While something is under way Analyze's place has
Cancel (nothing was changed yet) or Stop (it ends after the file it is at); an undo and a deletion
can't be stopped. The others are off meanwhile, and the boxes in the list can't be ticked.

## The question

The shared box (`crates/app/src/pages/dialog.rs`): 600 px wide, as high as its words, 480 px at
most, 16 px from the window's edges in a small one. Then its words scroll; title and buttons stay.
The window behind it is dimmed. It is closed in the same frame as its answer.

| Line | When |
|---|---|
| Keep them for 7 days, so you can undo. | always; a choice only when the engine can also delete at once |
| Delete them now. | only then, with "Remember my choice", which sets the answer chosen beforehand |
| You lose | the first two by name, "and 4 more" opens the rest |
| Stays | one for each running program, with its files and their size; "Look again" makes the question new |
| Stays | one for each reason, four at most, "and 2 more reasons" opens the rest |
| Later | more files than can be kept at once: how many go now |
| Also | registry entries, whose backup is kept |

A choice's circle or box has an outline of at least 3:1 (`choice_border`).

## The panel

Its first line is bold, at x 345 and y 116; a line every 18 px, broken where it has to. Its buttons
are 24 px high and 8 px apart, with a dim note beside them. Tables start under them and are the
shared one (`pages/table.rs`), rows 18 px high.

| State | `MCL_CLEAN_DEMO` | What it shows |
|---|---|---|
| Asking | `question`, `delete-now`, `one`, `registry`, `too-many`, `long`, `background` | the question |
| Nothing to clean | `nothing`, `only-background`, `full` | why; "Look again" for a running program, "Past cleans" when no more files can be kept. Beside a running program it says that the other ticked items have nothing |
| Looking | `checking` | the bar, the item, files done of all |
| Cleaning | `cleaning` | the same, and how many stayed so far |
| Not done | `failed` | why, that nothing was changed, and "Try again" where that can help |
| Result | `result`, `deleted`, `stopped`, `broke`, `background-result` | what went, what stayed, Undo and "Delete for good now", then the items with the reasons behind their names |
| Files | `files` | each file, its size, what became of it, its folder |
| Past cleans | `past`, `past-selected` | date, files, size and state of each. With a clean selected that still keeps files: the buttons Undo and "Delete for good now" above the list, and what that frees |
| The second question | `delete-kept` | the number of files, what it frees, that it can't be undone |
| Putting back | `putting-back` | the bar, files done of all |
| After an undo | `put-back`, `cut` | how many are back, and a line for each reason a file stays kept |

"Put back anyway" is there only for a file that an earlier undo was cut off in, when its kept copy
is whole (`cut`). It asks first, as what was written there since is replaced. Any other newer file
stays, and the person can move it away and undo again.

A partly undone clean counts only what it still keeps: that is what a deletion names and frees.

## After a crash or a power cut

The next start says it once in the [notice bar](notice-bar.md), above whatever section is open. It
never opens a section by itself and never asks over the window.

| Found | `MCL_CLEAN_DEMO` | Buttons beside Close |
|---|---|---|
| A clean was cut off: how many files had been cleaned | `start-clean` | Undo, if there were any |
| An undo was cut off: how many files are back | `start-undo` | Go on |
| A deletion for good was cut off, and is finished now | `start-deletion` | none |
| The list of the kept files is damaged | `start-damage` | Past cleans |

Files that aren't as Mister Cleaner left them are counted in a last sentence; they weren't touched.
A button leads to Custom Clean. While another order is under way there it orders nothing, and the
notice stays. An order for the same clean, wherever it came from, takes the notice away.

## Keys and screen readers

- The question is a dialog named by its title and described by its lines. Tab stays inside; Escape,
  Cancel and the cross close it, and the keys are back where they were.
- Enter or a double-click opens an item's or a clean's files. Backspace and Alt+Left go back.
- The panel's first line is read when it changes. Progress is a progress bar with its value, read at
  each quarter, never for each file.
- Every button and row has its words as its name.

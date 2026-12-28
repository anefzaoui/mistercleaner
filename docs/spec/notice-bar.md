# The notice bar

Ours: the reference has no such bar. It says what a person has to know about Mister Cleaner's own
data, above the open section, and is there only when there is something to say. Code:
`crates/app/src/notice.rs`; what it says: `prefs.rs` (the settings), `startup.rs` (the data
folder, and crash reports that are off) and `instance.rs` (another version was started).

- **Place.** Across the top of the content area. The page starts at the bar's lower edge and keeps
  its measured positions from there; without a notice every page is pixel for pixel what it was.
- **Size.** 6 px above and below its content, which is the text (Tahoma 11 px, a line every 14 px)
  or its two buttons' height, 48 px, if that is more. At most five lines, 82 px in all: what the
  default window has over the reference screen, so no page is cut off. A longer text ends by saying
  that the log has the rest. What the first button does is said on a line of its own under the
  text, and is never cut off.
- **Buttons.** At the right, 156 x 22 px, 4 px apart: what can be done about it in the action
  colour, if anything, then Close.
- **Colours.** The accent's light tint (`tint`), the theme's text, a 1 px line below in the border
  colour.
- **One at a time.** The next notice shows when the first is closed. One goes before those that
  wait: that another version of Mister Cleaner was started, as it answers what the person just did
  (`MCL_SETTINGS_BAR=version` shows it in a test copy).
- **Keyboard and screen readers.** Tab reaches its buttons after the sidebar and before the page.
  The text is one label, read out when it appears.

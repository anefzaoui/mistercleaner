# Tools > Browser Plugins

The browsers' extensions, as `crates/app/src/pages/tools/plugins.rs` draws them
([#23](https://github.com/anefzaoui/mistercleaner/issues/23)). What is read, and from where, is in
`crates/plugins`. Pixels are client-area pixels at 100 % display scale, in a client area of
1008 x 669.

## Layout

The strip, the frame, the table and the buttons are [Startup](startup.md)'s, but for these:

- **The tabs:** one for each browser found, 36 px high, as wide as its icon and name need: 14 px, the
  browser's own icon (16 px), 7 px, the name, 14 px. Tabs that don't fit go on another line, and
  the list starts lower. Their order is fixed: the well-known browsers
  first, Internet Explorer last. Of two installations with one name, the Store app says so ("Firefox
  (Store app)"), others get a number.
- **The button beside the list:** 119 x 33 at x 879, y 103. Under it, from y 146, why nothing is
  switched here and what the button does.
- **Internet Explorer's tab** has Enable, Disable and Delete instead, all off, with the reason.

## What is listed

| Browser | Profiles | Extensions |
|---|---|---|
| Chrome, Edge, Brave, Opera, Vivaldi and others built on Chromium | the folders in `User Data` with a `Preferences`, named by `Local State` | `extensions.settings` in `Secure Preferences` and `Preferences`, and each one's `manifest.json` with its `_locales` |
| Firefox and its relatives | `profiles.ini` and the folders in `Profiles` | `extensions.json` |
| Internet Explorer, on Windows 7 to 8.1 | none | its helper objects, toolbars and buttons in the registry |

- Which browsers there are comes from the definitions Custom Clean uses (`crates/cleaners`).
- **Name** is in Windows' display language when the extension has it, else in its own.
- **Added by** says who added it: you, a policy, a program, the browser, a folder (a developer's),
  or Unknown when the browser's record doesn't say.
- **Publisher** is what the extension says of itself, or the company its program file names. Nobody
  checked it.
- **The icon** is the extension's own; when it names none that can be read, our drawing for a program.
  An icon that is a drawing (SVG) isn't read yet.
- Hidden parts of a browser, themes, languages and dictionaries aren't listed.

The files can be written by any program, so nothing in them is trusted. Only paths on this PC's drives
are read, no link below a browser's folder is followed but the one a whole `Profiles` or `User Data` was
moved behind, each file has a size limit, and every text
is made fit for one line. A file that is broken, locked, too large or not understood is named in the
strip, and so is a folder or registry key that can't be looked at; the rest is listed all the same.

## Why nothing is switched here

- **Chromium** signs its list of extensions on Windows and doesn't accept a change from outside. The
  button opens the browser and copies the address of its extensions page: Chromium refuses that
  address when another program gives it.
- **Firefox** keeps its list for itself, and promises nothing about a change from outside. The button
  opens its page, `about:addons`.
- **Internet Explorer's** own record can be switched and undone exactly. That comes later
  (`SWITCH_PLUGINS` in `crates/app/src/abilities.rs`).

The browser is started as the desktop's own user, never as administrator, and only on a click.

## Deliberate differences

- No Enable, Disable or Delete for Chromium browsers and Firefox, for the reasons above.
- The columns Version, Profile and Added by.
- Extensions that are off are drawn in the quieter ink.

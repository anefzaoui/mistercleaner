# Review checklist

What to check in a change, by what its diff touches. Check only the items a diff triggers. The
reviewer reads this file from `main`, never from the change under review. A change to this file,
CI workflows, tests or the verify skill (`.claude/skills/verify`) is reviewed against `main`'s
copy, and more strictly.

An item is added when the same kind of miss has shown up in two changes and can be seen from a
diff. Items that stop earning their place are removed.

## Every change

- [ ] It was run the way a user runs it, as the verify skill says, and the change says how
      (`Verified:`) and what wasn't (`Not verified:`).
- [ ] ROADMAP.md moves its item; notes/REQUESTS.md has the request.
- [ ] The review and the merge are for the same commit.

## Clean room

- **Triggered by:** any new icon, image, text, colour table or layout value.
  - [ ] Nothing was copied from a Piriform product's files: icons are drawn by us (code or our
        own SVG), texts are ours beyond short functional labels, values come from our measured
        spec (docs/spec/), and no screenshot of a reference product is in the diff.

## The UI

- **Triggered by:** a window, section, sub-page, control size, colour or font.
  - [ ] Checked side by side with the reference screen at 100 % scale (verify skill §3): no
        unexplained pixel difference in the changed area.

## System changes

- **Triggered by:** code that deletes files, writes the registry, changes services, tasks,
  startup items, apps or settings.
  - [ ] It previews before acting, can be undone (backup or restore point), touches only what the
        preview listed, and was run in a VM only, never on the maintainer's PC.
- **Triggered by:** code adapted from a debloater script or other project.
  - [ ] Its licence is GPL-3.0-compatible and ATTRIBUTION.md names its source.

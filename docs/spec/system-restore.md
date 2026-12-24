# Tools > System Restore

The restore points and the drives they protect, as `crates/app/src/pages/tools/restore.rs` draws them
([#25](https://github.com/anefzaoui/mistercleaner/issues/25)). The page has no measured reference
screen: it takes the strip, the frame, the table and the column of buttons of [Startup](startup.md).
Pixels are client-area pixels at 100 % display scale, in a client area of 1008 x 669.

## Layout

- **The strip:** how many points there are and when the newest was made, or how the last act ended.
- **The points:** a frame from (267, 103) to (869, 442); in a higher window it stretches.
- **The drives:** a title at y 450, a frame from (267, 468) to (869, 598), a line under it.
- **The buttons:** 119 x 33 at x 879: Create, Remove and Restore at y 103, 141 and 179, the reasons
  under them; Ask Windows at y 584, only while something takes administrator rights to read.

## What is listed

| What | Where it is read | Administrator rights |
|---|---|---|
| The points | WMI, `SystemRestore` in `ROOT\DEFAULT` | needed |
| A drive's protection | the registry's list of protected volumes, `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients`, and the policy `DisableSR` | expected not to be needed |
| The room | WMI, `Win32_ShadowStorage` | needed |

- It is read when the page opens, after an act and with F5; not each time the window is used again,
  since asking a drive can wake a sleeping disk.
- The points come in the order of their numbers, the newest first. The date is the PC's local time; one
  that is no date shows as "Not known", and the point stays in the list.
- Without the rights an empty answer is never shown as "no restore points".
- Microsoft doesn't document the list of protected volumes: an answer that isn't clear shows as "Not
  known".
- The room counts all shadow copies of a drive. The bar is the share of the limit, or of the drive when
  there is no limit.
- Only fixed NTFS drives with a letter or a folder are listed.

## The acts

- **Restore** opens Windows' own System Restore (`rstrui.exe`, by its full path) as the desktop's user;
  Windows asks for the rights itself.
- **Create** and **Remove** are off (`MAKE_RESTORE_POINT` and `REMOVE_RESTORE_POINT` in
  `abilities.rs`), and the code that starts them asks the same constants.
- **The newest point can never be removed**, and the page says why. The newest is the one with the
  highest number. The list is read again right before a removal: a point that became the newest, that
  changed, or a list that isn't whole, and nothing is removed.
- A removal has no way back, so it isn't in the change engine's journal; its question says so.

## Before the acts are switched on

- A removal goes through the change engine's restore point helper, with its COM security, a time limit
  and its lock (`TURN_NAME`): today it would run in the app's own process.
- Both acts are tried on Windows 7, 10 and 11 in test machines, and there it is looked up what WMI
  answers without administrator rights and what the list of protected volumes holds.

## States for pictures

`MCL_TOOLS_DEMO` = `1`, `none`, `off`, `policy`, `rights`, `failed`, `server`, `many`, `dates`,
`reading`, `late`, `ask-make`, `ask-remove` (debug and `dev` builds): all of them made up.

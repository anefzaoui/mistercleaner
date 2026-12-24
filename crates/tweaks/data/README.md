# How a tweak is written

One file per area (`<area>.toml`), one `[[tweak]]` per tweak. The program and its tests read them with
the same strict reader (`crates/tweaks/src/read.rs`): an unknown field, a missing one or a broken rule
below fails the build's tests, with the file, the tweak and the reason. What belongs where is agreed in
[docs/debloat.md](../../../docs/debloat.md).

## A complete example

This entry shows every field. It is an example, not a tweak that is offered: the names in it are made up.

```toml
[[tweak]]
id = "example-boat-reports"
name = "Turn off boat reports"
does = "Windows no longer sends a report about your boats."
loses = "The Boats app can't suggest a harbour any more."
warning = "Boat clubs may ask for these reports."
page = "privacy"
group = "Diagnostic data"
words = ["telemetry", "harbour"]
kind = "confirm"
level = "careful"
after = "sign-out"
admin = true
settings = "ms-settings:privacy-feedback"
windows = [
    { from = 10240, to = 19045, proof = "https://learn.microsoft.com/example" },
    { from = 22000, editions = ["pro", "enterprise", "education"], proof = "tried: Windows 11 Pro 24H2" },
    { from = 22000, editions = ["home"], proof = "to check: no page says whether Home reads the policy" },
]
source = [
    { url = "https://learn.microsoft.com/example", licence = "facts" },
    { url = "https://github.com/someone/some-debloater", licence = "MIT" },
]
decided-by = [{ key = 'HKLM\SOFTWARE\Policies\Example\Boats', name = "AllowReports" }]

[[tweak.registry]]
key = 'HKCU\Software\Example\Boats'
name = "SendReports"
kind = "dword"
on = 0
off = "not there"
also-off = [1]

[[tweak.registry]]
key = 'HKLM\SOFTWARE\Policies\Example\Boats\Harbour'
name = "DisableSuggestions"
kind = "dword"
on = 1
off = "not there"
policy = true
from = 22000

[[tweak.service]]
name = "BoatSvc"
on = "disabled"
off = "automatic-delayed"
also-off = ["automatic"]

[[tweak.task]]
path = '\Example\Boats\Send report'
on = "disabled"
off = "enabled"
```

## The tweak

| Field | Needed | What it holds |
|---|---|---|
| `id` | yes | 3 to 60 lower-case letters, digits and single dashes. No other tweak in any file has it, and it never changes once released |
| `name` | yes | What is so when the switch is on ("Turn off ...", "Show ..."). 60 characters at most, no full stop |
| `does` | yes | One plain sentence: what it does. 200 characters at most |
| `loses` | yes | A sentence on what one loses. If it is nothing, say so: "Nothing you would notice." |
| `warning` | see below | A sentence or two shown before the switch, 300 characters at most |
| `page` | yes | `privacy`, `ai`, `programs`, `updates`, `performance`, `services`, `network`, `security`, `taskbar`, `explorer` or `desktop` |
| `group` | yes | One of the page's groups, listed at the end |
| `words` | no | More words the search finds it by. The name, the sentences and the values' names are searched anyway |
| `kind` | no | `switch` (when left out), `confirm` (asks its `warning` as a question first) or `protection` |
| `level` | yes | `safe`: nothing stops working. `careful`: something some people use stops or looks different. `expert`: only for someone who knows the setting |
| `after` | yes | When it shows: `nothing` (at once), `explorer` (Explorer started again), `sign-out`, `restart` |
| `admin` | yes | Whether it needs an administrator's rights. The reader works it out too and says when it differs: `HKLM`, every policy key (also under `HKCU`), services and tasks need them |
| `settings` | no | Windows' own page for it, `ms-settings:...` |
| `windows` | yes | The Windows it is for, at least one range |
| `source` | yes | Where it was learned, at least one |
| `decided-by` | no | Policy values that decide this setting instead while they are there. They are only read: one that is there makes the state "set by a policy". Under a policy key, or Windows' copy of an organisation's (`HKLM\SOFTWARE\Microsoft\PolicyManager\current\...`). Never a value the tweak sets itself |

**On is always the tweak**, not the Windows feature: "Turn off the advertising ID" is on when the
advertising ID is off.

### `windows`

`from` is the first build, `to` the last (left out: every later one). `editions` is any of `home`, `pro`,
`enterprise` (also LTSC, IoT and Windows 7 Ultimate) and `education`; left out: all. Two ranges never hold
the same build for the same edition. Every range has a `proof`, one of:

- the address of Microsoft's page that says it works there;
- `"tried: <which Windows>"`, for a run on a test machine;
- `"to check: <what is missing>"`. Such a range counts for nobody, and a tweak with no other isn't
  shown. Never guess: this is the right answer when no page says so.

| Windows | Build | Windows | Build |
|---|---|---|---|
| 7 SP1 | 7601 | 10 2004, 20H2, 21H1, 21H2, 22H2 | 19041 to 19045 |
| 8.1 | 9600 | 11 21H2 | 22000 |
| 10 1507, 1511, 1607 | 10240, 10586, 14393 | 11 22H2, 23H2 | 22621, 22631 |
| 10 1703, 1709 | 15063, 16299 | 11 24H2, 25H2 | 26100, 26200 |
| 10 1803, 1809 | 17134, 17763 | 11 26H2 | 26300 |
| 10 1903, 1909 | 18362, 18363 | | |

### `source`

`licence = "facts"` when only facts were read there (which value does what): no text, code or list was
copied, whatever the page's own licence. When data or words were adapted, the licence's SPDX name
(`MIT`, `GPL-3.0-or-later`, `Apache-2.0`, `BSD-3-Clause`, `CC0-1.0` and the others in `read.rs`), and a
row in [ATTRIBUTION.md](../../../ATTRIBUTION.md) in the same change, with the project's address.

## The steps

A tweak has at least one step, of any of the three kinds. Each may have `from` and `to`, builds as above,
when it is only for some of the tweak's Windows: so one tweak can have another default on another Windows.

`off` is what **Windows has by default** on a fresh installation, never what a PC you looked at had.

### `[[tweak.registry]]`

| Field | What it holds |
|---|---|
| `key` | In full, in single quotes: `'HKLM\...'` or `'HKCU\...'`. Not `HKCR`, not `WOW6432Node`, not `ControlSet001` |
| `name` | The value's name; `""` is the key's default value |
| `kind` | `dword`, `qword` (numbers, also `0x1F`), `text`, `expandable` (texts), `list` (a list of texts), `binary` (`"90 12 03"`) |
| `on`, `off` | The value, or `"not there"`. `off` may also be `"key not there"`: switching off then removes the whole key, only for a class of the person's own (`HKCU\Software\Classes\...\...`) that nothing but the tweak puts there. No step, of this tweak or another, sets anything else in that key, and on a PC where it holds more it stays |
| `also-on`, `also-off` | Other values that mean the same, such as the 1 that Windows' own Settings page writes. Without them the state would be "changed by something else" |
| `policy` | `true` for a key under `Software\Policies` or `...\CurrentVersion\Policies`, else left out. The reader checks it |
| `view32` | `true` for the 32-bit programs' copy of the key |

A value of which only some bits are the setting can't be written this way. Leave such a tweak out.

### `[[tweak.service]]` and `[[tweak.task]]`

A service has its own name (`sc query`'s, not the one shown) and `on` and `off`, each `automatic`,
`automatic-delayed`, `manual` or `disabled`, with `also-on` and `also-off`. A task has its full `path`
and `on` and `off`, `enabled` or `disabled`. One that isn't on a PC is passed over. A service's start is
never set through the registry.

## Protections

Mister Cleaner never turns a protection off. The reader refuses a tweak that changes a service or a task
of Defender, the firewall, Windows Update and the like, or a value that turns one off (`EnableLUA`,
`DisableAntiSpyware`, `EnableSmartScreen` and others: the list is `crates/tweaks/src/guarded.rs`).
Anything else in a protection's keys needs a `warning`, which the page shows before the switch. The list
isn't complete: when a tweak makes a PC less safe or delays security updates and the reader says nothing,
it is still not offered.

`kind = "protection"` is the other way round: on is the protection being on, `off` is it being turned off.
The page shows it and can turn it on. It has no way to turn it off. The reader checks the direction: each
step is one whose safe side `guarded.rs` knows, `on` protects, and every value that protects as well is in
`also-on`, so that a PC that has more is never brought down. A protection it doesn't know is added there
first, with its safe side.

## One owner for each setting

Two tweaks never set the same value, service or task, in any file. If another area has it, leave it there.

## The groups

The pages Apps and Windows Components aren't here: they list what is on the PC, and hold no tweak.

| Page | Groups |
|---|---|
| `privacy` | Diagnostic data; Ads and tips; Activity history; Search and Bing; Location; Speech and typing; What apps may use; Account and sync |
| `ai` | Copilot; Recall and Click to Do; AI parts of Windows; AI inside apps |
| `programs` | Microsoft Edge; Other browsers; Office; Developer tools; Graphics drivers |
| `updates` | Pause; Restarts and notices; Which updates and when; Drivers; Sharing downloads; Windows Insider; Automatic installation |
| `performance` | Power and start-up; Visual effects; Games and graphics; Background work; Storage |
| `services` | Services; Scheduled tasks |
| `network` | DNS; Block lists; Sharing and discovery; IP settings |
| `security` | Windows; Network; Remote access; Drives and devices; Protections |
| `taskbar` | Taskbar; Clock and tray; Start menu; Notifications |
| `explorer` | Files and folders; Navigation pane; Right-click menu; Default apps and file types |
| `desktop` | Icons and wallpaper; Window snapping; Mouse; Keyboard and touch; Lock and sign-in screen; Sounds; Messages |

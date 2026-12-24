# Translations

How Mister Cleaner's texts get into other languages: the files, how to translate one, how to check
it, and how to move a page that isn't there yet ([#45](https://github.com/anefzaoui/mistercleaner/issues/45)).

Today two places go through the files: Options and the bottom bar. Every other page still writes its
texts directly in the code. French and Arabic are prepared for those two places by a machine and are
**not offered**: a language appears in Options once a speaker has read its file.

## The files

`crates/language/languages/` has one text file for each language, `fr.tsv`, `ar.tsv`…, named by the
language's code. No Rust is needed to change one. They are built into the program.

Each row has three columns with a tab between them: a context (often empty), the English text, the
translation.

```text
	Check for updates	Rechercher des mises à jour
options	Settings	Paramètres
@plural	{n} byte|{n} bytes	{n} octet|{n} octets|{n} octets
@id	language.name	Français
```

- `{name}` in braces is a place the program fills. Keep each one, spelled the same; put it where
  the sentence needs it.
- The context tells two uses of one English word apart: `options` is the name of a page of Options.
- An `@plural` row has the two English forms, then every form your language has, in the order
  zero, one, two, few, many, other, leaving out the ones it doesn't have. French has three, Arabic six.
- `@id language.name` is the language's name in itself, as its button in Options shows it.
- `\n`, `\t` and `\\` stand for a new line, a tab and a backslash.
- A line that starts with `#` isn't shown. `#? ` marks a text that waits for its translation; it
  shows in English until then.
- `en.tsv` is made by the tool from the code. Read it for the notes on each text (`#.`); don't
  change it.

Names of files, folders, registry keys, programs and Windows' own commands stay as they are. The crash
report, the log and the change journal are always in English: whoever helps has to read them.

Numbers, sizes, percent and dates aren't in the files: they are written as the language and Windows'
region write them.

## Translating

1. Fill in the third column. For a waiting row, remove the `#? ` and add a tab and the translation.
2. Run `cargo run -p mcl-language --features tools --example texts -- check`. It names each row that is missing, left
   over or has a place that differs. Without Rust, open the pull request: its checks run the same.
3. Look at it. In a debug build `MCL_LANGUAGE=fr` shows the program in that language, offered or not, and puts
   every language in Options.

**A new language** starts as a copy of another file's heading with its own `@id language.name` row
and the line `# Not reviewed by a speaker`. Add it to `FILES` in `crates/language/src/lib.rs`, by code, and
run the tool with `update`: it lists every text as waiting.

**Offering a language.** When someone who speaks it has read the whole file in the program, they
replace `# Not reviewed by a speaker` with `# Reviewed by: <name>`. That line alone puts the language in
Options, and "Follow Windows" uses it. Before the first language is offered:

- more pages have to be moved, or most of the window stays English;
- a right-to-left language also needs the window mirrored: today only its texts run from
  right to left;
- the crash report window's own texts have to be moved, its report left in English;
- the program has to be seen in it on Windows 7, whose fonts are fewer.

## Moving a page

`cargo run -p mcl-language --features tools --example texts -- count` counts the texts still written directly, file by file
(an estimate: it takes for a text what has a space or a capital letter). With part of a file's name it
lists them.

1. Move one page in one pull request, and only while no other one changes it.
2. Put `use mcl_language::t;` in the file and `t("…")` around each text people read. Then:

   | The text | Write |
   |---|---|
   | has a value in it | `fill(t("Version {version} is available"), &[("version", &v)])`, never `format!` |
   | counts something | `tn(n, "{n} file", "{n} files")` |
   | is one English word with two uses | `tc("options", "Settings")` |
   | is in a `const` or a `static` | `mark("…")` there, `t(NAME)` where it is drawn |
   | is a number, a size, a share, a date | `integer`, `decimal`, `size`, `percent`, `date`, `date_time` |

3. Move whole sentences. Never build one from pieces: the order differs from language to language.
4. Leave alone: ids, file names, paths, registry keys, commands, log lines, and what a crash report holds.
5. Say what a short word is in a comment above it: `// For translators: the window's colours`.
6. A `t(NAME)` whose text has no `mark` is in no file: the app's tests stop at it. Run the tool with `update`. It writes `en.tsv` and lists the new texts as waiting in every other file.
7. Give the texts room: no fixed width a longer one leaves. `MCL_LANGUAGE=en-xa` shows a made-up language whose
   texts are 40 % longer, in brackets: a missing bracket is a cut text, plain English one that didn't
   go through the files. Add the page to the test `options_and_the_bottom_bar_hold_longer_texts`, or
   write its like.
8. A sort by name, a search and a test must not depend on the translated text.

## What the checks hold

In `crates/app/src/languages/tests.rs`, so that a change to any page runs them: every text of the code is in every file or
listed as waiting, no row is left over, no place differs, every letter of a language is in a font of
Windows it is drawn with, and only the program (`crates/app`) has the texts. The rest are
`crates/language`'s own tests.

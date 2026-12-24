# Releasing

How Mister Cleaner's version is set, and what a release changes. [GOVERNANCE.md](GOVERNANCE.md)
says who releases.

## One version, in one place

The version is written once, in one file, and everything else reads it: the program's "about" text
and `--version`, the package manifests, the installer, the docs. No other file holds a version of
its own; a test fails if one does.

Where that one place is depends on the stack. Write yours here:

| Stack | The one place | Read by the rest through |
|---|---|---|
| Node.js | `package.json` `version` | `require("./package.json").version`, `npm version` |
| Python | `pyproject.toml` `[project] version` | `importlib.metadata.version("name")` |
| .NET | `Directory.Build.props` `<Version>` | MSBuild properties, the assembly's version |
| Go | a `VERSION` file, or the git tag | `-ldflags "-X main.version=..."` at build time |
| C and C++ | `CMakeLists.txt` `project(... VERSION x.y.z)` | a generated `version.h` |
| Java | `gradle.properties` `version=` or the POM | the manifest's `Implementation-Version` |
| Rust | `Cargo.toml` `version` | `env!("CARGO_PKG_VERSION")` |
| Anything else | a `VERSION` file at the root | each build script reads it |

A monorepo with packages released on their own gives each package its one place, and says here
which packages share a version.

The version is `X.Y.Z` for a release (semantic versioning: a breaking change raises `X`, a feature
`Y`, a fix `Z`) and, if the project marks builds between releases, `X.Y.Z-pre.N` on the default
branch, where `X.Y.Z` is the next release. A pre-release version is never published as a release.

## Releasing X.Y.Z

1. A pull request "Version X.Y.Z":
   - the version set to `X.Y.Z` in its one place;
   - the changelog's new section, `## [X.Y.Z] - YYYY-MM-DD`, under `## [Unreleased]` in
     [CHANGELOG.md](CHANGELOG.md), made from the files in [changes/](changes/) (below), which the
     same pull request deletes;
   - [ROADMAP.md](ROADMAP.md): the version's items moved to done.
2. Once it is merged and verified, the tag `vX.Y.Z` on that commit. The release is built by CI from
   that tag, never on a personal computer, and its notes come from the version's changelog section.

### The changelog section from changes/

Each file in `changes/` is one section heading (`### Added`, `### Changed`, `### Deprecated`,
`### Removed`, `### Fixed`, `### Security`) and one entry. The version's section lists the
headings in that order, each with its entries, sorted by file name (rename a file to move its
entry). This prints them, ready to paste under the version's heading:

```sh
for s in Added Changed Deprecated Removed Fixed Security; do
  files=$(grep -l "^### $s\$" changes/*.md 2>/dev/null | sort)
  [ -n "$files" ] || continue
  printf '### %s\n\n' "$s"
  for f in $files; do awk 'seen; /^### /{seen=1}' "$f" | sed '/./,$!d'; done
  echo
done
```

Read the section through before merging: it is what users read.

## The installer

`tools/installer/build.py` makes it with Inno Setup 6, one for 64-bit and one for 32-bit Windows, from
the zips of `tools/release/build-zip.ps1`: the program people install is the checked one of the zip,
byte for byte. Compiling starts nothing and sends nothing.
Where Inno Setup is missing, its tests say that the script wasn't compiled; with `NEED_INNO_SETUP=1` they
fail instead.

- **Its id** is in `tools/installer/app-id.txt`: a GUID in capitals, without braces. The maintainer
  makes it once, before the first installer goes out, and it never changes: updates and the uninstaller
  find an installation by it. Until the file is there, only a draft can be made (`--draft`), which has an
  id, a folder and a file name of its own and is never given out.
- **Tried before it goes out**, in test machines only: install, update over an older version while Mister
  Cleaner is open, the program's own update, an older setup over a newer version, a folder that is refused,
  and removal, for this account and for everyone, on Windows 7 SP1 to 11 and with both
  programs. `tools/installer/footprint.ps1` writes down what is on the machine before the install, after
  it and after the removal; `tools/installer/footprint.py` compares two of these lists, and with `--clean`
  fails when the removal left anything.
- **Removing what Mister Cleaner saved** is the program's work (`mistercleaner --remove-kept`,
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)). While its constant in `crates/app/src/abilities.rs` is
  false, the uninstaller deletes none of it and says where it is.

## A test version

A test version is not a release. It is a copy of the default branch as it is that day, made so that
a few people can try it, and it differs from a release in all that makes one:

- its version is an `X.Y.Z-pre.N`, and each new test version gets the next `N`;
- it is built on a maintainer's computer, from a commit that is on the default branch, and its
  read-me names that commit;
- it isn't signed, and its read-me says so and what Windows shows because of it;
- it gets no tag and no release on GitHub, and the update check never offers it.

Its read-me also says what was tested and what wasn't. Where a test version is offered, and to whom,
is the maintainer's decision each time.

## Opening the next cycle

Right after the release, if the project marks builds between releases: a pull request that sets
the version to the next one's `-pre.1`. The changelog's `## [Unreleased]` stays where it is, and
the cycle's changes gather in `changes/` again.

# Builds the zips of a test version (RELEASING.md): the program for 64-bit and 32-bit Windows 7 SP1 to
# 11, each checked and packed with its read-me and licences, and their SHA256SUMS.txt.
#   tools/release/build-zip.ps1 -Out <folder> [-Arch x64] [-Draft]
# <folder>: outside the repository, empty or not there yet. In it: zips\ (what people get), symbols\
# (each program's .pdb, kept here to read their crash reports) and build\ (cargo's, to delete).
# Nothing is published, uploaded, signed or tagged. It stops at the first thing that is wrong.
# -Draft: to try it out, from any commit, with changes or not. Never for people: its read-me
# says it is a draft, and may be unfinished.
# Needs NASM on PATH for x86 (docs/windows-7.md) and Python 3.
param(
  [Parameter(Mandatory)][string]$Out,
  [ValidateSet("x64", "x86")][string[]]$Arch = @("x64", "x86"),
  [switch]$Draft
)
$ErrorActionPreference = "Stop"
$older = ""
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out).TrimEnd("\")
if ("$Out\".StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase)) { throw "-Out is inside the repository" }
if ((Test-Path -LiteralPath $Out) -and (Get-ChildItem -LiteralPath $Out -Force)) { throw "$Out isn't empty" }
# They change what is built (a crash report's lines, for one), and nothing would say so.
if ($set = @(Get-ChildItem env: | Where-Object { $_.Name -like "CARGO_PROFILE_*" } | ForEach-Object Name)) {
  throw "not while $($set -join ', ') is set: the program would be built otherwise than Cargo.toml says"
}

# The checkout is still $Commit, with nothing changed: what is packed is what was built. A draft may
# have changes.
function Assert-Checkout([string]$Commit) {
  $now = (& git rev-parse HEAD).Trim()
  Assert-Done "git"
  if ($now -ne $Commit) { throw "the checkout moved from $Commit to $now" }
  if (-not $Draft) {
    $changed = & git status --porcelain --untracked-files=normal
    Assert-Done "git status"
    if ($changed) { throw "the checkout has changes that aren't committed" }
  }
}

function Assert-Done([string]$What) { if ($LASTEXITCODE) { throw "$What failed ($LASTEXITCODE)" } }

Push-Location $root
$before = $env:CARGO_TARGET_DIR, $env:MCL_COMMIT
try {
  $commit = (& git rev-parse HEAD).Trim()
  Assert-Done "git"
  Assert-Checkout $commit
  if (-not $Draft) {
    & git fetch --quiet origin main
    Assert-Done "git fetch"
    & git merge-base --is-ancestor $commit origin/main
    if ($LASTEXITCODE) { throw "$commit isn't on main" }
    $newer = [int](& git rev-list --count "$commit..origin/main")
    Assert-Done "git rev-list"
    if ($newer) { $older = "$commit isn't main's newest: main has $newer more" }
  }
  $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
  if ($version -notmatch '^\d+\.\d+\.\d+-pre\.\d+$') { throw "$version is no test version (X.Y.Z-pre.N)" }

  $env:CARGO_TARGET_DIR = "$Out\build"
  # What a crash report says it was built from.
  $env:MCL_COMMIT = if ($Draft) { "$commit, a draft" } else { $commit }
  $more = @(if ($Draft) { "--draft" })
  New-Item -ItemType Directory -Force "$Out\symbols" | Out-Null
  $made = "$Out\build\zips"
  foreach ($a in $Arch) {
    $target = @{ x64 = "x86_64-win7-windows-msvc"; x86 = "i686-win7-windows-msvc" }[$a]
    & tools\win7\cargo.ps1 -Arch $a -ToShare build --release --locked -p mcl-app
    Assert-Done "the $a build"
    $built = "$Out\build\$target\release"
    # Kept first, by its commit too: two copies of one number don't share it.
    if (-not (Test-Path -LiteralPath "$built\mistercleaner.pdb")) { throw "the $a build left no mistercleaner.pdb" }
    $kept = "$Out\symbols\mistercleaner-$version-$a-$($commit.Substring(0, 12)).pdb"
    [IO.File]::Copy("$built\mistercleaner.pdb", $kept)
    # Starts on Windows 7: no import that system lacks.
    & python -I tools\ci\win7_imports.py check "$built\mistercleaner.exe"
    Assert-Done "the Windows 7 import check of $a"
    # Starts where nothing else is installed: from the start it needs only Windows' own libraries.
    & python -I tools\release\start_libraries.py "$built\mistercleaner.exe"
    Assert-Done "the check of the libraries $a needs from the start"
    & python -I tools\release\third_party.py --target $target --out "$Out\build\lists-$a"
    Assert-Done "the licence texts of $a"
    # Builds take long: somebody may have changed the checkout meanwhile.
    Assert-Checkout $commit
    & python -I tools\release\pack.py --exe "$built\mistercleaner.exe" --arch $a --version $version `
      --commit $commit --lists "$Out\build\lists-$a" --out $made @more
    Assert-Done "packing $a"
  }
  & python -I tools\release\pack.py --sums --out $made
  Assert-Done "the checksums"
  # Only now: a zip that lies there is one of a whole run.
  # (.NET's own move and copy: PowerShell's read [ ] in a folder's name, or fail on its short name.)
  [IO.Directory]::Move($made, "$Out\zips")
  if ($Draft) { Write-Warning "a draft: not for people" }
  if ($older) { Write-Warning $older }
} finally {
  $env:CARGO_TARGET_DIR, $env:MCL_COMMIT = $before
  Pop-Location
}

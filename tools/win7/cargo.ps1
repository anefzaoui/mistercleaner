# Cargo for Windows 7 SP1's build (docs/windows-7.md): Rust's win7 targets, x86_64-win7-windows-msvc
# (-Arch x64) or i686-win7-windows-msvc (-Arch x86), are tier 3: Rust ships no standard library for
# them, so it is built from source with the program (-Zbuild-std), which takes a nightly toolchain
# and its rust-src. The nightly is pinned (toolchain.txt) and moved on deliberately, as Mister
# Download Manager's is: a nightly has broken these targets before. The rest of the arguments are
# cargo's, e.g.
#   tools/win7/cargo.ps1 -Arch x64 build --release --locked -p mcl-app
#   tools/win7/cargo.ps1 -Arch x86 test --locked --workspace
# The toolchain is installed when missing (rustup, with rust-src only). .cargo/config.toml gives
# these targets their flags (the C runtime built in, windows-rs's errors without WinRT's).
# Day-to-day work and CI's main job stay on stable (rust-toolchain.toml): only this script and
# CI's windows-7 job use the nightly.
# -ToShare: for a program other people get. A program keeps the paths of its sources, for the place of
# a panic; with it they no longer start with this computer's folders (tools/release/private_paths.py
# checks the result).
# (A plain script, not an advanced one: cargo's -p would bind to PowerShell's own -PipelineVariable.
# For the same reason no parameter may start like one of cargo's short options.)
param([ValidateSet("x64", "x86")][string]$Arch = "x64", [switch]$ToShare)
$Cargo = @($args)
$ErrorActionPreference = "Stop"
$toolchain = (Get-Content (Join-Path $PSScriptRoot "toolchain.txt") -TotalCount 1).Trim()
$target = @{ x64 = "x86_64-win7-windows-msvc"; x86 = "i686-win7-windows-msvc" }[$Arch]
if (-not $Cargo) { throw "no cargo command (build, test, clippy...)" }
if ($toolchain -notmatch '^nightly-\d{4}-\d{2}-\d{2}$') { throw "toolchain.txt: not a dated nightly: $toolchain" }

# Installed (again) when missing; rustup adds rust-src to a toolchain installed without it.
$have = & rustup toolchain list | Where-Object { $_ -like "$toolchain-*" }
if (-not $have) {
  & rustup toolchain install $toolchain --profile minimal --component rust-src
} else {
  & rustup component add rust-src --toolchain $toolchain
}
if ($LASTEXITCODE) { throw "rustup couldn't install $toolchain with rust-src" }

$cl = $env:CL
$own = @("--target", $target, "-Zbuild-std=std,panic_abort")
if ($ToShare) {
  # With one of these cargo takes no flags from its configuration: neither the ones below nor the target's own.
  foreach ($name in "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS") {
    if (Test-Path "env:$name") { throw "-ToShare can't be used while $name is set: cargo would leave out this build's flags" }
  }
  $root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
  $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
  $built = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
  $sysroot = (& rustc "+$toolchain" --print sysroot).Trim()
  if ($LASTEXITCODE) { throw "rustc didn't say where $toolchain is" }
  # The last one that fits counts, so a folder inside another comes after it.
  $names = @("$root=mcl", "$built=build", "$cargoHome=cargo", "$sysroot=rust")
  # Joined by cargo to the flags .cargo/config.toml gives the target; RUSTFLAGS would replace those.
  $flags = ($names | ForEach-Object { "'--remap-path-prefix=$_'" }) + "'-Clink-arg=/PDBALTPATH:%_PDB%'"
  # The C code's own (AWS-LC's), which Rust's flags don't reach: Visual C++ reads CL. It takes the
  # folder's short name too, which AWS-LC's build uses for a path with a space in it. Code already
  # built isn't built again for this: start from an empty target folder.
  $short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($cargoHome).ShortPath
  $trim = (@($cargoHome, $short, $built) | Select-Object -Unique | ForEach-Object { "`"/d1trimfile:$_`"" }) -join " "
  $env:CL = "$trim $cl".Trim()
  $own += @("--config", "target.$target.rustflags=[$($flags -join ',')]")
}
# The command, then this script's own, then the rest of cargo's arguments.
$all = @("+$toolchain", $Cargo[0]) + $own + @($Cargo | Select-Object -Skip 1)
try { & cargo @all } finally { $env:CL = $cl }
exit $LASTEXITCODE

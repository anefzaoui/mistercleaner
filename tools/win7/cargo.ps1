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
# (A plain script, not an advanced one: cargo's -p would bind to PowerShell's own -PipelineVariable.)
param([ValidateSet("x64", "x86")][string]$Arch = "x64")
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

# The command, then the target and build-std, then the rest of cargo's arguments.
$all = @("+$toolchain", $Cargo[0], "--target", $target, "-Zbuild-std=std,panic_abort") + @($Cargo | Select-Object -Skip 1)
& cargo @all
exit $LASTEXITCODE

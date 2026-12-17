# Dot-source once per shell: `. tools/dev/env.ps1`. Puts cargo on PATH and, when the git-ignored
# tools/dev/local.ps1 exists, runs it for this machine's own settings (e.g. a CARGO_TARGET_DIR on
# another disk).
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ($env:Path -notlike "*$cargoBin*") { $env:Path = "$cargoBin;$env:Path" }
$local = Join-Path $PSScriptRoot 'local.ps1'
if (Test-Path $local) { . $local }

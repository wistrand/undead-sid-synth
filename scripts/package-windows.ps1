# Builds sid-vst3 and packages dist\UndeadSID-Windows-x64.zip.
# User-run on Windows x64 with the MSVC Rust toolchain.
$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$dist = Join-Path $root "dist"
$stage = Join-Path $dist "windows"
$archive = Join-Path $dist "UndeadSID-Windows-x64.zip"

Push-Location $root
try {
    cargo build --release --locked -p sid-vst3 @args
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
$bin = Join-Path $stage "UndeadSID.vst3\Contents\x86_64-win"
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item (Join-Path $target "release\sid_vst3.dll") (Join-Path $bin "UndeadSID.vst3")
Copy-Item (Join-Path $root "LICENSE"), (Join-Path $root "THIRD-PARTY-NOTICES.md") $stage
Copy-Item (Join-Path $root "docs\INSTALL.md") (Join-Path $stage "INSTALL.md")

if (Test-Path $archive) { Remove-Item -Force $archive }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $archive
$hash = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
"$hash  UndeadSID-Windows-x64.zip" | Set-Content -Encoding ascii "$archive.sha256"
Write-Output $archive

# Run after cargo build --locked --release -p rustify --bin Rustify
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$exe = Join-Path $target 'release/Rustify.exe'
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing $exe" }
$out = New-Item -ItemType Directory -Force -Path "$root/dist/overlay"
# Use a fresh directory so a previous build cannot add files to the archive.
$stage = New-Item -ItemType Directory -Path "$out/$([guid]::NewGuid())/Rustify-Lyrics" -Force
Copy-Item -LiteralPath $exe -Destination "$stage/Rustify-Lyrics.exe"
Copy-Item -LiteralPath "$root/LICENSE" -Destination $stage.FullName
Copy-Item -LiteralPath "$root/docs/windows-overlay.txt" -Destination "$stage/README.txt"
Copy-Item -LiteralPath "$root/crates/rustify-core/src/readings/data/NOTICE.md" -Destination "$stage/Dictionary-NOTICE.md"
Copy-Item -LiteralPath "$root/crates/rustify-core/src/playplay/data/NOTICE.md" -Destination "$stage/Playback-NOTICE.md"
Copy-Item -LiteralPath "$root/vendor/rust-glass/LICENSE-MIT" -Destination "$stage/Rust-Glass-LICENSE-MIT"
Copy-Item -LiteralPath "$root/vendor/rust-glass/LICENSE-APACHE" -Destination "$stage/Rust-Glass-LICENSE-APACHE"
$zip = 'Rustify-Lyrics-Windows-x64.zip'
Compress-Archive -LiteralPath $stage.FullName -DestinationPath "$out/$zip" -Force
$hash = (Get-FileHash -LiteralPath "$out/$zip" -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $zip" | Set-Content -LiteralPath "$out/SHA256SUMS.txt" -Encoding ascii
Write-Output "$hash  $zip"

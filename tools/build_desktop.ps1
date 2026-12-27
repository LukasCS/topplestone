# Builds the Windows version into target/topplestone-desktop and packs it into target/topplestone-desktop.zip.
#   pwsh tools/build_desktop.ps1                       uses the build folder target/desktop
#   pwsh tools/build_desktop.ps1 -Folder target/mine   uses another build folder
# The folder holds the program and the packs, so that players can change them. Nothing is started.
param([string]$Folder = 'target/desktop', [int]$Jobs = 3)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$oldTarget = $env:CARGO_TARGET_DIR
$oldFlags = $env:RUSTFLAGS
# Its own build folder: the flags below would make cargo build everything in target/bevy again.
$env:CARGO_TARGET_DIR = "$root/$Folder"
# Without this the name of the person who builds the game would be readable in the program.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$rustHome = (rustc --print sysroot).Trim()
$env:RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$rustHome=rust --remap-path-prefix=$root=topplestone"
Push-Location $root
try {
    cargo build --release --locked -p tp_game -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    # The tool for people who write scripts. It gets its own build so that the game stays the same.
    cargo build --release --locked -p tp_script --bin tp_mod -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw 'cargo build of tp_mod failed' }
} finally {
    Pop-Location
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:RUSTFLAGS = $oldFlags
}
$exe = "$root/$Folder/release/tp_game.exe"
$mod = "$root/$Folder/release/tp_mod.exe"
foreach ($file in $exe, $mod, "$root/packs/scripted_example/script.wasm") {
    $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($file))
    foreach ($path in $HOME, $HOME.Replace('\', '/'), $root, $root.Replace('\', '/')) {
        if ($text.Contains($path)) { throw "$file contains the path $path. Do not publish it." }
    }
}

$out = "$root/target/topplestone-desktop"
New-Item -ItemType Directory -Force "$out/packs" | Out-Null
Copy-Item $exe "$out/topplestone.exe" -Force
Copy-Item $mod "$out/tp_mod.exe" -Force
Copy-Item "$root/docs/MODDING.md" "$out/MODDING.md" -Force
Copy-Item "$root/packs/*" "$out/packs" -Recurse -Force
$zip = "$out.zip"
Compress-Archive -Path "$out/topplestone.exe", "$out/tp_mod.exe", "$out/MODDING.md", "$out/packs" -DestinationPath $zip -Force
'{0,-20} {1,7:n2} MB' -f 'topplestone.exe', ((Get-Item $exe).Length / 1MB)
'{0,-20} {1,7:n2} MB' -f 'zip', ((Get-Item $zip).Length / 1MB)
$zip

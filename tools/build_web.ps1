# Builds the browser version into web/pkg. Start it from any folder:
#   pwsh tools/build_web.ps1            builds
#   pwsh tools/build_web.ps1 -Zip       builds and packs web/ into target/topplestone-web.zip
#   pwsh tools/build_web.ps1 -Folder target/mine   uses another build folder than target/bevy
# Needs the Rust target wasm32-unknown-unknown and the program wasm-bindgen in the version of Cargo.toml.
param([switch]$Zip, [string]$Folder = 'target/bevy', [int]$Jobs = 3)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$mostMB = 15

$want = [regex]::Match((Get-Content -Raw "$root/Cargo.toml"), 'wasm-bindgen = "=([\d.]+)"').Groups[1].Value
$tool = Get-Command wasm-bindgen -ErrorAction SilentlyContinue
if (-not $tool) { throw "wasm-bindgen is missing. Install it with: cargo install wasm-bindgen-cli --version $want --locked" }
$have = ((& $tool.Source --version) -split ' ')[1]
if ($have -ne $want) { throw "wasm-bindgen is $have, but Cargo.toml needs $want. Both must be the same." }

$oldTarget = $env:CARGO_TARGET_DIR
$oldFlags = $env:RUSTFLAGS
$env:CARGO_TARGET_DIR = "$root/$Folder"
# Error texts contain the names of source files. Without this the folder and the name of the person
# who builds the game would be readable in the published file.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$rustHome = (rustc --print sysroot).Trim()
$env:RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$rustHome=rust --remap-path-prefix=$root=topplestone"
Push-Location $root
try {
    cargo build --locked -p tp_game --profile wasm-release --target wasm32-unknown-unknown -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    & $tool.Source --target web --remove-name-section --remove-producers-section --no-typescript `
        --out-dir "$root/web/pkg" "$root/$Folder/wasm32-unknown-unknown/wasm-release/tp_game.wasm"
    if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen failed' }
} finally {
    Pop-Location
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:RUSTFLAGS = $oldFlags
}
$text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes("$root/web/pkg/tp_game_bg.wasm"))
if ($text.Contains($HOME) -or $text.Contains($HOME.Replace('\', '/'))) {
    throw 'The file contains the path of your home folder. Do not publish it.'
}

# The size that a player loads: web servers send the files packed like this.
function Get-PackedSize([string]$file) {
    $out = [IO.MemoryStream]::new()
    $gz = [IO.Compression.GZipStream]::new($out, [IO.Compression.CompressionLevel]::SmallestSize, $true)
    $in = [IO.File]::OpenRead($file)
    try { $in.CopyTo($gz) } finally { $in.Dispose(); $gz.Dispose() }
    $out.Length
}
$packed = 0
$files = @("$root/web/index.html") + (Get-ChildItem "$root/web/pkg" -Recurse -File -Include *.js, *.wasm).FullName
foreach ($f in $files) {
    $size = Get-PackedSize $f
    $packed += $size
    '{0,-20} {1,7:n2} MB, packed {2,6:n2} MB' -f (Split-Path -Leaf $f), ((Get-Item $f).Length / 1MB), ($size / 1MB)
}
'{0,-20} {1,27:n2} MB' -f 'all, packed', ($packed / 1MB)
if ($packed / 1MB -gt $mostMB) { throw "The browser version is larger than $mostMB MB." }

if ($Zip) {
    $file = "$root/target/topplestone-web.zip"
    Compress-Archive -Path "$root/web/*" -DestinationPath $file -Force
    "$file"
}

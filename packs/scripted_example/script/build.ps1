# Turns script.rs into ../script.wasm. Needs Rust from https://rustup.rs and, once:
#   rustup target add wasm32-unknown-unknown
Set-Location $PSScriptRoot
rustc script.rs -o ../script.wasm --edition 2024 --target wasm32-unknown-unknown --crate-type cdylib -C opt-level=3 -C lto=fat -C codegen-units=1 -C panic=abort -C strip=symbols
if ($LASTEXITCODE -eq 0) { "Done: script.wasm, $([math]::Round((Get-Item ../script.wasm).Length / 1KB)) KB" }
exit $LASTEXITCODE

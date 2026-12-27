#!/bin/sh
# Turns script.rs into ../script.wasm. Needs Rust from https://rustup.rs and, once:
#   rustup target add wasm32-unknown-unknown
cd "$(dirname "$0")" || exit 1
rustc script.rs -o ../script.wasm --edition 2024 --target wasm32-unknown-unknown \
  --crate-type cdylib -C opt-level=3 -C lto=fat -C codegen-units=1 -C panic=abort -C strip=symbols \
  && echo "Done: script.wasm"

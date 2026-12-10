#!/usr/bin/env bash
# Compila o domínio e a sincronização para WebAssembly e gera a cola em JS.
# O resultado vai versionado em web/src/lib/offline/wasm, então o build do
# site não precisa de Rust. Rode de novo quando mudar mayas-domain,
# mayas-sync ou mayas-wasm.
#
# Precisa de: rustup target add wasm32-unknown-unknown
#             cargo install wasm-bindgen-cli --version 0.2.130 --locked
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -p mayas-wasm --target wasm32-unknown-unknown --release
rm -rf web/src/lib/offline/wasm
wasm-bindgen target/wasm32-unknown-unknown/release/mayas_wasm.wasm \
  --target web --out-dir web/src/lib/offline/wasm --out-name mayas_wasm
rm -f web/src/lib/offline/wasm/*.d.ts.map web/src/lib/offline/wasm/.gitignore
ls -l web/src/lib/offline/wasm

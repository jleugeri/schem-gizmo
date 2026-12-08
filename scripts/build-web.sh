#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

wasm-pack build crates/schem-wasm --target web --release --out-dir ../../web/pkg
wasm-opt -Oz \
  --enable-bulk-memory \
  --enable-nontrapping-float-to-int \
  --enable-sign-ext \
  --enable-mutable-globals \
  --enable-reference-types \
  --enable-multivalue \
  -o web/pkg/schem_wasm_bg.wasm web/pkg/schem_wasm_bg.wasm

echo "schem-wasm built at web/pkg/schem_wasm_bg.wasm ($(du -h web/pkg/schem_wasm_bg.wasm | cut -f1))"

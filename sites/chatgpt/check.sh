#!/bin/sh
# From any directory, use the project's Rust and Bun versions. No credentials needed.
set -eu
cd "$(dirname "$0")/../.."
# Cargo runs each unit test from its package directory.
export CARGO_TARGET_WASM32_WASIP1_RUNNER="node ../../sites/chatgpt/scripts/wasi-runner.mjs"
cargo test --locked --workspace
cargo test --locked -p wanderlog-client --target wasm32-wasip1 --lib
cd sites/chatgpt
bun install --frozen-lockfile --ignore-scripts
bun run test

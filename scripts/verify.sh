#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .github/workflows ]] && [[ -n "$(find .github/workflows \( -name '*.yml' -o -name '*.yaml' \) -print -quit)" ]]; then
    echo 'Hosted workflows are forbidden' >&2
    exit 1
fi
if git ls-files | grep -E '(^|/)(\.status|\.prompt\.txt|\.runner\.sh|\.run\.log|\.events\.jsonl|\.last\.md|.*\.DONE|target/.*|__pycache__/.*|\.github/workflows/.*\.ya?ml)$'; then
    echo 'Tracked runner, build or workflow artifact' >&2
    exit 1
fi
export CARGO_TARGET_DIR="$PWD/target"
cargo fmt --all --check
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo build --workspace --release --locked
cargo test --workspace --release --locked
clang -O3 -Wall -Wextra -Werror benchmarks/reference.c -o target/reference
uv run --no-project --with numpy --with scipy python benchmarks/check.py

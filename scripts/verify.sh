#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .github/workflows ]] && [[ -n "$(find .github/workflows \( -name '*.yml' -o -name '*.yaml' \) -print -quit)" ]]; then
    echo 'Hosted workflows are forbidden' >&2
    exit 1
fi
if git ls-files | grep -E '(^|/)(\.status|\.prompt\.txt|\.runner\.sh|\.run\.log|\.events\.jsonl|\.last\.md|.*\.(DONE|log|dta)|target/.*|__pycache__/.*|\.github/workflows/.*\.ya?ml)$'; then
    echo 'Tracked runner, build or workflow artifact' >&2
    exit 1
fi
export CARGO_TARGET_DIR="$PWD/target"
export RUSTFLAGS="-C target-cpu=native"
python_bin="${PYTHON:-/tmp/sota-venv/bin/python}"
if [[ ! -x "$python_bin" ]]; then python_bin=python3; fi
"$python_bin" - <<'PY'
import csv, gzip, hashlib, pathlib, subprocess
for file in subprocess.check_output(["git","ls-files","-z"]).decode().split("\0"):
    if file and pathlib.Path(file).stat().st_size > 3_000_000:
        raise ValueError(f"oversize file {file}")
for line in pathlib.Path("data/MANIFEST.md").read_text().splitlines():
    if ".csv" not in line or not line.startswith("| "):
        continue
    name, _, rows, cols, digest = map(str.strip,line.split("|")[1:-1])
    path = pathlib.Path("data") / name
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError(f"checksum mismatch for {path}")
    with (gzip.open if name.endswith(".gz") else open)(path,"rt",newline="") as f:
        count = 0
        for count, record in enumerate(csv.reader(f)):
            if len(record)!=int(cols):
                raise ValueError(f"incorrect width for {path} row {count}")
        if count!=int(rows):
            raise ValueError(f"incorrect row count for {path}")
PY
cargo fmt --all --check
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo build --workspace --release --locked
cargo test --workspace --release --locked
clang -O3 -mcpu=native -pthread -Wall -Wextra -Werror benchmarks/reference.c -o target/reference
"$python_bin" benchmarks/check.py

#!/usr/bin/env bash
# remakes crates/racedata/testdata/compare/golden.json: the Python prototype's numbers that the
# Rust lap math (racedata::compare) must match. run again when prototype/align.py changes
#   1. Rust (dev container) writes two test laps as export JSON to prototype/data/golden/
#   2. the prototype (prototype/.venv) runs its math on them and writes golden.json
# then: scripts/check.sh compare
set -euo pipefail
cd "$(dirname "$0")/.."

docker compose run --rm -T dev \
  cargo test -p racedata write_golden_inputs -- --ignored --quiet 2>&1 | grep -vE '^ *Container '
mkdir -p crates/racedata/testdata/compare
(cd prototype && .venv/bin/python golden.py data/golden ../crates/racedata/testdata/compare/golden.json)
ls -l crates/racedata/testdata/compare/golden.json

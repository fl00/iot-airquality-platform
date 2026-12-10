#!/usr/bin/env bash
# Fuzzes the sensor parsers (fuzz_sensors.cpp) with libFuzzer, AddressSanitizer and UBSan.
# Usage: FUZZ_SECONDS=300 ./fuzz.sh   (needs clang). A crash input is kept in fuzz-artifacts/.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="$(mktemp -d)"
mkdir -p fuzz-artifacts "${OUT}/corpus"
clang++ -std=c++17 -g -O1 -fsanitize=fuzzer,address,undefined -fno-sanitize-recover=all \
    -I"${HERE}/../include" "${HERE}/fuzz_sensors.cpp" -o "${OUT}/fuzz_sensors"
"${OUT}/fuzz_sensors" -max_total_time="${FUZZ_SECONDS:-300}" -max_len=512 -artifact_prefix=fuzz-artifacts/ "${OUT}/corpus"

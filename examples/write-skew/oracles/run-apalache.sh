#!/usr/bin/env bash
set -euo pipefail
umask 077

if [[ $# -ne 1 ]]; then
    echo 'Usage: run-apalache.sh <write-skew-tlc-output>' >&2
    exit 2
fi

reference=$(realpath "$1")
out="$reference/apalache"
mkdir -- "$out"
cd "$out"

check() {
    local policy=$1 length=$2 expected=$3
    local status=0 log="$policy-$length.log"
    timeout 90s apalache-mc --out-dir="$out/runs" check \
        --config="$reference/$policy-Invariant.cfg" --length="$length" \
        "$reference/WriteSkew.tla" > "$log" 2>&1 || status=$?

    if [[ "$status" != "$expected" ]] ||
        ! grep -Eq 'APALACHE version: 0\.63\.0[[:space:]]*\|' "$log" ||
        ! grep -qF 'Set an invariant to SomeOnline' "$log"; then
        cat "$log" >&2
        return 1
    fi
    if [[ "$status" == 0 ]]; then
        grep -qF 'The outcome is: NoError' "$log"
        grep -qF "no error up to computation length $length " "$log"
        printf '%s: no failure through depth %s\n' "$policy" "$length"
    else
        grep -qF 'The outcome is: Error' "$log"
        grep -qF "State $length: state invariant 0 violated." "$log"
        printf '%s: violation at depth %s\n' "$policy" "$length"
    fi
}

check Snapshot 3 0
check Snapshot 4 12
check ReadValidated 4 0

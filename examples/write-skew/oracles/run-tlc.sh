#!/usr/bin/env bash
set -euo pipefail
umask 077

if [[ $# -ne 2 ]]; then
    echo 'Usage: run-tlc.sh <tla2tools.jar> <new-output-directory>' >&2
    exit 2
fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
jar=$(realpath "$1")
out=$2
readonly jar_hash=660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8
printf '%s  %s\n' "$jar_hash" "$jar" | sha256sum --check

mkdir -- "$out"
cd "$out"
cp -- "$here/WriteSkew.tla" .
printf '%s\n' "$jar_hash" > tla2tools-sha256.txt

tlc() {
    local policy=$1 expected=$2 status=0
    timeout 45s java -Xmx512m -cp "$jar" tlc2.TLC \
        -workers 1 -fp 0 -metadir "${policy}-states" -config "${policy}.cfg" \
        -dump dot,actionlabels "${policy}.dot" -dumpTrace json "${policy}.json" \
        -noGenerateSpecTE WriteSkew > "${policy}.log" 2>&1 || status=$?
    if [[ "$status" != "$expected" ]]; then
        cat "${policy}.log" >&2
        return 1
    fi
    if [[ "$status" == 0 ]]; then
        grep -qF 'Model checking completed. No error has been found.' "${policy}.log"
        grep -qF '0 states left on queue' "${policy}.log"
    else
        grep -qF 'Invariant SomeOnline is violated' "${policy}.log"
    fi
    rm -rf -- "${policy}-states"
}

for policy in Snapshot ReadValidated; do
    value=FALSE
    if [[ "$policy" == ReadValidated ]]; then
        value=TRUE
    fi
    printf 'CONSTANT ValidateRead = %s\nSPECIFICATION Spec\nCHECK_DEADLOCK FALSE\n' "$value" > "$policy.cfg"
    cp -- "$policy.cfg" "$policy-Invariant.cfg"
    printf 'INVARIANT SomeOnline\n' >> "$policy-Invariant.cfg"
    tlc "$policy" 0
done
tlc Snapshot-Invariant 12
tlc ReadValidated-Invariant 0

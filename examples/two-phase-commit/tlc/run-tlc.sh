#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo 'Usage: run-tlc.sh <tla2tools.jar> <new-output-directory>' >&2
  exit 2
fi

jar=$(realpath "$1")
destination=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
readonly tool_sha=660e7b331afbf57249801377f8352d12d953c838bf94e1dedd6b4c42bc6766c8

printf '%s  %s\n' "$tool_sha" "$jar" | sha256sum -c -
mkdir -- "$destination"
cd "$destination"
cp -- "$here"/upstream/{TCommit,TwoPhase}.tla "$here/WorkbenchCommit.tla" .
sha256sum -c <<'CHECKSUMS'
98974d8c5ee007f4f62188737c20c7dcdb05af099cc53a59c8b8651331fd925d  TCommit.tla
e6e72ed0097cca55e80b97af33c3bc54792a504bcbdf639d6d9c666f49c17817  TwoPhase.tla
CHECKSUMS
printf '%s\n' 59fd4c8af32d7e4d6787a5547a8955a0e0aa893e > tla-examples-revision.txt
printf '%s\n' "$tool_sha" > tla2tools-sha256.txt

for count in 2 3 4; do
  case $count in
    2) managers='r0, r1' ;;
    3) managers='r0, r1, r2' ;;
    4) managers='r0, r1, r2, r3' ;;
  esac
  for case_name in Safe BrokenGraph BrokenCheck CommitWitness; do
    case $case_name in
      Safe) spec=TPSpec; invariant=Consistent; expected=0 ;;
      BrokenGraph) spec=BrokenSpec; invariant=TPTypeOK; expected=0 ;;
      BrokenCheck) spec=BrokenSpec; invariant=Consistent; expected=12 ;;
      CommitWitness) spec=TPSpec; invariant=BeforeAllCommitted; expected=12 ;;
    esac
    label="$case_name-$count"
    printf 'SPECIFICATION %s\nCONSTANT RM = {%s}\nINVARIANT %s\nCHECK_DEADLOCK FALSE\n' \
      "$spec" "$managers" "$invariant" > "$label.cfg"
    status=0
    timeout 45s java -Xmx512m -XX:+UseParallelGC -cp "$jar" tlc2.TLC \
      -workers 1 -fp 0 -metadir "$label.meta" -config "$label.cfg" -noGenerateSpecTE \
      -dump dot,actionlabels "$label.dot" -dumpTrace json "$label.json" \
      WorkbenchCommit > "$label.log" 2>&1 || status=$?
    if [[ $status != "$expected" ]]; then
      cat "$label.log" >&2
      printf '%s returned %s, expected %s.\n' "$label" "$status" "$expected" >&2
      exit 1
    fi
    if [[ $expected == 0 ]]; then
      grep -qF 'Model checking completed. No error has been found.' "$label.log"
      grep -qF '0 states left on queue' "$label.log"
    fi
    rm -rf -- "$label.meta"
  done
done

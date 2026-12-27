#!/usr/bin/env bash
# Copyright 2026 Asim Ihsan
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
unset GITHUB_TOKEN FORGEJO_TOKEN GITEA_TOKEN CARGO_GIT_READ_TOKEN
if [[ ${CI:-} == true ]]; then
  : "${GITHUB_OUTPUT:?The runner must provide GITHUB_OUTPUT}"
fi
if [[ ${P05_PREPARATION_STATUS:-} != success ]]; then
  exec bash "$root/mise-tasks/profile/ci-capture" "$@"
fi
if [[ -z ${GITHUB_OUTPUT:-} ]]; then
  exec mise run profile:ci-capture -- "$@"
fi
receipt_count() {
  if [[ -f "$GITHUB_OUTPUT" ]]; then
    grep -c '^receipt_path=' "$GITHUB_OUTPUT" || true
  else
    echo 0
  fi
}
before=$(receipt_count)
status=0
mise run profile:ci-capture -- "$@" || status=$?
if (( status != 0 )) && [[ $(receipt_count) == "$before" ]]; then
  P05_PREPARATION_STATUS=failure bash "$root/mise-tasks/profile/ci-capture" "$@" || true
fi
exit "$status"

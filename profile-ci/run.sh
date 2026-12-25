#!/usr/bin/env bash
# Copyright 2026 Asim Ihsan
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

unset GITHUB_TOKEN FORGEJO_TOKEN GITEA_TOKEN CARGO_GIT_READ_TOKEN
export CARGO_TARGET_DIR="$PWD/target"
export CARGO_NET_OFFLINE=true
export CARGO_PROFILE_RELEASE_DEBUG=1

profile="${1:-rollback}"
case "$profile" in
  rollback)
    example=profile_rollback
    marker=P05_BUILD_IDENTITY
    ;;
  visited-state)
    example=profile_visited_states
    marker=P05_VISITED_BUILD_IDENTITY
    ;;
  fairness-comparison)
    example=profile_fairness_comparison
    marker=P05_FAIRNESS_BUILD_IDENTITY
    ;;
  *) exit 2 ;;
esac

source_sha=$(git rev-parse HEAD)
[[ "$WORKBENCH_CI_REPOSITORY_ID" =~ ^[1-9][0-9]{0,19}$ ]]
test "$source_sha" = "$GITHUB_SHA"
[[ "$GITHUB_RUN_ID" =~ ^[1-9][0-9]{0,19}$ ]]
[[ "$GITHUB_RUN_ATTEMPT" =~ ^[1-9][0-9]{0,19}$ ]]

mkdir -p target/p05-common
staging_dir=$(mktemp -d target/p05-common/attempt.XXXXXXXX)
receipt_dir="$staging_dir/receipt"
receipt_args=(--profile "$profile" --repo-id "$WORKBENCH_CI_REPOSITORY_ID" --source "$source_sha" --workflow "$GITHUB_SHA"
  --run "$GITHUB_RUN_ID" --attempt "$GITHUB_RUN_ATTEMPT")
on_exit() {
  local status=$?
  trap - EXIT
  if [[ "$status" -eq 0 ]] && [[ ! -f "$receipt_dir/receipt.json" || ! -f "$receipt_dir/SHA256SUMS" ]]; then
    status=1
  fi
  if [[ "$status" -ne 0 ]]; then
    # Reject a complete packet if verification or the lock check failed.
    if ! jq -e '.status == "failed"' "$receipt_dir/receipt.json" >/dev/null 2>&1; then
      receipt_dir="$staging_dir/failure"
      python3 -E -s -B profile-ci/collect_profile.py "${receipt_args[@]}" \
        --out "$receipt_dir" --failure profile-preparation || true
    fi
  fi
  if [[ -f "$receipt_dir/receipt.json" && -f "$receipt_dir/SHA256SUMS" ]]; then
    printf 'receipt_path=%s\n' "$receipt_dir/" >> "$GITHUB_OUTPUT"
  fi
  exit "$status"
}
trap on_exit EXIT

test "${P05_PREPARATION_STATUS:-}" = success
test "$(mise exec -- rustc -vV | sed -n 's/^host: //p')" = aarch64-unknown-linux-gnu
test "$(mise exec -- rustc --version | cut -d ' ' -f1,2)" = 'rustc 1.100.1'

(cd profile-ci && python3 -E -s -B -m unittest -v test_profile)
mise exec -- cargo build --locked --offline --release -p model-workbench --example "$example"
binary="$CARGO_TARGET_DIR/release/examples/$example"
binary_sha=$(sha256sum "$binary" | cut -d ' ' -f1)
printf '%s repo=%s run=%s attempt=%s source=%s workflow=%s binary_sha256=%s\n' \
  "$marker" "$WORKBENCH_CI_REPOSITORY_ID" "$GITHUB_RUN_ID" "$GITHUB_RUN_ATTEMPT" "$source_sha" "$GITHUB_SHA" "$binary_sha"
python3 -E -s -B profile-ci/collect_profile.py "${receipt_args[@]}" --out "$receipt_dir" --binary "$binary" --binary-sha "$binary_sha"
git diff --exit-code HEAD -- Cargo.lock

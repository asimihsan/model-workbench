#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

version=2026.12.16
checksum=884853a17131ca2ea2de6c418d5ac1c7307ac298203d18cb2e3444226ea297fc

if [[ "$(uname -sm)" != "Linux aarch64" ]]; then
  echo "The Forgejo Mise bootstrap requires Linux ARM64." >&2
  exit 1
fi

path_file="${GITHUB_PATH:?The runner must provide GITHUB_PATH}"
runner_tools=/opt/forgejo-runner/job-tools
if [[ ! -x "${runner_tools}/forgejo-cargo-target" ]]; then
  echo "The Forgejo runner must mount its Cargo target selector at ${runner_tools}." >&2
  exit 1
fi

destination="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/earley-mise.XXXXXX")"
archive="${destination}/mise.tar.gz"
trap 'rm -f "${archive}"' EXIT

curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location --retry 3 \
  --output "${archive}" \
  "https://github.com/jdx/mise/releases/download/v${version}/mise-v${version}-linux-arm64.tar.gz"
printf '%s  %s\n' "${checksum}" "${archive}" | sha256sum --check
tar -xzf "${archive}" -C "${destination}" mise/bin/mise

installed_version="$("${destination}/mise/bin/mise" --version)"
[[ "${installed_version}" == "${version} linux-arm64 "* ]]
printf 'Pinned runner Mise %s\n' "${installed_version}"
# Forgejo can rebuild PATH from GITHUB_PATH without the container's custom entry.
printf '%s\n' "${runner_tools}" "${destination}/mise/bin" >> "${path_file}"

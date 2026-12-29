#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
unset GITHUB_TOKEN FORGEJO_TOKEN GITEA_TOKEN
forge="${FORGEJO_SERVER_URL:-${GITHUB_SERVER_URL:?missing Forgejo origin}}"
owner="${GITHUB_REPOSITORY%%/*}"
[[ "$forge" =~ ^https://[a-zA-Z0-9.-]+(:[0-9]{1,5})?$ ]]
[[ "$owner" =~ ^[a-zA-Z0-9][a-zA-Z0-9-]*$ ]]
origin=$(git remote get-url origin)
[[ "$origin" == "$forge/$GITHUB_REPOSITORY" || "$origin" == "$forge/$GITHUB_REPOSITORY.git" ]]
: "${CARGO_GIT_READ_TOKEN:?missing scoped dependency credential}"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
export WORKBENCH_FETCH_HOST="${forge#https://}"
export WORKBENCH_FETCH_PARSER="$owner/earley-parsing-clean.git"
export WORKBENCH_FETCH_SOLVER="$owner/constraint-solver-clean.git"
cat > "$scratch/git-credential-workbench" <<'HELPER'
#!/usr/bin/env bash
set -euo pipefail
[[ ${1:-} == get ]] || exit 0
protocol= host= path=
while IFS='=' read -r field value && [[ -n "$field" ]]; do
    case "$field" in
        protocol) protocol=$value ;;
        host) host=$value ;;
        path) path=$value ;;
    esac
done
if [[ "$protocol" == https && "$host" == "$WORKBENCH_FETCH_HOST" ]]; then
    case "$path" in
        "$WORKBENCH_FETCH_PARSER"|"$WORKBENCH_FETCH_SOLVER")
            printf 'username=x-access-token\npassword=%s\n' "${CARGO_GIT_READ_TOKEN:?}"
            ;;
    esac
fi
HELPER
chmod 700 "$scratch/git-credential-workbench"

authenticated_fetch() (
    export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0
    export CARGO_NET_GIT_FETCH_WITH_CLI=true
    export GIT_CONFIG_COUNT=6
    export GIT_CONFIG_KEY_0=credential.helper GIT_CONFIG_VALUE_0=
    export GIT_CONFIG_KEY_1=credential.helper GIT_CONFIG_VALUE_1="$scratch/git-credential-workbench"
    export GIT_CONFIG_KEY_2=credential.useHttpPath GIT_CONFIG_VALUE_2=true
    export GIT_CONFIG_KEY_3=http.followRedirects GIT_CONFIG_VALUE_3=false
    export GIT_CONFIG_KEY_4=url."$forge/$WORKBENCH_FETCH_PARSER".insteadOf
    export GIT_CONFIG_VALUE_4=https://github.com/asimihsan/earley-parsing.git
    export GIT_CONFIG_KEY_5=url."$forge/$WORKBENCH_FETCH_SOLVER".insteadOf
    export GIT_CONFIG_VALUE_5=https://github.com/asimihsan/constraint-solver.git
    "$@"
)

authenticated_fetch cargo fetch --locked
authenticated_fetch cargo fetch --locked --target wasm32-unknown-unknown
authenticated_fetch cargo fetch --locked --manifest-path examples/rust-conformance/Cargo.toml

#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
    echo "Usage: $0 <scratch-directory>" >&2
    exit 2
fi

integration_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd "$integration_dir/../.." && pwd)
mkdir -p "$1"
scratch_dir=$(cd "$1" && pwd)
upstream="$scratch_dir/upstream"
upstream_commit=0d006df653df8e42b432fca13e93c33409ed6a5d
upstream_repo=https://github.com/smartcontractkit/chainlink-ccip-solana

if [[ "$(solana-test-validator --version)" != "solana-test-validator 4.1.2 "* ]]; then
    echo "Agave solana-test-validator 4.1.2 is required" >&2
    exit 1
fi
if [[ "$(solana --version)" != "solana-cli 4.1.2 "* ]]; then
    echo "Agave solana CLI 4.1.2 is required" >&2
    exit 1
fi
if ! command -v anvil >/dev/null; then
    echo "Anvil is required" >&2
    exit 1
fi

pool="$repo_root/ccip/target/deploy/burnmint_token_pool.so"
onre="$repo_root/target/deploy/onreapp.so"
if [[ ! -s "$pool" || ! -s "$onre" ]]; then
    echo "Build the burn-mint pool and OnRe SBF programs first. Expected $pool and $onre" >&2
    exit 1
fi

fixtures_dir="${CCIP_SOLANA_FIXTURES_DIR:-$repo_root/programs/onreapp/tests/fixtures}"
for file in snapshot.bin onreapp_mainnet.so; do
    if [[ ! -s "$fixtures_dir/mainnet/$file" ]]; then
        echo "Missing mainnet fixture $fixtures_dir/mainnet/$file. It is tracked in git; see the README.md there" >&2
        exit 1
    fi
done
for file in squads_v4.so multisig.bin upgrade_multisig.bin; do
    if [[ ! -s "$fixtures_dir/squads/$file" ]]; then
        echo "Missing Squads fixture $fixtures_dir/squads/$file. Run scripts/mainnet-fork/fetch-squads.sh" >&2
        exit 1
    fi
done
CCIP_SOLANA_FIXTURES_DIR=$(cd "$fixtures_dir" && pwd)
export CCIP_SOLANA_FIXTURES_DIR
# The build that the test upgrades the mainnet program to.
export CCIP_ONREAPP_BUILD="$onre"

download() {
    local url=$1 file=$2 sha256=$3
    if [[ ! -f "$file" ]]; then
        curl --fail --location --silent --show-error --retry 2 "$url" -o "$file.part"
        printf '%s  %s\n' "$sha256" "$file.part" | shasum -a 256 -c
        mv "$file.part" "$file"
    else
        printf '%s  %s\n' "$sha256" "$file" | shasum -a 256 -c
    fi
}

export GOTOOLCHAIN=local GOENV=off GOWORK=off GOFLAGS=-mod=readonly
export GOCACHE="$scratch_dir/gocache" GOMODCACHE="$scratch_dir/modcache" GOPATH="$scratch_dir/gopath"
if [[ -x "$scratch_dir/go/bin/go" ]]; then
    go_bin="$scratch_dir/go/bin/go"
elif command -v go >/dev/null && [[ "$(go env GOVERSION)" == go1.27.1 ]]; then
    go_bin=$(command -v go)
elif [[ "$(uname -sm)" == "Darwin arm64" ]]; then
    download https://go.dev/dl/go1.27.1.darwin-arm64.tar.gz "$scratch_dir/go.tar.gz" \
        ee215d57e0ec269c60cc9ceca68e6bda321ba9ee5afe24f4b0988703c2d87d12
    tar -xzf "$scratch_dir/go.tar.gz" -C "$scratch_dir"
    go_bin="$scratch_dir/go/bin/go"
else
    echo "Install Go 1.27.1 or place it under $scratch_dir/go" >&2
    exit 1
fi
if [[ "$("$go_bin" env GOVERSION)" != go1.27.1 ]]; then
    echo "Go 1.27.1 is required" >&2
    exit 1
fi

if [[ ! -d "$upstream/.git" ]] || ! git -C "$upstream" rev-parse --verify --quiet HEAD >/dev/null; then
    git init --quiet "$upstream"
    git -C "$upstream" fetch --quiet --depth 1 "${CCIP_UPSTREAM_SOURCE:-$upstream_repo}" "$upstream_commit"
    git -C "$upstream" checkout --quiet --detach FETCH_HEAD
fi
if [[ "$(git -C "$upstream" rev-parse HEAD)" != "$upstream_commit" ]]; then
    echo "Expected Chainlink checkout at $upstream_commit in $upstream" >&2
    exit 1
fi

download "$upstream_repo/releases/download/contracts/v2.1.1/artifacts.tar.gz" "$scratch_dir/artifacts.tar.gz" \
    d6b26369cb421f8e3210ef4d5c6c08cb154e3402e611262f5d2e1626bc36bd90
tar -xzf "$scratch_dir/artifacts.tar.gz" -C "$upstream/contracts"
cp "$pool" "$upstream/contracts/target/deploy/"
# The validator starts with the program deployed on mainnet, not with the build under test.
cp "$CCIP_SOLANA_FIXTURES_DIR/mainnet/onreapp_mainnet.so" "$upstream/contracts/target/deploy/onreapp.so"

for patch in "$integration_dir"/{upstream,recent-slot,ethereum}.patch; do
    if ! git -C "$upstream" apply --unidiff-zero --reverse --check "$patch" 2>/dev/null; then
        git -C "$upstream" apply --unidiff-zero "$patch"
    fi
done
cp "$integration_dir/native_validator.go.overlay" "$upstream/contracts/tests/testutils/onre_native_validator.go"
# A reused checkout may still hold test files that have since been renamed or deleted here.
git -C "$upstream" clean -fdq contracts/tests/ccip
cp "$integration_dir"/*_test.go "$upstream/contracts/tests/ccip/"

cd "$upstream"
exec "$go_bin" test -count=1 -p 1 -v ./contracts/tests/ccip -run '^TestOnReMainnetRoundTrip$'

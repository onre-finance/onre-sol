#!/usr/bin/env bash
set -euo pipefail

mode=${2:-}
if [[ $# -lt 1 || $# -gt 2 || ( $# -eq 2 && $mode != --roundtrip && $mode != --ethereum && $mode != --mainnet ) ]]; then
    echo "Usage: $0 <scratch-directory> [--roundtrip | --ethereum | --mainnet]" >&2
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
if [[ -n $mode ]] && ! command -v anvil >/dev/null; then
    echo "Anvil is required for $mode" >&2
    exit 1
fi

pool="$repo_root/ccip/target/deploy/burnmint_token_pool.so"
onre="$repo_root/target/deploy/onreapp.so"
if [[ ! -s "$pool" || ! -s "$onre" ]]; then
    echo "Build the burn-mint pool and OnRe SBF programs first. Expected $pool and $onre" >&2
    exit 1
fi

if [[ $mode == --mainnet ]]; then
    fixtures_dir="${CCIP_SOLANA_FIXTURES_DIR:-$repo_root/programs/onreapp/tests/fixtures}"
    if [[ ! -s "$fixtures_dir/mainnet/snapshot.bin" ]]; then
        echo "Missing Solana account snapshot at $fixtures_dir/mainnet/snapshot.bin" >&2
        exit 1
    fi
    if [[ ! -s "$fixtures_dir/squads/squads_v4.so" || ! -s "$fixtures_dir/squads/multisig.bin" ]]; then
        echo "Missing Squads fixtures in $fixtures_dir/squads. Run scripts/mainnet-fork/fetch-squads.sh" >&2
        exit 1
    fi
    CCIP_SOLANA_FIXTURES_DIR=$(cd "$fixtures_dir" && pwd)
    export CCIP_SOLANA_FIXTURES_DIR
fi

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
cp "$pool" "$onre" "$upstream/contracts/target/deploy/"

ethereum_patch="$integration_dir/ethereum.patch"
patches=("$integration_dir/upstream.patch" "$integration_dir/recent-slot.patch")
if [[ $mode == --ethereum || $mode == --mainnet ]]; then
    patches+=("$ethereum_patch")
elif git -C "$upstream" apply --unidiff-zero --reverse --check "$ethereum_patch" 2>/dev/null; then
    git -C "$upstream" apply --unidiff-zero --reverse "$ethereum_patch"
fi
for patch in "${patches[@]}"; do
    if ! git -C "$upstream" apply --unidiff-zero --reverse --check "$patch" 2>/dev/null; then
        git -C "$upstream" apply --unidiff-zero "$patch"
    fi
done
cp "$integration_dir/native_validator.go.overlay" "$upstream/contracts/tests/testutils/onre_native_validator.go"
test_dir="$upstream/contracts/tests/ccip"
cp "$integration_dir/onre_bridge_test.go" "$integration_dir/onre_fixture_test.go" "$test_dir/"

test_name=TestOnReBridge
base_files=(anvil_test.go base_send_test.go base_receive_test.go roundtrip_test.go)
ethereum_files=(eth_send_test.go eth_receive_test.go eth_roundtrip_test.go)
if [[ -n $mode ]]; then
    for file in "${base_files[@]}"; do
        cp "$integration_dir/$file" "$test_dir/"
    done
else
    for file in "${base_files[@]}"; do
        rm -f "$test_dir/$file"
    done
fi
case "$mode" in
    --roundtrip) test_name=TestOnReRoundTrip ;;
    --ethereum) test_name=TestOnReEthereumRoundTrip ;;
    --mainnet) test_name=TestOnReMainnetRoundTrip ;;
esac
for file in "${ethereum_files[@]}"; do
    if [[ $mode == --ethereum || $mode == --mainnet ]]; then
        cp "$integration_dir/$file" "$test_dir/"
    else
        rm -f "$test_dir/$file"
    fi
done
for source in "$integration_dir"/fork_*_test.go; do
    file=${source##*/}
    if [[ $mode == --mainnet ]]; then
        cp "$source" "$test_dir/$file"
    else
        rm -f "$test_dir/$file"
    fi
done

cd "$upstream"
exec "$go_bin" test -count=1 -p 1 -v ./contracts/tests/ccip -run "^${test_name}\$"

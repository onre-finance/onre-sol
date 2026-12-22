#!/usr/bin/env bash
# Downloads what the Squads proposal tests need and git does not hold: the Squads v4
# program deployed on mainnet, the multisig account whose vault is the boss, and the one
# whose vault is the program's upgrade authority. ccip/integration/run.sh needs all three.
#
#   scripts/mainnet-fork/fetch-squads.sh [output directory]
#   cargo test -p onreapp --test squads_proposals -- --ignored --nocapture
set -euo pipefail

RPC="${SOL_MAINNET_RPC_URL:-https://api.mainnet-beta.solana.com}"
SQUADS=SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf
BOSS_MULTISIG=922xY8imV8NC1FXbaR9VFtNZV7RxQiq19gC42fQG5AfR
UPGRADE_MULTISIG=2AD4x72wXvjZVxSQPCt77NYZGXNdMbFvtD5F3mcUAtcN
OUT="${1:-$(cd "$(dirname "$0")/../.." && pwd)/programs/onreapp/tests/fixtures/squads}"

fetch_account() {
    curl -sS --fail "$RPC" -X POST -H 'content-type: application/json' \
        -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getAccountInfo\",\"params\":[\"$1\",{\"encoding\":\"base64\"}]}" |
        python3 -c 'import sys, json, base64; sys.stdout.buffer.write(base64.b64decode(json.load(sys.stdin)["result"]["value"]["data"][0]))' \
            >"$2.part"
    mv "$2.part" "$2" # Keeps an earlier capture if the request fails.
}

mkdir -p "$OUT"
solana program dump "$SQUADS" "$OUT/squads_v4.so" -u "$RPC"
fetch_account "$BOSS_MULTISIG" "$OUT/multisig.bin"
fetch_account "$UPGRADE_MULTISIG" "$OUT/upgrade_multisig.bin"
ls -l "$OUT"

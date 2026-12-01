#!/usr/bin/env bash
# Downloads what the Squads proposal tests need and git does not hold: the Squads v4
# program deployed on mainnet and the multisig account whose vault is the boss.
#
#   scripts/mainnet-fork/fetch-squads.sh
#   cargo test -p onreapp --test squads_proposals -- --ignored --nocapture
set -euo pipefail

RPC="${SOL_MAINNET_RPC_URL:-https://api.mainnet-beta.solana.com}"
SQUADS=SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf
MULTISIG=922xY8imV8NC1FXbaR9VFtNZV7RxQiq19gC42fQG5AfR
OUT="$(cd "$(dirname "$0")/../.." && pwd)/programs/onreapp/tests/fixtures/squads"

mkdir -p "$OUT"
solana program dump "$SQUADS" "$OUT/squads_v4.so" -u "$RPC"
curl -sS "$RPC" -X POST -H 'content-type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getAccountInfo\",\"params\":[\"$MULTISIG\",{\"encoding\":\"base64\"}]}" |
    python3 -c 'import sys, json, base64; sys.stdout.buffer.write(base64.b64decode(json.load(sys.stdin)["result"]["value"]["data"][0]))' \
        >"$OUT/multisig.bin"
ls -l "$OUT"

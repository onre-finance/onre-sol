#!/usr/bin/env bash
# Rehearses checklist step 2 on a surfpool mainnet fork with the real Solana CLI:
# write-buffer, extend, upgrade, in that order, against the binary deployed today.
#
# The LiteSVM fork tests install the new binary by writing the program account, so
# they cannot tell whether the loader accepts the upgrade. This does.
#
#   surfpool start --no-tui              # in another terminal: a fork of mainnet
#   anchor build
#   scripts/mainnet-fork/rehearse-upgrade.sh [path/to/onreapp.so]
#
# Never point RPC at a real cluster: the script takes over the upgrade authority
# with a surfpool cheatcode, which only a fork has.
set -euo pipefail

SO="${1:-target/deploy/onreapp.so}"
RPC="${RPC:-http://127.0.0.1:8899}"
PROGRAM=onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

rpc() { # method, params (JSON)
    curl -sS "$RPC" -X POST -H 'content-type: application/json' \
        -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$1\",\"params\":$2}"
}
data_length() { solana program show "$PROGRAM" -u "$RPC" | awk '/Data Length/{print $3}'; }
balance() { solana balance "$1" -u "$RPC" | awk '{print $1}'; }
step() { printf '\n== %s\n' "$1"; }

[ -f "$SO" ] || { echo "no binary at $SO; run anchor build" >&2; exit 1; }
case "$RPC" in
    http://127.0.0.1:* | http://localhost:*) ;;
    *) echo "refusing to run against $RPC: this is for a local fork only" >&2; exit 1 ;;
esac
step "what is deployed"
solana program show "$PROGRAM" -u "$RPC"
HAVE="$(data_length)"
NEED="$(wc -c <"$SO" | tr -d ' ')"
echo "Deployed data length: $HAVE bytes; new build: $NEED bytes"
# ELF e_flags (offset 48, 4 bytes little endian) carries the SBPF version.
FLAGS="$(od -An -tu4 -j48 -N4 "$SO" | tr -d ' ')"
echo "New build SBPF version (ELF flags): $FLAGS"

step "a throwaway key becomes payer and upgrade authority (fork only)"
solana-keygen new --no-bip39-passphrase -s -f -o "$WORK/authority.json" >/dev/null
solana-keygen new --no-bip39-passphrase -s -f -o "$WORK/buffer.json" >/dev/null
AUTHORITY="$(solana-keygen pubkey "$WORK/authority.json")"
BUFFER="$(solana-keygen pubkey "$WORK/buffer.json")"
# Only a surfpool fork answers these cheatcodes, so a real cluster stops here.
rpc surfnet_setAccount "[\"$AUTHORITY\",{\"lamports\":100000000000}]" | grep -q '"result"' ||
    { echo "$RPC is not a surfpool fork (no surfnet cheatcodes)" >&2; exit 1; }
rpc surfnet_setProgramAuthority "[\"$PROGRAM\",\"$AUTHORITY\"]" | grep -q '"result"' ||
    { echo "could not take over the upgrade authority on the fork" >&2; exit 1; }
START="$(balance "$AUTHORITY")"

step "write-buffer"
solana program write-buffer "$SO" -u "$RPC" -k "$WORK/authority.json" --buffer "$WORK/buffer.json"
AFTER_BUFFER="$(balance "$AUTHORITY")"

upgrade() {
    solana program upgrade "$BUFFER" "$PROGRAM" -u "$RPC" -k "$WORK/authority.json" \
        --upgrade-authority "$WORK/authority.json"
}

if [ "$NEED" -gt "$HAVE" ]; then
    step "upgrade before extending must fail"
    if upgrade 2>"$WORK/early.log"; then
        echo "the upgrade went through without extending the program" >&2
        exit 1
    fi
    tail -n 2 "$WORK/early.log"

    step "extend by $((NEED - HAVE)) bytes"
    solana program extend "$PROGRAM" "$((NEED - HAVE))" -u "$RPC" -k "$WORK/authority.json"
else
    echo "The program data already holds $HAVE bytes; no extend needed."
fi
AFTER_EXTEND="$(balance "$AUTHORITY")"

step "upgrade"
upgrade
END="$(balance "$AUTHORITY")"

step "the program on the fork is the build"
solana program dump "$PROGRAM" "$WORK/onchain.so" -u "$RPC" >/dev/null
if ! cmp -s -n "$NEED" "$SO" "$WORK/onchain.so"; then
    echo "the deployed bytes differ from $SO" >&2
    exit 1
fi
echo "Identical: $NEED bytes."
solana program show "$PROGRAM" -u "$RPC"

step "cost in SOL"
awk -v s="$START" -v b="$AFTER_BUFFER" -v e="$AFTER_EXTEND" -v f="$END" 'BEGIN {
    printf "Buffer rent and write fees (held until the upgrade): %.4f\n", s - b
    printf "Extend rent (permanent):                             %.4f\n", b - e
    printf "Returned by the upgrade:                             %.4f\n", f - e
    printf "Net cost:                                            %.4f\n", s - f
}'
echo
echo "Next: SURFPOOL_REGRESSION_SKIP_DEPLOY=1 pnpm surfpool:regression"

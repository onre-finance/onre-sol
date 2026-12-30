# OnRe CCIP BurnMint pool

Chainlink's Solana `burnmint-token-pool`, forked from
[smartcontractkit/chainlink-ccip-solana](https://github.com/smartcontractkit/chainlink-ccip-solana)
at `0d006df653df8e42b432fca13e93c33409ed6a5d` (tag `contracts/v2.1.1`,
`contracts/programs/burnmint-token-pool`).
Apart from its [program ID](#program-id), the only change is that it settles the mint's
onreapp per-mint BUFFER right before every mint and burn, the same way the EVM
`ManagedToken` notifies its BUFFER controller before each `mint` and `burn`. The EVM side needs no custom pool: a standard Chainlink BurnMint pool with
mint and burn roles on `ManagedToken` already triggers the controller.

This is a separate Cargo workspace on upstream's Anchor 1.1 / Solana 3. That keeps the
diff against the audited upstream program small. `base-token-pool`, `rmn_remote`,
`ccip_common` and `build_commit` are git dependencies pinned to the same commit, and
`Cargo.lock` started as upstream's.

Follow the [testnet rollout checklist](DEVNET.md) for Base Sepolia ↔ Solana devnet-test.
The [local mainnet integration test](DEVNET.md#local-mainnet-integration-test) upgrades the
mainnet onreapp, takes ONyc through the transition checklist and bridges it between an
Ethereum mainnet fork and a Solana mainnet snapshot.

## Diff against upstream

- `src/onre.rs` (new): `settle_buffer`, a CPI to onreapp's
  `settle_managed_token_buffer_for_bridge` that the pool signer PDA signs. It passes
  the amount the pool is about to mint or burn. onreapp accrues BUFFER on the supply
  before that change and starts the next accrual from the supply after it.
- The four mint and burn instructions call `onre::settle_buffer` after CCIP validation
  and before the supply changes. The v2 burn passes the amount after the pool's fee,
  which is what it burns:
  - `operations_v1/mint_tokens.rs` (`release_or_mint_tokens`);
  - `operations_v1/burn_tokens.rs` (`lock_or_burn_tokens`);
  - `operations_v2/mint_v2/processor.rs` (`release_or_mint_tokens_v2`);
  - `operations_v2/burn_v2/processor.rs` (`lock_or_burn_tokens_v2`).

  The two burn instructions gain an explicit `'info` lifetime on their `Context`, here
  and in `src/lib.rs`, so they can forward `remaining_accounts`. The ABI is unchanged.
- `Cargo.toml`: version `2.1.1-onre.1`, which `type_version` reports. The
  `onre-devnet-test` and `onre-devnet-dev` features pick the onreapp deployment to CPI;
  without a feature it is mainnet prod. `sha2` is a dev-dependency for the
  discriminator test.
- `src/lib.rs`: `declare_id!` follows the same features (see [Program ID](#program-id)).

Settlement is mandatory. Without the settlement accounts, every bridge mint and burn
fails. It also fails when onreapp rejects the settlement, for example:
- onreapp's kill switch is on;
- the managed token is disabled;
- the bridge settler is unset;
- ONyc has not yet made the one-way per-mint BUFFER switch.

## Pool interface: v1 only

2.1.1 has two sets of mint and burn instructions, and the token admin registry's
`set_pool_interface_implementation` picks which one CCIP calls:

| Registry setting | CCIP calls | Extra accounts come from |
|---|---|---|
| interface 1, `NoResolution` (the default) | `lock_or_burn_tokens`, `release_or_mint_tokens` | the pool's lookup table, entries 10 and up |
| interface 2, `WithoutExtendedLookupTable` | the `_v2` instructions on 2.0 lanes | the pool's `nested_resolve_accounts_start` |

Keep the registry on interface 1. The pool then works on 1.6 and 2.0 lanes and gets the
settlement accounts from its lookup table, as described below.

The `_v2` instructions also settle, but the resolver is unchanged from upstream and
does not return the settlement accounts, and 2.0 lanes do not forward the lookup
table's extra entries to a v2 pool. On interface 2, a 2.0-lane mint or burn built from
the resolver's output would therefore fail with `MissingSettlementAccounts`. It only
succeeds if the client adds the settlement accounts itself. Using the v2 features (CCVs, pool
fees, faster-than-finality limits) needs the resolver extended to return the
settlement accounts.

## Build

Built for sBPFv3, as upstream builds (`contracts/scripts/verify_build.sh`):

```bash
cd ccip
cargo test -p burnmint-token-pool --lib                    # upstream's tests and onre.rs
cargo test -p burnmint-token-pool --lib --features onre-devnet-test
cargo build-sbf --manifest-path programs/burnmint-token-pool/Cargo.toml \
  --arch v3 --tools-version v1.57 --sbf-out-dir target/deploy-devnet-test \
  --features onre-devnet-test -- --locked                  # or onre-devnet-dev; none = prod
```

Run the tests with the feature too: without it, the program ID test covers only the
placeholder.
Build the default variant into `target/deploy`, where the local integration test reads it.

- Upstream builds releases with `solana-verify` on the Solana 4.3.0 image. The local
  build above was run with `cargo-build-sbf` 4.1.0 and platform-tools v1.57.
- `cargo-build-sbf` 4.1.0 can fail with `invalid toolchain name` when rustup has a
  platform-tools toolchain linked for another version. Running `cargo-build-sbf`
  directly with `RUSTUP_HOME` set to an empty directory avoids it.
- `ethnum` is 1.5.3 instead of upstream's 1.5.2, which no longer compiles on the host's
  Rust. Upstream's other lockfile versions are kept.

To generate just the pool IDL with Anchor 1.1.2, run from `ccip/`:

```bash
mkdir -p target/idl
anchor idl build -p burnmint_token_pool -o target/idl/burnmint_token_pool.json \
  -- --features onre-devnet-test
```

## Program ID

| Build | Pool program ID |
|---|---|
| `onre-devnet-test` | `GKMgcFEez9Lh4PDmHheMqGQavFyYqCpvfJDahdoo8q9Z` |
| `onre-devnet-dev` | not set; still upstream's `41FGToCmdaWa1dgZLKFAjvmx6e6AjVTX7SVRibvsMGVB` |
| no feature (mainnet) | not set; still upstream's `41FGToCmdaWa1dgZLKFAjvmx6e6AjVTX7SVRibvsMGVB` |

**The mainnet ID is a placeholder.** `41FGToCm…` is Chainlink's own pool, under Chainlink's
upgrade authority. OnRe cannot deploy there, and a pool signer PDA derived from it belongs
to Chainlink's program. Before a mainnet deployment, and before creating the mainnet mint
multisig, put the program keypair's address in `declare_id!` (`src/lib.rs`), `Anchor.toml`
and the ID test in `src/onre.rs`, and rebuild. The multisig's signers cannot change, and one
of them is the pool signer PDA derived from this ID. The local integration test loads the
default build at Chainlink's ID, so update the test in the same change.

Keep program keypairs outside the repository. `cargo build-sbf` generates a random
`burnmint_token_pool-keypair.json` in its output directory. Do not deploy with it: pass the
real keypair as `--program-id`.

Never run `anchor keys sync` in `ccip/`. It ignores `cfg` and rewrites the first
`declare_id!`, the devnet-test one, with the random keypair's address from `target/deploy`.
It also rewrites `Anchor.toml`.

## Custody

Before the pool signer gets any mint power, that is before mint authority moves to the
multisig, the pool's upgrade authority, `owner` and `rate_limit_admin` must all be the
Squads vault that holds onreapp's upgrade authority (devnet:
`97RmNBHhvSKa6px49mD66DeBrjc691yDVzXDkvANah85`).

- **Upgrade authority.** It is equivalent to ONyc's mint authority. Even without an upgrade,
  it can call `transfer_mint_authority_to_multisig` and
  `transfer_mint_authority_to_pda_signer`, which move mint authority with the pool signer's
  signature.
- **`owner`.** It alone can add source pools with `append_remote_pool_addresses` or
  `edit_chain_remote_config`, and it can change the rate limits. The pool mints for a CCIP
  message whose source pool is in that list, so an owner key can add a source pool of its
  own and mint ONyc.
- **`rate_limit_admin`.** It can change the rate limits that cap bridge mints.

`initialize` makes its signer both `owner` and `rate_limit_admin`. `accept_ownership` moves
only `owner`; the owner must move `rate_limit_admin` with `set_rate_limit_admin`. `set_router`
and `set_rmn` need one signer that is both `owner` and upgrade authority.

Use this order, instead of initializing with a hot key and transferring ownership afterwards:

1. Deploy the pool.
2. Move the upgrade authority to the vault. The vault is a PDA and cannot sign this
   transaction, so the CLI needs the last flag. Check the address first.

   ```bash
   solana program set-upgrade-authority "$POOL_ID" --new-upgrade-authority "$SQUADS_VAULT" \
     --skip-new-upgrade-authority-signer-check
   ```

3. Verify the binary again: `solana program dump "$POOL_ID" pool.so`, then compare its sha256
   with the release build. ID and `type_version` checks made while a hot key could still
   upgrade the pool are not enough. If the program account is larger than the build, the dump
   ends in zero padding, which must be removed before hashing.
4. Run `init_global_config` and `initialize` as Squads vault transactions. The vault is then
   `owner` and `rate_limit_admin` from the start. It pays the rent, so fund it first.
5. Right before the mint-authority handoff, verify the upgrade authority with
   `solana program show`, and the pool state: `owner`, empty `proposed_owner`,
   `rate_limit_admin`, `router` and `rmn_remote`. Simulating `observe_state` returns them.

**Open point for mainnet.** onreapp's boss and its upgrade authority are vaults of two
different multisigs there. `set_router` and `set_rmn` need one signer holding both pool roles,
so splitting the roles between the two vaults disables them. The upgrade multisig has a 6-hour
time lock, which then also applies to pool initialization. How to handle this is not decided.

## On-chain setup

### onreapp (boss)

Before step 3, complete [Custody](#custody), including its verification.

1. The managed mint has an initialized per-mint BUFFER.
2. `set_managed_token_bridge_settler(pool_signer)`, where
   `pool_signer = PDA(["ccip_tokenpool_signer", mint], pool_program)`.
3. Mint authority is a 1-of-2 SPL multisig `[onreapp mint_authority PDA, pool_signer]`:
   - create it with the mint's token program;
   - move mint authority to it;
   - `enable_managed_token_mint_multisig`.

   The pool's own `transfer_mint_authority_to_multisig` only checks that the pool
   signer can meet the multisig's threshold. It does not check for the onreapp PDA, so
   a multisig with another cosigner passes the pool and then fails onreapp's
   `enable_managed_token_mint_multisig`.

### CCIP

#### Registration and multisig tools

- [Chainlink CCIP Token Manager (Expert Mode)](https://expert.tokenmanager.chain.link/)
- [CCIP Solana Base58 transaction generator](https://github.com/smartcontractkit/ccip-solana-bs58-generator)
- [Chainlink Solana BurnMint production multisig tutorial](https://docs.chain.link/ccip/v1/svm/tutorials/cross-chain-tokens/production-multisig-tutorial)
- [Router `owner-propose-administrator` command](https://github.com/smartcontractkit/ccip-solana-bs58-generator/blob/main/docs/commands/router/owner-propose-administrator.md)

The self-service `owner-propose-administrator` instruction requires the current
mint authority to sign. Run it before transferring mint authority to an SPL
Token multisig. For the ONyc mint with an SPL Token multisig already in place,
Nathan Frank said Chainlink would handle the CCIP token registration for OnRe.

#### Pool lookup table

The pool's lookup table is upstream's 10 required entries, then 15 OnRe entries. With
the registry on interface 1, CCIP forwards entries 10 and up to the pool as remaining
accounts. The pool looks for the first onreapp program among them and takes the 14
accounts after it, so the run must be the first place the onreapp program appears
among the extra entries.

| LUT index | account | writable |
|---|---|---|
| 10 | onreapp program | no |
| 11 | onreapp `state` | no |
| 12 | `managed_token` (`["managed_token", mint]`) | no |
| 13 | mint | yes |
| 14 | onreapp `mint_authority` PDA | no |
| 15 | mint multisig | no |
| 16 | token program | no |
| 17 | `buffer_state` (`["buffer", mint]`) | yes |
| 18 | canonical USD Pricer (instance 0) | no |
| 19 | per-mint BUFFER reserve ATA | yes |
| 20 | per-mint management-fee ATA | yes |
| 21 | per-mint performance-fee ATA | yes |
| 22 | selected `market_stats`; any writable account if none is selected | yes |
| 23 | legacy `["market_stats"]` for ONyc; otherwise the onreapp program id (= `None`) | yes for ONyc |
| 24 | `["supply_exclusions", mint]` | no |

Set these writable bits in the token admin registry, along with upstream's.

## Unverified

- **Public testnet round trip.** The Base Sepolia ↔ Solana Devnet run verifies live
  relay, deployment and registry configuration on the target lanes.
- **Compute.** Each inbound message now also pays for BUFFER accrual and the market-stats
  refresh. Check that the destination gas / compute configured for this token on
  Solana-bound lanes covers it. Otherwise executions fail and need manual execution.
- **CPI depth.** Offramp or router (1) → pool (2) → onreapp (3) → token program (4).
  Verify this call stack on the target cluster.
- **The v2 instructions.** They settle too, but nothing delivers them the settlement
  accounts yet (see "Pool interface: v1 only").
- **Account locks.** The execute transaction locks 15 more accounts, minus duplicates.

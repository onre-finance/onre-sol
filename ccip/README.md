# OnRe CCIP BurnMint pool

Chainlink's Solana `burnmint-token-pool`, forked from
[smartcontractkit/chainlink-ccip-solana](https://github.com/smartcontractkit/chainlink-ccip-solana)
at `0d006df653df8e42b432fca13e93c33409ed6a5d` (tag `contracts/v2.1.1`,
`contracts/programs/burnmint-token-pool`).
Apart from its [program ID](#program-id), the only change in behavior is that it settles the mint's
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
- The v2 account resolver also returns the accounts that `settle_buffer` needs, from
  `onre::resolve_settlement_accounts` (see [Pool interface](#pool-interface)):
  - `operations_v2/mint_v2/resolve_accounts.rs`: the existing second stage adds them;
  - `operations_v2/burn_v2/resolve_accounts.rs`: a new second stage returns them;
  - `operations_v2/resolve_accounts_start.rs`: `LockOrBurnWithManagedToken`, the resolver input
    that selects that stage, appended to the pool's own enum.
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

## Pool interface

2.1.1 has two sets of mint and burn instructions, and the token admin registry's
`set_pool_interface_implementation` picks which one CCIP calls on 2.0 lanes:

| Registry setting | CCIP 2.0 calls | Settlement accounts come from |
|---|---|---|
| interface 2, `WithoutExtendedLookupTable` | the `_v2` instructions | the pool's `nested_resolve_accounts_start` |
| interface 1, `NoResolution` (the default) | `lock_or_burn_tokens`, `release_or_mint_tokens` | the pool's lookup table, entries 10 and up |

Register the pool on interface 2. Verifiers (CCVs), pool fees and faster-than-finality limits
only exist there. The Router accepts interface 2 only with `WithoutExtendedLookupTable`, so
2.0 lanes never forward the lookup table's extra entries to a v2 pool. Interface 1 keeps
working and is the way back, but it drops the pool's own CCVs, pool fees and separate FTF limits.
Messages already in flight then need only the lane's default CCVs, and faster-than-finality
sends fail.

**1.6 lanes work with either setting.** They always call the v1 instructions, which never
apply the pool's v2 settings, and forward the lookup table's entries. The table must therefore
keep the settlement accounts and their writable bits. On interface 2 they also append two
read-only placeholder accounts, which upstream's v1 derivation returns.

**How the resolver finds the accounts.** Its last stage derives every address from the pool's
own mint and token program, and reads the selected market stats and the mint multisig from
onreapp's `managed_token` account. The caller has no influence on the result, and a
change by the boss applies to the next transfer. A caller who swaps accounts afterwards gains
nothing: as on interface 1, onreapp validates every one it uses. In exchange, `src/onre.rs` repeats onreapp's PDA seeds and the
leading fields of `ManagedTokenConfig`. A change to either in onreapp needs a pool upgrade.
The lookup table does go stale: 1.6 lanes and interface 1 need a new one when the boss
selects other market stats or another multisig.

### What an operator configures for interface 2

Needed before `set_pool_interface_implementation`:

- The [lookup table entries](#pool-lookup-table) from index 25.
- The pool's fee vault: for each fee token the lane accepts (such as wrapped SOL and LINK), the
  ATA of `PDA(["fee_vault", mint], pool_program)`. On interface 2 the Router pays the pool's
  share of the CCIP fee there, even with no pool fee configured. A send whose share is not zero
  fails while the ATA does not exist. Anyone can create it. The owner collects with
  `withdraw_fee_tokens`.

Optional, per remote chain. The pool `owner` sets the first three together with
`init_chain_config_v2` and `edit_chain_config_v2`. Without that account the defaults apply:

| Setting | Default | Decision for the owner |
|---|---|---|
| `ccv_config` | no verifiers of its own; the lane's default CCVs apply | which CCVs each direction requires, and whether transfers above `threshold_amount` need more |
| `allowed_finality_config` | full finality only, for sends | whether to allow faster-than-finality sends |
| `token_transfer_fee_config` | disabled; the FeeQuoter's token fee applies and no ONyc is withheld | flat fees, basis-point fees and `dest_gas_overhead` |
| FTF rate limits (`init_chain_config_override`, `set_chain_config_override_rate_limit`) | the lane's normal buckets | separate, usually tighter, limits if faster finality is allowed |

- **An extra outbound CCV probably does not fit.** A send on interface 2 locks 61 accounts, and
  Solana allows 64 per transaction (the feature that raises it to 128 was inactive on mainnet
  and devnet on 2026-12-31). A second committee verifier adds about five. Lookup tables do not
  help. Measure a send before configuring one, also as a threshold CCV.
- **Inbound finality is not checked on Solana.** `allowed_finality_config` covers only sends. The
  source chain's pool decides whether transfers to Solana may be faster than finality.
- `init_chain_config_v2` takes all three settings. Leave the ones without a decision at zero
  or empty, which means the defaults above.
- `token_transfer_fee_config` replaces the FeeQuoter's values as a whole when it is enabled, so
  `dest_gas_overhead` must then cover the destination mint, including its BUFFER accrual.
- A basis-point fee is taken in ONyc and kept in the fee vault. It is not burned, so it stays
  in the Solana supply.
- The normal rate limits (`set_chain_rate_limit`) apply on both interfaces and are also the
  owner's decision. Without them bridge mints are not capped.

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

The pool's lookup table is upstream's 10 required entries, then 15 OnRe entries, then the
interface 2 entries. On 1.6 lanes, and on 2.0 lanes with the registry on interface 1, CCIP
forwards entries 10 and up to the pool as remaining accounts. The pool looks for the first
onreapp program among them and takes the 14 accounts after it, so the run must be the first
place the onreapp program appears among the extra entries. On interface 2 the table only
makes transactions smaller.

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
| 25 | the pool program's `["__event_authority"]` PDA | no |
| 26 | the lane's v2 chain config, `["ccip_tokenpool_chainconfig_2_0", selector, mint]` | no |
| 27 | the lane's faster-than-finality override, `["chainconfig_override", selector, mint, "ftf"]` | no |

Set these writable bits in the token admin registry, along with upstream's. The bit must match
how the transfer uses the account: 1.6 lanes and interface 1 reject a transfer that writes to an
entry whose bit is not set. So do not add the lane's v1 chain config, which every transfer
writes to.

Entries 25 and up are for interface 2, under the pool program. `selector` is the remote chain's,
as a little-endian `u64`. Repeat 26 and 27 for each further remote chain. Without them an inbound transfer from Ethereum was about
1,250 bytes, over the 1,232-byte transaction limit. The PDAs do not have to exist yet.

Measured by the [local mainnet integration test](DEVNET.md#local-mainnet-integration-test) for
1 ONyc with one verifier signature. Compute varies by a few thousand units between runs:

| Transfer | Interface | Bytes | Static accounts | Lookup accounts | Compute units |
|---|---|---|---|---|---|
| Ethereum → Solana | 1 | 1,150 | 9 | 36 | 320,775 |
| Ethereum → Solana | 2 | 1,158 | 9 | 39 | 342,826 |
| Solana → Ethereum | 1 | 669 | 7 | 49 | 402,611 |
| Solana → Ethereum | 2 | 743 | 9 | 52 | 465,219 |

Static and lookup accounts together count toward the limit of 64 account locks. The inbound
sizes assume that Chainlink's OffRamp lookup table lists the verifier's program, config and
source-chain accounts, which the test adds to its own table. Without them a message is about 93
bytes larger and does not fit inline on either interface. Each further verifier signature adds 64
bytes, so there is room for one more at best. Larger messages need the OffRamp's buffered
execution.

## Unverified

- **Public testnet round trip.** The Base Sepolia ↔ Solana Devnet run verifies live
  relay, deployment and registry configuration on the target lanes.
- **Compute.** Each inbound message now also pays for BUFFER accrual and the market-stats
  refresh. Check that the destination gas / compute configured for this token on
  Solana-bound lanes covers it. Otherwise executions fail and need manual execution. In the
  local test the forked Ethereum OnRamp gave its message a limit of 650,000, which is enough.
  Other source chains are not checked.
- **Gas on the EVM side.** The forked Ethereum OffRamp used about 333,000 gas to execute a
  return message. The production value that the Solana Router puts in the message comes from
  Chainlink's FeeQuoter or from the pool's `dest_gas_overhead`, and is not checked.
- **CPI depth.** Offramp or router (1) → pool (2) → onreapp (3) → token program (4).
  Verify this call stack on the target cluster.
- **Interface 2 features.** The round trip on interface 2 uses the defaults. Pool CCVs, pool fees,
  faster-than-finality limits and buffered execution are not tested with the settlement.
- **Other mints on interface 2.** The round trip covers ONyc. For Token-2022 mints, and for
  managed tokens without selected market stats or a multisig, only the resolved addresses are
  tested.
- **The OffRamp's lookup table.** Whether Chainlink's production table lists the verifier accounts
  (see "Pool lookup table").
- **1.6 lanes on interface 2.** A send is only simulated, with the 2.1.1 Router's 1.6 instruction.
  Execution on the 1.6 OffRamp is checked only against its source.
- **Account locks.** The execute transaction locks 15 more accounts, minus duplicates. A wallet or
  program that adds more than three accounts to an interface 2 send exceeds the limit of 64.

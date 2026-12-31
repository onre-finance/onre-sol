# OnRe CCIP testnet rollout

Run this checklist in order for Base Sepolia mONyc ↔ Solana `devnet-test` mock ONyc.
Record the release commit, deployed pool addresses, proposal and execution IDs, and both CCIP message IDs.

## 1. Confirm the starting state

Snapshot taken on 2026-12-21 at Base Sepolia block `74638298` and Solana Devnet finalized slots `535475208–535475679`.

| | Base Sepolia | Solana Devnet |
|---|---|---|
| Network | Chain ID `84532` | `NETWORK=devnet-test` |
| CCIP selector | `10344971235874465080` | `16423721717087811551` |
| Token, 9 decimals | `0x3D6b4235A796563781ADf6505882e5d45867FE49` | `6WLYBF2o3RSkZ9SoNhhFYxUPYzLaa83xSTZ3o46cg4CN` (legacy SPL Token) |
| BUFFER controller | Diamond `0x3DBd1B71332f7935dc2DAeFD16C353Ba055d690D` | onreapp `J24jWEosQc5jgkdPm3YzNgzQ54CqNKkhzKy56XXJsLo2` |
| Operator | Safe `0x99CDC01fF619EB512F50161B296D0910a5b06738` | Squads boss `97RmNBHhvSKa6px49mD66DeBrjc691yDVzXDkvANah85` |

- [ ] Re-read both directions in the CCIP Directory and confirm the live router and security program addresses before building transactions. At the snapshot both lanes were operational, Base → Solana on 1.6.3 and Solana → Base on 1.6.0. [Base Sepolia](https://docs.chain.link/ccip/directory/testnet/chain/ethereum-testnet-sepolia-base-1) · [Solana Devnet](https://docs.chain.link/ccip/directory/testnet/chain/solana-devnet)
- [ ] On Base, confirm mONyc points to the initialized Diamond controller and the Safe is both `getCCIPAdmin()` and a holder of `DEFAULT_ADMIN_ROLE`. At the snapshot the registry had no pool, administrator or pending administrator, and no pool had mONyc mint or burn roles.
- [ ] On Solana, confirm the live program and its upgrade authority (the same Squads vault at the snapshot). Read the Squads vault from `State::boss` before signing. It differs from the `boss` in the checked-in network config. Confirm the mint's OnRe mint-authority PDA, and the absence of a router token registry, mint multisig and bridge settler. On 2026-12-30 the live program was verified to be byte-identical to the `make build-devnet-test` build of commit `a4592a6`, so it has both bridge instructions. At the snapshot, the managed mint, per-mint BUFFER, supply exclusions and USD Pricer instance 0 already existed. The legacy BUFFER was active and the three per-mint BUFFER ATAs were missing. [Network configuration](../scripts/utils/network-config.ts)
- [ ] Fund the deployment payers, Safe and Squads execution flow as needed, and prepare senders and receivers on both chains with test tokens, native gas and the selected CCIP fee token.

## 2. Prepare both pools and migrate Solana

- [ ] **Base pool and admin.** Deploy Chainlink's standard 1.6-compatible `BurnMintTokenPool` for the existing mONyc with 9 local decimals, the Base Sepolia Router and RMN proxy, and the intended pool owner. The mONyc mint and burn functions already notify the BUFFER controller. From the Safe, call `RegistryModuleOwnerCustom.registerAdminViaGetCCIPAdmin(mONyc)`, then `TokenAdminRegistry.acceptAdminRole(mONyc)` and `mONyc.grantMintAndBurnRoles(basePool)`. Read the pool's token, version, owner, Router and RMN configuration, and confirm the registry administrator and both token roles. [Chainlink EVM registration guide](https://docs.chain.link/ccip/concepts/cross-chain-token/evm/registration-administration)
- [ ] **Solana releases.** The devnet-test onreapp already runs this release (see section 1), so the caller changes in steps 1–2 of the transition checklist are due now: the new `mint_to` accounts and the new account list of the exclusion refresh. For a later onreapp change, run `rtk make build-devnet-test` from the repository root and upgrade it as the transition checklist describes. Build the custom pool with `onre-devnet-test`, which declares its Devnet program ID `GKMgcFEez9Lh4PDmHheMqGQavFyYqCpvfJDahdoo8q9Z`, then deploy that artifact with the matching program keypair. Verify the deployed ID and `type_version` (`2.1.1-onre.1`). [Transition checklist](../docs/MODULAR_TRANSITION_CHECKLIST.md#a-upgrade-nobody-notices) · [Pool build and IDL](README.md#build)
- [ ] **Pool upgrade authority.** Before initializing the pool, transfer its upgrade authority to the Squads vault that holds onreapp's, `97RmNBHhvSKa6px49mD66DeBrjc691yDVzXDkvANah85`, and verify it with `solana program show`. Then `solana program dump` the deployed pool and compare its sha256 with the release build. The ID and `type_version` checks above are not enough, because a hot key could still upgrade the pool after them. [Commands and reasons](README.md#custody)
- [ ] **Solana pool state.** As Squads vault transactions, run `init_global_config` with the Devnet Router and RMN Remote and `initialize` for mock ONyc. The vault signs as the upgrade authority, pays the rent, and becomes the pool's `owner` and `rate_limit_admin`. Create the legacy SPL Token ATA for the pool signer PDA as its owner. Record the per-mint pool config PDA derived from `["ccip_tokenpool_config", mint]` and the signer PDA from `["ccip_tokenpool_signer", mint]` under the custom pool program. [Pool instructions](programs/burnmint-token-pool/src/lib.rs) · [Chainlink Solana setup](https://docs.chain.link/ccip/v1/svm/tutorials/cross-chain-tokens/production-multisig-tutorial)
- [ ] **Prepare the Solana BUFFER switch.** Complete the applicable legacy-to-modular prerequisites, including caller and worker compatibility, modular offer readiness, Pricer alignment and draining all pending legacy redemptions. Verify the existing per-mint BUFFER, selected market stats and supply exclusions. Prepare an ALT-backed Squads transaction for the irreversible switch as described in steps 18–19, including retirement of the legacy offers in the same transaction. The switch creates any missing reserve, management-fee and performance-fee ATAs. Verify the switch flag, all three ATAs, and the post-switch worker and mint flows before changing mint authority. [Transition checklist](../docs/MODULAR_TRANSITION_CHECKLIST.md)
- [ ] **Solana registry and mint authority.** Before the handoff below, verify that the pool's upgrade authority, `owner` and `rate_limit_admin` are the Squads vault, that `proposed_owner` is empty, and that `router` and `rmn_remote` are the Devnet addresses. Any of the three roles in another key could mint ONyc or lift the limits on minting once the pool signer has mint power. Create the legacy SPL Token 1-of-2 mint multisig with exactly the OnRe mint-authority PDA and the custom pool signer PDA. Check all surviving mint callers pass it before the flip. As boss, call `set_managed_token_bridge_settler` with the pool signer PDA and verify the stored key. Arrange the router token-admin proposal with Chainlink, or rehearse the self-service proposal in the atomic Squads handoff below. The router's `owner_propose_administrator` requires the current mint authority as signer, so the Squads boss must sign while it holds mint authority.
  1. In one Squads transaction, call `transfer_mint_authority_to_boss`. For the self-service route, execute `owner_propose_administrator` now with the boss as mint authority and the intended pending registry admin. Then use SPL Token `SetAuthority(MintTokens)` from the boss to the prepared multisig and call `enable_managed_token_mint_multisig`.
  2. Have the pending administrator call `accept_admin_role_token_admin_registry`. Verify the accepted administrator, the SPL mint's authority and the configured multisig. [OnRe authority handoff](../docs/MODULAR_TRANSITION_CHECKLIST.md#f-optional-ccip-mint-multisig-any-time-after-step-19) · [Router admin proposal](https://github.com/smartcontractkit/ccip-solana-bs58-generator/blob/main/docs/commands/router/owner-propose-administrator.md)

## 3. Connect and register the pools

- [ ] **Base remote.** As Base pool owner, use `applyChainUpdates` for Solana selector `16423721717087811551`. Encode the Solana mint and the Solana per-mint pool config PDA as 32-byte values decoded from their base58 addresses. Use the config PDA as the remote pool value, and use the mint as the remote token value.
- [ ] **Solana remote.** As Solana pool owner, call `init_chain_remote_config` for Base selector `10344971235874465080` with the 32-byte ABI-encoded mONyc address (12 leading zero bytes followed by the 20-byte address), 9 remote decimals and an empty remote pool list. Then use `append_remote_pool_addresses` with the raw 20-byte Base pool address. On 1.6 lanes the DON supplies the raw 20-byte source pool address. On 2.0 lanes the OffRamp normalizes the padded source pool address to 20 bytes before calling the pool's legacy interface. Read both pools' remote token and remote pool values back and compare the bytes. [OffRamp source pool normalization](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/contracts/programs/ccip-offramp/src/instructions/execute/token_transfer.rs#L293-L305) · [Upstream OffRamp fixture](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/contracts/tests/ccip/offramp_test.go#L1292-L1305)
- [ ] **Rate limits.** Configure and read back inbound and outbound buckets on both pools. Base configures them in `applyChainUpdates` or the pool's rate-limit setter. Solana uses `set_chain_rate_limit`. Use agreed devnet capacities and refill rates in 9-decimal base units, with the smoke-test amount within both the source outbound and destination inbound capacity.
- [ ] **Solana ALT and registration.** Populate the pool ALT with Chainlink's indices 0–9, followed by the OnRe accounts at exact indices 10–24. Preserve repeated addresses, including the mint and token program. Check the actual table addresses and order on-chain once the extension is active. As registry admin, call router `set_pool` with the ALT and writable indexes `[4,7,13,17,19,20,21,22,23]` for this ONyc mint. Append the interface 2 entries from index 25, create the pool's fee vault ATA for each fee token, then call `set_pool_interface_implementation` with interface **2 / WithoutExtendedLookupTable**. Read back the ALT, the bitmap and the interface. At the snapshot both lanes ran CCIP 1.6, which keeps calling the v1 instructions with the ALT's accounts, so indices 10–24 and their writable bits stay required. If interface 2 causes a problem, go back to interface 1 / NoResolution, and in the same Squads transaction register an ALT with only indices 0–24, because interface 1 locks every ALT entry. Going back drops the settings of the next item, and the OffRamp rejects messages in flight with token receiver usage `UseAsIs` until interface 2 is restored. [Going back](README.md#pool-interface) [Upstream ALT order](https://docs.chain.link/ccip/v1/svm/tutorials/cross-chain-tokens/production-multisig-tutorial#step-4-create-address-lookup-table) · [Pinned v1 pool writable indexes](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/contracts/utils/tokens/tokenpool.go#L157) · [OnRe ALT indices](README.md#pool-lookup-table) · [Pool interface](README.md#pool-interface)
- [ ] **Interface 2 settings.** A send on interface 2 has room for only one outbound CCV: ask Chainlink which default and mandated CCVs the lane has. Record the owner's decisions on CCVs, allowed finality, pool fees and separate faster-than-finality limits for this lane, or that the defaults stay. Only if something differs from the defaults, call `init_chain_config_v2` as the pool owner (for separate faster-than-finality limits, `init_chain_config_override` and `set_chain_config_override_rate_limit`) and read the accounts back. [Defaults and decisions](README.md#what-an-operator-configures-for-interface-2)
- [ ] **Base registration.** From the Safe, call `TokenAdminRegistry.setPool(mONyc, basePool)`. Read back the registered pool and verify each chain sees the expected remote configuration, with Solana's pool config PDA on the Base side.

## 4. Execute and reconcile both directions

- [ ] Prepare an existing receiver ATA for mock ONyc and a funded Base sender. Quote and simulate a small token-only Base → Solana send, approve the Base Router for the transfer, and submit. Record the source transaction, CCIP message ID and destination execution signature. Wait for successful execution before sending back. Repeat Solana → Base with the funded mock ONyc account and a Base receiver. [Chainlink CCIP Explorer](https://docs.chain.link/ccip/v1/tools-resources/ccip-explorer)
- [ ] For each leg, check the exact base-unit sender debit and receiver credit, source burn and destination mint. On Base, verify the controller ran with the token operation and reconcile supply changes with any controller accrual. On Solana, verify the logs place `settle_managed_token_buffer_for_bridge` before the pool's SPL mint or burn and reconcile `supply_after = supply_before + buffer_minted ± bridge_amount`. Check the BUFFER timestamp and `previous_supply`, and compare market-stats circulating supply with post-bridge supply minus cached exclusions. Check the next nonzero accrual interval against the new supply baseline.
- [ ] Capture actual compute units, logs and transaction account/lookup usage for the Solana send and receive, including an execution that accrues BUFFER tokens. Compare the inbound execution with the configured destination budget. If the relayed execution runs out of compute, record the failure, correct the budget with Chainlink as needed, and execute the existing message through CCIP's manual execution flow. Verify an automatic delivery under the corrected configuration.

## Local verification

From the repository root, `rtk pnpm test` rebuilds onreapp and runs its LiteSVM suite.
For just the onreapp bridge tests, wait for `rtk proxy anchor build` to finish, then use
`rtk cargo test -p onreapp --test mainnet_fork_transition a_bridge_settle_`.
These tests cover the next accrual baseline and market stats after a bridge mint or burn.
From `ccip/`, run `rtk cargo test --locked -p burnmint-token-pool --lib` for the
pool's instruction-encoding, account-order and program ID tests. Run it again with
`--features onre-devnet-test`: without it, the program ID test covers only the placeholder.
See [pool build instructions](README.md#build) for the sBPF artifact.

**Solana validator smoke test.** On Agave 4.1.2, both local binaries loaded as
executable programs with ProgramData bytes matching the artifacts. A signed local
`simulateTransaction` with `sigVerify: true`, no instruction accounts and instruction
data `81fb08f37ae5fca4` (hex) returned `burnmint-token-pool 2.1.1-onre.1` from the pool's
`type_version` instruction.

```bash
solana-test-validator --bind-address 127.0.0.1 --ledger "$LOCAL_LEDGER" --rpc-port 8899 \
  --upgradeable-program "$ONREAPP_ID" "$ONREAPP_SO" "$LOCAL_UPGRADE_AUTHORITY" \
  --upgradeable-program "$POOL_ID" "$POOL_SO" "$LOCAL_UPGRADE_AUTHORITY"
```

Set each ID to the corresponding binary's declared program ID and select the pool
build feature that targets `ONREAPP_ID`. Use a fresh ledger path and a throwaway local
upgrade-authority public key so initialization can be tested later. Allow the validator
to advance (the smoke test waited for confirmed slot 5), fund a local payer, and simulate
the version instruction against the loopback RPC. With the official release artifacts
loaded alongside the OnRe pool, version simulations returned `ccip-router 2.1.1`,
`ccip-offramp 2.1.1` and `burnmint-token-pool 2.1.1-onre.1`. [Chainlink Solana release artifacts](https://github.com/smartcontractkit/chainlink-ccip-solana/releases/tag/contracts%2Fv2.1.1)

### Local mainnet integration test

`TestOnReMainnetRoundTrip` starts from production state on both chains. It upgrades the
onreapp deployed on mainnet to your build, runs the ONyc transactions of the
[transition checklist](../docs/MODULAR_TRANSITION_CHECKLIST.md), then bridges 1 ONyc from
Ethereum to Solana and back with the pool on interface 1. A boss proposal then moves the pool to
interface 2 and later back to 1, and the round trip runs again after each move. All ramp transactions use CCIP's own account
resolution, and the test checks which pool instructions ran. On interface 2 it also simulates a
CCIP 1.6 send.

You need Agave 4.1.2 (`solana` and `solana-test-validator`) and Foundry Anvil 1.10.1 on your
PATH. The [runner](integration/run.sh) uses Go 1.27.1 and can fetch it on Apple Silicon.
From the repository root, build both programs for mainnet, fetch the Squads fixtures and run
the test once the builds have finished.

```bash
rtk proxy anchor build
(
  cd ccip
  rtk cargo build-sbf --manifest-path programs/burnmint-token-pool/Cargo.toml \
    --arch v3 --tools-version v1.57 --sbf-out-dir target/deploy -- --locked
)
rtk proxy bash scripts/mainnet-fork/fetch-squads.sh
CCIP_ETHEREUM_FORK_BLOCK=$(rtk proxy cast block-number --rpc-url https://ethereum-rpc.publicnode.com) \
  rtk proxy bash ccip/integration/run.sh "$(mktemp -d)"
```

The scratch directory holds the pinned Chainlink checkout, its verified release artifacts and
the Go caches. Reuse it to skip the downloads.

**Ethereum.** Anvil forks mainnet with the deployed ONyc, OnRe Diamond and CCIP 2.0 Router,
OnRamp and OffRamp. Without `CCIP_ETHEREUM_FORK_BLOCK` the fork uses block `26679399`, which
needs an archive RPC in `CCIP_ETHEREUM_RPC_URL`. The default public endpoint answers HTTP 403
for blocks that old, so pass a recent one. The test deploys and registers a standard
BurnMintTokenPool 2.0.0, connects ONyc to its BUFFER with a 20% test APR, and gives the
CommitteeVerifier a local signer for the Solana lane.

**Solana.** The validator loads the accounts and the program binary of the
[mainnet snapshot](../programs/onreapp/tests/fixtures/mainnet/README.md) at genesis. The test
checks each account and the program's bytecode through RPC before it sends a transaction.
The Chainlink programs, the pool and the verifier are local copies, not the deployed ones.

**Squads.** The boss and the program's upgrade authority are vaults of two different Squads
v4 multisigs. The mainnet Squads program runs every proposal, with each multisig's address,
vault, threshold and permissions. The copies differ from production in two ways:

- test keys replace the members;
- the upgrade multisig has no time lock. Production waits 6 hours between approval and
  execution, which the local clock cannot skip. The test first checks that the fetched
  account still has the 6-hour lock.

**Upgrade.** The test uses the real CLI to write the buffer, hand it to the upgrade vault and
extend the program. The upgrade multisig then executes the loader's `Upgrade` with four
approvals. The deployed bytecode must match the mainnet binary before, and your build after.
The test runs CLI 4.1.2, while the checklist asks for 4.3.0 or newer in production.
Mainnet has not activated `ExtendProgramChecked`, which would require the vault's signature
to extend, so the validator has it deactivated too.

**Checklist coverage:**

| Step | Test function |
|---|---|
| 2 | `upgradeOnreapp` |
| 3, 4 | `registerWithMintLimits`; no limits transaction while `State` has no caps, as on mainnet |
| 5 | `createPricerFromMainOffer` |
| 6, 7, 8 | `createPerMintAccounts` |
| 9 | `createMintMultisig` |
| 18, 19 | `switchBufferAndRetireOffers` |
| 20 | `assertOffersRetired`; pending redemption requests are only logged |
| 21 | `createUserTokenAccount` refreshes the market stats once |
| 22 | `enableBufferAccrual`, only `set_managed_token_buffer_settings` |
| 25 | `assertStartingState` and `assertOnreAccounting`, for the supply and the NAV |
| 26 | `connectPool` on interface 1, then `moveToInterfaceV2` and `returnToInterfaceV1` |
| 27 | `moveMintAuthorityToMultisig` |

Steps 1 and 24 are client work. The test does not run:

- the modular offers and the partner migration (10–17);
- the worker's settle and exclusion refresh (21), and the NAV burn (22);
- the moves out of the legacy vaults (23);
- the trades, `mint_to` and `settle_managed_token_buffer` checks (25, 28);
- a rollback.

**BUFFER accrual.** Mainnet's BUFFER has a gross APR of 0, so with production settings no
transfer would accrue. After the transition a boss proposal sets a 20% gross APR, management
and performance fees of 100 and 1,000 basis points, and no high-water mark. Every transfer
must then mint to the reserve and to both fee vaults.

All transactions go to the two loopback nodes. The public RPCs only serve reads. Use section 4
to verify the public lane, deployed programs, DON delivery and destination budgets.

Set `CCIP_SOLANA_FIXTURES_DIR` to test against another capture. It must predate step 3 of
the checklist. The directory needs `mainnet/snapshot.bin`, `mainnet/onreapp_mainnet.so`,
`squads/squads_v4.so`, `squads/multisig.bin` and `squads/upgrade_multisig.bin`. To capture
into scratch space, install the JavaScript dependencies and run:

```bash
repo_root="$PWD"
capture=$(mktemp -d)
mkdir -p "$capture/target/idl"
cp target/idl/onreapp.json "$capture/target/idl/"
(cd "$capture" && "$repo_root/node_modules/.bin/tsx" "$repo_root/scripts/mainnet-fork/snapshot.ts")
rtk proxy bash scripts/mainnet-fork/fetch-squads.sh "$capture/programs/onreapp/tests/fixtures/squads"
CCIP_SOLANA_FIXTURES_DIR="$capture/programs/onreapp/tests/fixtures" \
  rtk proxy bash ccip/integration/run.sh "$(mktemp -d)"
```

Set `SOL_MAINNET_RPC_URL` to choose the RPC of both capture scripts.

**EVM-only simulator.** The 17 smoke tests passed in [Chainlink Local v0.3.1](https://github.com/smartcontractkit/chainlink-local/tree/v0.3.1).
Run in a separate checkout with Foundry. Add `--offline` if solc 0.8.24 is already cached.

```bash
git clone --depth 1 --branch v0.3.1 https://github.com/smartcontractkit/chainlink-local.git
cd chainlink-local
git submodule update --init --depth 1
forge test --match-path 'test/smoke/ccip/*.t.sol'
```

In the sibling `onre-evm` checkout, the test
`forge test --offline --match-path test/ManagedToken.t.sol --match-test test_CcipPoolStyleBurnMintFlow`
also passed with a simulated pool caller.

The simulator routes on one EVM and exercises the token path as a `transferFrom`.
Use it for EVM sender and fee integration checks. [Simulator source](https://github.com/smartcontractkit/chainlink-local/blob/v0.3.1/src/ccip/CCIPLocalRouter.sol#L136)

**Hybrid CCIP stack.** The [upstream devenv pinned to this fork's base commit](https://github.com/smartcontractkit/chainlink-ccip-solana/tree/0d006df653df8e42b432fca13e93c33409ed6a5d/devenv)
supplies Anvil, a Solana validator and mock offchain services. Use Docker, Go 1.27.1, `yq`
and `just`, with a dedicated sibling `chainlink-ccv` checkout pinned to
`303b6d18e1141adb731765761bb24e2f60943c3e`. Use a dedicated Docker environment because
startup tears down the existing devenv. Clear `SMOKE_TEST_CONFIG` and external signing
environment variables before starting. The job distributor build requires access to its
internal GitHub repository or an existing `job-distributor:local` image. The repository returned HTTP 404 in the local access check and the image was absent. Only the Make
targets were dry-run here. [Job distributor build](https://github.com/smartcontractkit/chainlink-ccv/blob/303b6d18e1141adb731765761bb24e2f60943c3e/build/devenv/Justfile#L134)

```bash
make docker-build-contracts
make start-devenv
make test-smoke CASES='Test(EVM2Solana|Solana2EVM)/TokenTransfer/BurnMint-1[.]6[.]1'
make stop-devenv
```

The upstream fixture pairs the EVM 2.0.0 pool with the Solana 1.6.1 pool. [Upstream smoke fixture](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/devenv/tests/smoke/test_helpers.go#L257)

To test OnRe locally, substitute the OnRe binaries and provision the managed mint, BUFFER, Pricer,
multisig, bridge settler, custom ALT and matching EVM token and controller fixture. Run
section 4 on the public testnet lanes to verify the deployed Router, pool, ALT and
onreapp CPI together.

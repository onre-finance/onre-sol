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
- [ ] On Solana, confirm the live program and its upgrade authority (the same Squads vault at the snapshot). Read the Squads vault from `State::boss` before signing. It differs from the `boss` in the checked-in network config. Confirm the mint's OnRe mint-authority PDA, and the absence of a router token registry, mint multisig and bridge settler. At the snapshot, both bridge instructions from this PR were missing from the deployed program. The managed mint, per-mint BUFFER, supply exclusions and USD Pricer instance 0 already existed. The legacy BUFFER was active and the three per-mint BUFFER ATAs were missing. [Network configuration](../scripts/utils/network-config.ts)
- [ ] Fund the deployment payers, Safe and Squads execution flow as needed, and prepare senders and receivers on both chains with test tokens, native gas and the selected CCIP fee token.

## 2. Prepare both pools and migrate Solana

- [ ] **Base pool and admin.** Deploy Chainlink's standard 1.6-compatible `BurnMintTokenPool` for the existing mONyc with 9 local decimals, the Base Sepolia Router and RMN proxy, and the intended pool owner. The mONyc mint and burn functions already notify the BUFFER controller. From the Safe, call `RegistryModuleOwnerCustom.registerAdminViaGetCCIPAdmin(mONyc)`, then `TokenAdminRegistry.acceptAdminRole(mONyc)` and `mONyc.grantMintAndBurnRoles(basePool)`. Read the pool's token, version, owner, Router and RMN configuration, and confirm the registry administrator and both token roles. [Chainlink EVM registration guide](https://docs.chain.link/ccip/concepts/cross-chain-token/evm/registration-administration)
- [ ] **Solana releases.** Run `rtk make build-devnet-test` from the repository root, upgrade the existing devnet-test onreapp with this PR, and verify both bridge instructions are in the release. Follow the upgrade and caller coordination in the transition checklist. Assign the custom pool a Devnet program ID in `declare_id!` and `ccip/Anchor.toml`, build with `onre-devnet-test`, then deploy that artifact. Verify the deployed ID and `type_version` (`2.1.1-onre.1`). [Transition checklist](../docs/MODULAR_TRANSITION_CHECKLIST.md#a-upgrade-nobody-notices) · [Pool build and IDL](README.md#build)
- [ ] **Solana pool state.** As the pool program upgrade authority, run `init_global_config` with the Devnet Router and RMN Remote and `initialize` for mock ONyc. Create the legacy SPL Token ATA for the pool signer PDA as its owner. Set and verify the intended pool owner, using `transfer_ownership` and `accept_ownership` if needed. Record the per-mint pool config PDA derived from `["ccip_tokenpool_config", mint]` and the signer PDA from `["ccip_tokenpool_signer", mint]` under the custom pool program. [Pool instructions](programs/burnmint-token-pool/src/lib.rs) · [Chainlink Solana setup](https://docs.chain.link/ccip/v1/svm/tutorials/cross-chain-tokens/production-multisig-tutorial)
- [ ] **Prepare the Solana BUFFER switch.** Complete the applicable legacy-to-modular prerequisites, including caller and worker compatibility, modular offer readiness, Pricer alignment and draining all pending legacy redemptions. Verify the existing per-mint BUFFER, selected market stats and supply exclusions. Prepare an ALT-backed Squads transaction for the irreversible switch as described in steps 18–19, including retirement of the legacy offers in the same transaction. The switch creates any missing reserve, management-fee and performance-fee ATAs. Verify the switch flag, all three ATAs, and the post-switch worker and mint flows before changing mint authority. [Transition checklist](../docs/MODULAR_TRANSITION_CHECKLIST.md)
- [ ] **Solana registry and mint authority.** Create the legacy SPL Token 1-of-2 mint multisig with exactly the OnRe mint-authority PDA and the custom pool signer PDA. Check all surviving mint callers pass it before the flip. As boss, call `set_managed_token_bridge_settler` with the pool signer PDA and verify the stored key. Arrange the router token-admin proposal with Chainlink, or rehearse the self-service proposal in the atomic Squads handoff below. The router's `owner_propose_administrator` requires the current mint authority as signer, so the Squads boss must sign while it holds mint authority.
  1. In one Squads transaction, call `transfer_mint_authority_to_boss`. For the self-service route, execute `owner_propose_administrator` now with the boss as mint authority and the intended pending registry admin. Then use SPL Token `SetAuthority(MintTokens)` from the boss to the prepared multisig and call `enable_managed_token_mint_multisig`.
  2. Have the pending administrator call `accept_admin_role_token_admin_registry`. Verify the accepted administrator, the SPL mint's authority and the configured multisig. [OnRe authority handoff](../docs/MODULAR_TRANSITION_CHECKLIST.md#f-optional-ccip-mint-multisig-any-time-after-step-19) · [Router admin proposal](https://github.com/smartcontractkit/ccip-solana-bs58-generator/blob/main/docs/commands/router/owner-propose-administrator.md)

## 3. Connect and register the pools

- [ ] **Base remote.** As Base pool owner, use `applyChainUpdates` for Solana selector `16423721717087811551`. Encode the Solana mint and the Solana per-mint pool config PDA as 32-byte values decoded from their base58 addresses. Use the config PDA as the remote pool value, and use the mint as the remote token value.
- [ ] **Solana remote.** As Solana pool owner, call `init_chain_remote_config` for Base selector `10344971235874465080` with the 32-byte ABI-encoded mONyc address (12 leading zero bytes followed by the 20-byte address), 9 remote decimals and an empty remote pool list. Then use `append_remote_pool_addresses` with the raw 20-byte Base pool address. On 1.6 lanes the DON supplies the raw 20-byte source pool address. On 2.0 lanes the OffRamp normalizes the padded source pool address to 20 bytes before calling the pool's legacy interface. Read both pools' remote token and remote pool values back and compare the bytes. [OffRamp source pool normalization](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/contracts/programs/ccip-offramp/src/instructions/execute/token_transfer.rs#L293-L305) · [Upstream OffRamp fixture](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/contracts/tests/ccip/offramp_test.go#L1292-L1305)
- [ ] **Rate limits.** Configure and read back inbound and outbound buckets on both pools. Base configures them in `applyChainUpdates` or the pool's rate-limit setter. Solana uses `set_chain_rate_limit`. Use agreed devnet capacities and refill rates in 9-decimal base units, with the smoke-test amount within both the source outbound and destination inbound capacity.
- [ ] **Solana ALT and registration.** Populate the pool ALT with Chainlink's indices 0–9, followed by the OnRe accounts at exact indices 10–24. Preserve repeated addresses, including the mint and token program. Check the actual table addresses and order on-chain once the extension is active. As registry admin, call router `set_pool` with the ALT and writable indexes `[4,7,13,17,19,20,21,22,23]` for this ONyc mint. Read back the ALT and bitmap and verify pool interface **1 / NoResolution**. Interface 1 forwards the settlement accounts on the target lanes. [Upstream ALT order](https://docs.chain.link/ccip/v1/svm/tutorials/cross-chain-tokens/production-multisig-tutorial#step-4-create-address-lookup-table) · [Pinned v1 pool writable indexes](https://github.com/smartcontractkit/chainlink-ccip-solana/blob/0d006df653df8e42b432fca13e93c33409ed6a5d/contracts/utils/tokens/tokenpool.go#L157) · [OnRe ALT indices](README.md#pool-lookup-table)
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
pool's instruction-encoding and account-order tests. See [pool build instructions](README.md#build)
for the sBPF artifact.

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

### Focused Solana CCIP integration

From the repository root, build both programs for the program IDs used by the local
fixture. Use the default onreapp build and build the pool without a network feature.
With Agave 4.1.2's `solana-test-validator` on your PATH, run the integration script
in a dedicated scratch directory.

```bash
rtk proxy anchor build
(
  cd ccip
  rtk cargo build-sbf --manifest-path programs/burnmint-token-pool/Cargo.toml \
    --arch v3 --tools-version v1.57 --sbf-out-dir target/deploy -- --locked
)
rtk proxy bash ccip/integration/run.sh "$(mktemp -d)"
```

The [runner](integration/run.sh) populates the scratch directory with the pinned
Chainlink checkout, verified release artifacts and a Go build cache. It uses Go
1.27.1 and can fetch that version on Apple Silicon. Reuse the same directory to
keep the downloads and caches between runs.

`TestOnReBridge` uses the pinned CCIP 2.1.1 Router and OffRamp with onreapp and the custom
BurnMint pool on native `solana-test-validator`. The test uses the v2 ramp entry points
and pool interface 1 (`NoResolution`), with the OnRe accounts in the registered pool ALT.
The receive case submits a synthetic EVM message signed with the local verifier fixture.
Both cases run with the native validator alone, without Anvil, Surfpool, Docker or a DON.
Both cases check that BUFFER accrual runs before the bridge mint or burn, then compare
the receiver or sender balance, mint supply, BUFFER supply baseline and circulating supply
against the confirmed transaction. Successful local runs used 345,582–396,582 compute
units for the Router burn and 263,028–309,531 for the OffRamp mint. These are sample
measurements, and fresh fixture keys can change them. Verbose output records transaction
sizes, compute units and signatures. [Integration test](integration/onre_bridge_test.go)

The fixture also adds three verifier accounts to the local OffRamp ALT so the inline
message and its verification data fit in one transaction. The original fixture exceeded
Solana's 1,232-byte limit, and the final receive transaction was 1,150 bytes. The
registered pool ALT supplies the OnRe settlement accounts.
Use section 4 to verify transaction packing, compute budgets and relay on the public 1.6 lanes.

### Local Base Sepolia fork round trip

Build both local Solana artifacts as above and put Foundry Anvil 1.10.1 on your PATH.
The runner uses the same Agave 4.1.2 and Go 1.27.1 setup as the standalone Solana test.

```bash
rtk proxy bash ccip/integration/run.sh "$(mktemp -d)" --roundtrip
```

Anvil forks Base Sepolia at block `74698000` via `https://base-sepolia-rpc.publicnode.com`.
Set `CCIP_BASE_SEPOLIA_RPC_URL` to an archive RPC that serves the pinned block if
needed. Use `CCIP_BASE_SEPOLIA_FORK_BLOCK` to select a different compatible block.
The runner uses a fresh loopback port for Anvil and stops it when the test ends.
The upstream RPC serves fork reads, and all transaction submissions go to the
local nodes using fixture signers or fork account impersonation.

`TestOnReRoundTrip` sends 1 mONyc to an existing Solana ATA and back in a token-only
round trip. It uses the deployed mONyc, OnRe Diamond and Base Router state on the
fork with a locally deployed and registered BurnMint pool. The fork funds the Base
sender through a temporary mint role and revokes that role before the send.
The test translates the Base CCIP receipt from the 1.6 source format to the local
Solana 2.1.1 verifier envelope. On return it uses the Solana Router event to build
an OCR report for a separate 1.6 OffRamp on the fork, with local test oracle signers
and an execution transmitter. The return fixture uses no RMN blessing and assumes
a destination pool gas budget of 1,000,000. The test drives the Solana pool's BUFFER
settlement and the EVM pool's mONyc burn and mint through the controller.
[Round-trip test](integration/roundtrip_test.go)

The local relay maps fixture selectors and ramps and computes the destination-format
message ID. Section 4 covers the public 1.6 lanes, including deployed
configuration, DON delivery, and destination transaction budgets.

### Local Ethereum mainnet fork round trip

Use the same Solana artifacts, Agave, Go and Anvil setup as for the Base Sepolia
round trip. You can reuse the scratch directory when switching runner modes.

```bash
rtk proxy bash ccip/integration/run.sh "$(mktemp -d)" --ethereum
```

`TestOnReEthereumRoundTrip` starts a fresh loopback Anvil fork at Ethereum block
`26679399` (chain ID `1`) via `https://ethereum-rpc.publicnode.com`. The pinned
block requires an archive RPC serving that block. The default endpoint returned
HTTP 403 on historical state reads during the dual-fork rehearsal. Set
`CCIP_ETHEREUM_RPC_URL` to a working archive RPC or use
`CCIP_ETHEREUM_FORK_BLOCK` to select a recent block with compatible contract state.
The fork uses the deployed ONyc, OnRe Diamond and CCIP Router, including Ethereum's
2.0.0 OnRamp `0xc3423F3FB30857D9C14717b119884b1B63d250b7` and OffRamp
`0x408428bca0e24A25ac8baAc1b70f64AF257717c3`. At the pinned block ONyc has no
BUFFER controller or registered CCIP pool, and the Diamond's BUFFER for ONyc is
uninitialized. The fixture initializes and connects the BUFFER, sets a 20% test
gross APR, and advances the next block timestamp by 60 seconds before each
Ethereum leg. Both the burn and the mint must show positive BUFFER accrual.
The fixture also registers a standard
BurnMintTokenPool 2.0.0, grants it ONyc mint and burn roles, and configures the
remote Solana mint, pool and rate limits. The sender's temporary funding mint
role is revoked before the send.

The [round-trip test](integration/eth_roundtrip_test.go) sends 1 ONyc to a local
Solana token account and back. It submits each source message's original CCIP v2
bytes and checks the corresponding destination success event against the source
message ID. The local Solana verifier uses a
test signer, and the Ethereum fork's CommitteeVerifier is reconfigured with a
one-signature quorum for the Solana selector. All writes go to loopback Anvil and
the local Solana validator, with local fixture keys or fork account impersonation.
The upstream Ethereum RPC serves fork reads. The round trip runs without a public
DON.

### Local dual-mainnet fork round trip

Use the same production-ID Solana artifacts, Agave, Go and Anvil setup as for
the other round trips. From the repository root, fetch the two Squads fixtures
and run the test.

```bash
rtk proxy bash scripts/mainnet-fork/fetch-squads.sh
rtk proxy bash ccip/integration/run.sh "$(mktemp -d)" --mainnet
```

For a provider with a short history window, resolve a recent block immediately
before the run. The provider must continue serving that block until the return
executes. Use an archive endpoint to repeat the run against the same block.

```bash
ethereum_rpc="${CCIP_ETHEREUM_RPC_URL:-https://ethereum-rpc.publicnode.com}"
ethereum_block=$(rtk proxy cast block-number --rpc-url "$ethereum_rpc")
CCIP_ETHEREUM_RPC_URL="$ethereum_rpc" CCIP_ETHEREUM_FORK_BLOCK="$ethereum_block" \
  rtk proxy bash ccip/integration/run.sh "$(mktemp -d)" --mainnet
```

`TestOnReMainnetRoundTrip` uses the pinned Ethereum fork described above and a
partial Solana fork built from the accounts in
[`snapshot.bin`](../programs/onreapp/tests/fixtures/mainnet/README.md).
The validator loads every captured account at genesis and verifies the data,
owners, lamports and executable flags through RPC before sending any Solana
transactions. It warps to the captured slot and uses its local clock for Unix
time. It installs the candidate onreapp binary at the production program
address, with the production program upgrade authority, and keeps the
captured ONyc mint, mint authority and `State::boss` intact at startup.

The production boss PDA signs via the actual Squads v4 executable. The fork
copies the production Squads multisig account and substitutes local member
public keys while retaining the member permissions, three-approval threshold
and vault address. The test drives the Solana migration and bridge setup
through Squads vault proposals. This covers the ONyc managed-token setup,
Pricer and supply exclusions, the BUFFER switch with legacy offer retirement,
and the router token-admin and SPL mint authority handoff. It checks final
legacy accrual against the change in supply and each legacy vault balance.
The test logs pending legacy redemption amounts. Draining those requests is a separate
prerequisite for the live switch in the
[transition checklist](../docs/MODULAR_TRANSITION_CHECKLIST.md).

The local CCIP programs, pools and verifier configuration support the
Ethereum ↔ Solana bridge rehearsal. All transactions, including Squads
proposals, approvals and executions, go to the two loopback nodes using test
signers or Ethereum fork impersonation. The public RPCs serve reads for the
fixtures and Ethereum fork.

Set `CCIP_FORK_TEST_ACCRUAL=1` to exercise positive reserve and fee minting on
Solana in both bridge directions. After the migration, a local Squads proposal
sets a test gross APR of 20%, management and performance fees of 100 and
1,000 basis points respectively, and disables the high-water mark.

Set `CCIP_SOLANA_FIXTURES_DIR` to a directory containing
`mainnet/snapshot.bin`, `squads/squads_v4.so` and `squads/multisig.bin` to use
a compatible capture. The default is `programs/onreapp/tests/fixtures`. The
capture needs legacy ONyc state before the one-way BUFFER and mint-authority
handoffs. The capture script includes both mints of each legacy ONyc offer
so the switch can retire every pair. To capture into scratch space, run this
from the repository root after building the OnRe IDL and installing the
JavaScript dependencies.

```bash
repo_root="$PWD"
capture=$(mktemp -d)
mkdir -p "$capture/target/idl" "$capture/scripts/mainnet-fork"
cp target/idl/onreapp.json "$capture/target/idl/"
cp scripts/mainnet-fork/fetch-squads.sh "$capture/scripts/mainnet-fork/"
(
  cd "$capture"
  "$repo_root/node_modules/.bin/tsx" "$repo_root/scripts/mainnet-fork/snapshot.ts"
  rtk proxy bash scripts/mainnet-fork/fetch-squads.sh
)
CCIP_SOLANA_FIXTURES_DIR="$capture/programs/onreapp/tests/fixtures" \
  rtk proxy bash ccip/integration/run.sh "$(mktemp -d)" --mainnet
```

Set `SOL_MAINNET_RPC_URL` to choose the Solana read RPC used by both capture
scripts. Use section 4 to verify the public lane, deployed programs,
production signers, DON delivery and destination budgets.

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

# OnreApp Solana Program

Program and client package version: **1.0.0**. The Rust crate version is the source
for generated IDL version metadata. This version bump does not change instruction
interfaces, account layouts, or the program ID.

A Solana smart contract built with [Anchor](https://www.anchor-lang.com/) that manages tokenized (re)insurance pools. The program enables the creation, management, and redemption of **ONyc tokens**, which represent fractional ownership in a regulated investment pool specializing in (re)insurance underwriting.

## Quick Start

```bash
# Build the program
anchor build

# Run the Rust LiteSVM integration tests
anchor build && cargo test --manifest-path programs/onreapp/Cargo.toml --tests

# Update program ID after changing keypair
anchor keys sync && anchor build
```

Lazy PDA initialization uses the SIMD-0312 `CreateAccountAllowPrefund` system
instruction so a prefunded PDA cannot block account creation. Deployments and
local validators must have the SIMD-0312 feature active.

## Program Structure

```
programs/onreapp/src/
├── lib.rs                    # Entry point — all program instructions declared here
├── state.rs                  # Global State account (boss, admins, approvers, kill switch)
├── model/                    # Reusable EVM-aligned configuration account types
├── constants.rs              # PDA seeds, limits, decimals
├── utils/                    # Token helpers, ed25519 signature parsing, approver verification
└── instructions/
    ├── initialization/       # initialize, initialize_permissionless_authority
    ├── buffer/               # BUFFER state, accrual, fee accounting, burn support
    ├── configurable_vault/   # Shared accounting vault destinations and withdrawals
    ├── configuration/        # Create reusable components, offers, and per-mint BUFFER state
    ├── execution/            # Modular take_offer accounts, validation, quotes, BUFFER and settlement
    ├── offer/                # make/take/disable offers, manage price vectors, fees
    ├── prop_amm/             # Prop AMM configuration, quotes, buy/sell execution
    ├── redemption/           # redemption offers, requests, fulfillment, cancellation
    ├── state_operations/     # Boss transfer, admin/approver management, kill switch, max supply
    ├── vault_operations/     # Deposit/withdraw tokens to legacy vaults and VaultConfig accounts
    ├── mint_authority/       # Transfer mint authority to/from program PDA, mint_to
    ├── market_info/          # Market stats refresh, exclusions, and shared metric calculations
    └── targeted_disable.rs   # Token-pair targeted disable controls
```

## Key Concepts

The modular account layouts, EVM mapping, and boss-authorized creation instructions
are documented in [`MODULAR_MODEL.md`](docs/MODULAR_MODEL.md). The new `take_offer`
provides [modular offer execution](docs/MODULAR_TAKE_OFFER.md), currently for
permissioned and permissionless NAV offers plus permissionless Prop AMM in both
directions. Prop AMM applies its curve symmetrically to buys and sells. NAV offers
can explicitly link the matching pair tracker for pressure relief without changing pricing.
Worker offers [charge the configured input fee at request creation](docs/MODULAR_TAKE_OFFER.md#worker-fulfillment-requests)
and escrow net input for partial or full fills at the current price.
Buy offers can refill a selected Liquidity VaultConfig target before issuance. Permissionless
execution uses the existing intermediary PDA and requires no approval.
Offers independently select [source and destination vaults](docs/OFFER_VAULT_ROLES.md).
Sources pay output inventory; destinations receive net input. NAV buys can mint
without a source and route input to Proceeds without a destination. Sells require
an asset source and burn managed input only when no destination is configured.
Both roles accept modular Liquidity, legacy ConfigurableVault or redemption custody.
Every managed mint uses its per-mint BUFFER if initialized, valued at its canonical
USD Pricer. ONyc has exactly one active BUFFER: the legacy singleton (also accrued by
modular execution) until a boss's one-way switch, then its per-mint BUFFER.
Modular market stats are opt-in per mint. Standalone settlement/settings and
market-stats selection are documented in
[MODULAR_TAKE_OFFER.md](docs/MODULAR_TAKE_OFFER.md#per-mint-buffer).
[VaultConfig deposit and withdrawal instructions](docs/VAULT_CONFIG_OPERATIONS.md)
support generic and per-mint BUFFER vaults. Anyone may deposit; withdrawals use the
fixed destination, with boss authorization required for Liquidity and BufferReserve.
Each modeled offer explicitly references a Pricer for its managed mint. The boss
chooses the external asset in that Pricer's denomination; no asset registration is required.

### Dynamic Pricing

Offers use up to 10 `OfferVector` entries with APR-based compound interest. Price grows over time using `base_price`, `apr` (scale = 6, where 10,000 = 1% and 1,000,000 = 100%), and `price_fix_duration`.

### Authority Structure

| Role               | Description                                                                |
| ------------------ | -------------------------------------------------------------------------- |
| `boss`             | Primary authority with full control (two-step transfer via propose/accept) |
| `admins[20]`       | Can enable the kill switch                                                 |
| `worker`           | Fulfills/cancels redemptions and settles BUFFER                             |
| `approvers`        | Trusted keys for regular-path approval verification (ed25519)              |

### Kill Switch Semantics

The kill switch is an emergency stop for guarded value-moving paths. The boss can enable or disable it; admins can only enable it.

When `state.is_killed == true`, the program rejects:

- offer execution: `take_offer`, `take_offer_v2`, `take_offer_permissionless_v2`
- Prop AMM quotes and execution: `quote_swap_buy`, `quote_swap_sell`, `open_swap_buy`, `open_swap_sell`
- redemption request movement: `create_redemption_request`, `fulfill_redemption_request`, `cancel_redemption_request`
- vault funding and recovery: `deposit_vault_config`, `withdraw_vault_config`, `offer_vault_deposit`, `offer_vault_withdraw`, `redemption_vault_deposit`, `redemption_vault_withdraw`
- BUFFER/configurable vault movement: `settle_buffer`, `deposit_reserve_vault`, `withdraw_reserve_vault`, `withdraw_configurable_vault`
- direct supply-changing and accrual-settling paths: `mint_to`, `burn_for_nav_increase`, `set_buffer_gross_apr`, `set_buffer_fee_config`

The kill switch does not pause every instruction. Governance and configuration-only instructions such as authority changes, admin/approver management, offer configuration, targeted disable, supply-cap configuration, and mint-authority transfer remain callable according to their normal access control.

### Token Support

Most token movement paths use the SPL Token interface and can work with **SPL Token** or **Token-2022** mints. Redemption offer/request token-in setup and market-stats recomputation for ONYC require the classic SPL Token program.

Token-2022 mints with non-zero transfer fees are rejected by guarded token-moving paths that cannot safely account for transfer-fee deltas, including offer execution, redemption operations, vault deposits/withdrawals, Prop AMM quotes/execution, BUFFER reserve movement, and configurable-vault withdrawals.

### Redemption Request Identity

`create_redemption_request` takes a frontend-generated random request ID of exactly 32 UTF-8 bytes (use a UUID without hyphens). Its PDA is derived from `redemption_request`, the redemption-offer PDA, the redeemer public key, and the request ID bytes. Persist the request ID and resulting PDA in the backend so a worker can fulfill it and the frontend can cancel it. This is a breaking account-layout and instruction change; resolve all pending redemption requests before upgrading to this version.

### BUFFER Yield Model

Prop AMM and BUFFER cover different high-level needs. Prop AMM is the immediate
liquidity surface for enabled ONyc markets: users can buy or sell through
automated quotes while accounting stays separate from regular offer flows.
BUFFER is the reserve-growth surface: it settles time-based reserve accrual
before ONyc supply changes and keeps reserve, management fee, and performance
fee accounting separate from redemption liquidity.

The BUFFER module stores two separate inputs for accrual:

| Field           | Source                                                             |
| --------------- | ------------------------------------------------------------------ |
| `gross_apr`     | Set by `set_buffer_gross_apr`; capped at `1_000_000` (100%)         |
| `current_yield` | Read from the active APR on `state.main_offer`                    |

`state.main_offer` must be set before `mint_to` or `initialize_buffer`; both instructions validate the supplied offer against the configured address. It can be updated later with `set_main_offer`, and it must always point to an offer whose `token_out_mint` is ONyc. Every BUFFER-aware path uses `state.main_offer` for global accrual and market statistics. When the path executes a different offer, that offer still determines the user's trade or redemption price.

Typical on-chain BUFFER setup order:

1. create the ONyc offer
2. set `state.main_offer`
3. call `initialize_buffer`
4. call `set_buffer_gross_apr`
5. optionally call `set_buffer_fee_config`

`set_buffer_fee_config` also controls whether the performance fee uses the
high-water mark. The high-water mark is enabled by default; when disabled,
every nonzero BUFFER accrual pays the configured performance fee.

`set_buffer_gross_apr`, `set_buffer_fee_config`, and `burn_for_nav_increase`
accept a writable boss signer because the boss pays for lazy `MarketStats` PDA
creation. Integrations may instead initialize that PDA first with the
permissionless `refresh_market_stats` instruction.

Read NAV, APY, signed NAV adjustment, circulating supply, and TVL directly from
`["market_stats"]` over RPC (`pnpm cli market fetch --json`). This is a cached
snapshot of `state.main_offer`; check `last_updated_at` and `last_updated_slot`.
Refresh the excluded-balance cache first if its underlying holdings changed.
`mint_to` re-sums all configured excluded balances after minting and before
refreshing market stats. Callers must supply the active list's token accounts as
ordered read-only remaining accounts. The exclusion refresh records the mint's
time and slot when a list is configured. [Mint account requirements](docs/MODULAR_TAKE_OFFER.md#supply-exclusions)
The seven market getter instructions have been removed on this branch; migrate
their callers before deploying this build. The PDA layout and refresh instruction
are unchanged. See [the integration guide](docs/INTEGRATION_GUIDE.md) for units,
refresh ordering, and differences from legacy per-offer views.

### Constants

| Constant              | Value      |
| --------------------- | ---------- |
| `MAX_VECTORS`         | 10         |
| `MAX_ADMINS`          | 20         |
| `PRICE_DECIMALS`      | 9          |
| `MAX_ALLOWED_FEE_BPS` | 1000 (10%) |

## Instructions

**Initialization**: `initialize`, `initialize_permissionless_authority`

**Reusable configuration**: `register_managed_token`, `unregister_managed_token`, `create_pricer`, `add_pricer_vector`, `create_quoter`, `create_vault_config`, `create_fee_config`, `create_prop_amm_state`, `create_offer_config`, `initialize_managed_token_buffer`

**BUFFER**: `initialize_buffer`, `settle_buffer`, `set_buffer_gross_apr`, `set_buffer_fee_config`, `burn_for_nav_increase`, `deposit_reserve_vault`, `withdraw_reserve_vault`

**Prop AMM**: `configure_prop_amm`, `quote_swap_buy`, `quote_swap_sell`, `open_swap_buy`, `open_swap_sell`

V1 offer instructions remain removed. The name `take_offer` now identifies a new
modular instruction with different data and accounts; it is not compatible with V1
transactions. Existing clients keep using `take_offer_v2` or
`take_offer_permissionless_v2` unchanged. The CLI `offer take` still uses V2.

**Offers**: `make_offer`, `add_offer_vector`, `delete_offer_vector`, `delete_all_offer_vectors`, `update_offer_fee`, `update_offer_permissionless_fee`, `set_offer_disabled`, `take_offer`, `take_offer_v2`, `take_offer_permissionless_v2`

**Redemption**: `make_redemption_offer`, `set_redemption_offer_disabled`, `create_redemption_request`, `fulfill_redemption_request`, `cancel_redemption_request`, `update_redemption_offer_fee`, `update_redemption_offer_prop_amm_sell_fee`, `update_redemption_offer_vault_target`

**State Operations**: `propose_boss`, `accept_boss`, `add_admin`, `remove_admin`, `clear_admins`, `set_kill_switch`, `set_onyc_mint`, `set_worker`, `set_main_offer`, `add_approver`, `remove_approver`, `configure_max_supply`, `configure_max_mint_amount`, `close_state`

**Vault Operations**: `deposit_vault_config`, `withdraw_vault_config`, `offer_vault_deposit`, `offer_vault_withdraw`, `redemption_vault_deposit`, `redemption_vault_withdraw`, `set_configurable_vault_destination`, `withdraw_configurable_vault`

**Mint Authority**: `transfer_mint_authority_to_program`, `transfer_mint_authority_to_boss`, `mint_to`

**Market Info**: `refresh_market_stats`, `refresh_managed_token_market_stats`, `set_managed_token_supply_exclusions`, `refresh_managed_token_supply_exclusions`. Before ONyc's per-mint list is configured, use `set_circulating_supply_excluded_accounts` and `update_circulating_supply_excluded_balance`.

## CLI Tool

An interactive CLI for managing deployed programs on mainnet/devnet.

```bash
# Show CLI help
pnpm cli --help

# Run a command against a specific network
pnpm cli -n mainnet-prod state get
```

### Network Environments

| Profile        | Cluster | Description             |
| -------------- | ------- | ----------------------- |
| `mainnet-prod` | Mainnet | Production program      |
| `mainnet-test` | Mainnet | Test program on mainnet |
| `mainnet-dev`  | Mainnet | Dev program on mainnet  |
| `devnet-test`  | Devnet  | Test program on devnet  |
| `devnet-dev`   | Devnet  | Dev program on devnet   |

The CLI accepts `NETWORK` or the `-n` / `--network` flag.

After deploying programV6, `state update-excluded-balance` refreshes ONyc's
per-mint supply exclusions when configured and uses the legacy owner list until
then. [Supply exclusions](docs/MODULAR_TAKE_OFFER.md#supply-exclusions)

### Browser UI

A browser UI under `scripts/ui/` exposes the generated IDL through a configurable runtime program ID and RPC URL. It supports injected Solana wallets, account/argument forms for every IDL instruction, automatic resolution of known state fields, PDAs, and ATAs, transaction simulation, wallet signing, and base58 export for external signing workflows.
Use the CLI to build `mint_to` and exclusion refresh instructions that need
remaining accounts. The browser form only builds the fixed IDL accounts.

```bash
pnpm ui
```

The UI defaults to the mainnet production program ID: `onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe`. The Program ID and RPC URL are editable in the UI and persisted in browser storage. Dev mode defaults to `/rpc`, a Vite proxy to public mainnet RPC, and the proxy target can be overridden for Surfpool or private endpoints:

```bash
SURFPOOL_RPC_URL=http://127.0.0.1:8899 pnpm ui
VITE_ONRE_PROGRAM_ID=<surfpool-program-id> SURFPOOL_RPC_URL=http://127.0.0.1:8899 pnpm ui
```

The UI includes Surfpool cheatcode controls for setting `state.boss`, setting `state.worker`, and funding SOL on a fork. These controls only work against a running Surfpool RPC in the background. They call Surfpool-only RPC methods and do not work against the production mainnet program or a normal Solana RPC endpoint.

### Docker Surfpool UI

Use the Docker Surfpool environment when you want one command to start a mainnet fork, create a local upgrade authority wallet, fund it, upgrade the forked OnRe program, patch fork governance to that wallet, and serve the UI.

```bash
pnpm docker:surfpool
```

Open the UI at `http://127.0.0.1:5173`. Surfpool RPC is exposed at `http://127.0.0.1:8899`, WebSocket at `ws://127.0.0.1:8900`, and Surfpool Studio at `http://127.0.0.1:18488`.

The generated upgrade authority wallet is stored in the `surfpool-wallet` Docker volume at `/workspace/.docker-surfpool/upgrade-authority.json`. Remove the volume if you want a fresh wallet on the next run.

Optional environment overrides:

```bash
SURFPOOL_DATASOURCE_RPC_URL=https://your-mainnet-rpc.example pnpm docker:surfpool
SURFPOOL_AIRDROP_LAMPORTS=20000000000000 pnpm docker:surfpool
```

### BUFFER CLI Notes

The current CLI exposes only a subset of the on-chain BUFFER flow:

- available BUFFER commands: `buffer get`, `buffer initialize`, `buffer set-gross-yield`, `buffer set-fees`, `buffer reserve-deposit`, `buffer reserve-withdraw`, `buffer burn`
- related state/vault commands: `state set-main-offer`, `vault set-configurable-destination`, `vault withdraw-configurable`
- `buffer initialize` requires `--offer` and `--onyc-mint`
- `buffer set-fees` accepts `--performance-fee-high-watermark-enabled <true|false>` and defaults it to `true`
- `current_yield` is not set manually; it is derived from the active APR on the offer supplied to the accrual path

The CLI does not group the full administrative BUFFER flow under the `buffer`
namespace. Main-offer changes use `state set-main-offer`, and management or
performance fee vault withdrawals use the generic configurable-vault commands.

CLI commands that modify state can either sign locally and send, or output a base58-encoded transaction for external signing such as Squad multisig. Read-only scripts print results directly.

## Tests

Tests are Rust integration tests with **LiteSVM** for fast local testing without a validator. There is no TypeScript test suite configured in this repo; TypeScript is used for CLI and operational scripts.

The LiteSVM harness in `programs/onreapp/tests/common/svm.rs` embeds
`target/deploy/onreapp.so`, so always build before running Rust tests. Do not run
the build and test commands in parallel.

```bash
# Run all tests
anchor build && cargo test --manifest-path programs/onreapp/Cargo.toml --tests

# Run a single test file
anchor build && cargo test --manifest-path programs/onreapp/Cargo.toml --test redemption

# Run the Dockerized Rust test environment
docker compose up --build --abort-on-container-exit
```

Tests live under `programs/onreapp/tests/`. Shared LiteSVM setup and helpers are in `common/`; the instruction tests are flat Rust test files, not nested folders.

```
programs/onreapp/tests/
├── common/                     # LiteSVM setup, builders, readers, token helpers
├── add_admin.rs
├── add_offer_vector.rs
├── buffer.rs
├── close_state.rs
├── configure_max_mint_amount.rs
├── configure_max_supply.rs
├── delete_all_offer_vectors.rs
├── delete_offer_vector.rs
├── fee_routing.rs
├── initialize.rs
├── layout_compatibility.rs
├── make_offer.rs
├── market_info.rs
├── mint_authority.rs
├── partial_redemption.rs
├── prop_amm.rs
├── redemption.rs
├── set_onyc_mint.rs
├── state_operations.rs
├── take_offer.rs
├── take_offer_permissionless.rs
├── update_offer_fee.rs
├── update_offer_permissionless_fee.rs
└── vault_operations.rs
```

## Surfpool Regression

Surfpool regression tests assume you have already started a mainnet fork with Studio enabled. The runner only checks the existing RPC/Studio endpoints, builds the current OnRe program, patches fork governance, upgrades the forked program, funds local test balances, and runs the regression scenarios.

```bash
pnpm surfpool:regression
```

To only prepare a running Surfpool fork for manual UI usage, upgrade the program and patch fork governance without running the full regression suite:

```bash
pnpm surfpool:setup
```

Useful environment overrides:

```bash
SURFPOOL_RPC_URL=http://127.0.0.1:8899
SURFPOOL_STUDIO_URL=http://127.0.0.1:18488
SURFPOOL_REGRESSION_UPGRADE_AUTHORITY_KEYPAIR=~/.config/solana/id.json
SURFPOOL_REGRESSION_SKIP_BUILD=1
SURFPOOL_REGRESSION_SKIP_DEPLOY=1
```

## Coverage

Coverage uses the Rust LiteSVM trace flow documented in `COVERAGE.md`. It requires external tools:

```bash
cargo install sbpf-coverage
brew install lcov
```

The SBF release profile must preserve debug sections for `sbpf-coverage`.
Before running coverage, make sure the workspace `Cargo.toml` release profile is
coverage-compatible:

```toml
[profile.release]
overflow-checks = true
lto = "off"
codegen-units = 1
debug = true
strip = "none"
opt-level = 3

[profile.release.build-override]
incremental = false
codegen-units = 1
```

The `codegen-units` entries are in different profile tables. The first controls
the release program build; the `build-override` entry controls build scripts and
build-time crates. Do not use `debug = false` or `strip = "debuginfo"` for
coverage builds, because `sbpf-coverage` needs the SBF debug sections.

Run the coverage flow from the repo root:

```bash
rm -rf sbf_trace_dir coverage
cargo build-sbf --debug --tools-version v1.52 --arch v1
cp target/deploy/debug/onreapp.so target/deploy/onreapp.so
cp target/deploy/debug/onreapp.so.debug target/deploy/onreapp.so.debug
cp target/deploy/debug/onreapp.so.debug target/deploy/onreapp.debug
cargo clean -p onreapp
SBF_TRACE_DIR=$PWD/sbf_trace_dir cargo test -p onreapp --tests -- --nocapture
sbpf-coverage \
  --src-path=$PWD/programs/onreapp/src \
  --sbf-path=$PWD/target/deploy \
  --sbf-trace-dir=$PWD/sbf_trace_dir
genhtml --output-directory coverage sbf_trace_dir/*.lcov --rc branch_coverage=1
open coverage/index.html
```

Generated `sbf_trace_dir/` and `coverage/` directories are local build artifacts.
The copy step is required because debug SBF builds are emitted under
`target/deploy/debug/`, while the Rust LiteSVM tests embed
`target/deploy/onreapp.so`.
After coverage, remove the staged `target/deploy/onreapp.*` files before
building a normal release artifact.

## Cross-Chain Transfers

The `scripts/cross_chain_transfer/` directory contains CCTP v1 and v2 implementations for cross-chain USDC transfers between Ethereum and Solana.

## Security Disclosure Metadata

The program embeds `security.txt` metadata from `programs/onreapp/src/lib.rs`,
directing vulnerability reports to [OnRe's Immunefi program](https://immunefi.com/bug-bounty/onre/information/).
The metadata is excluded from builds with the `no-entrypoint` feature, including CPI builds.
Metadata changes require rebuilding and deploying the program before explorers
such as Solscan can display the updated information.
Include metadata changes before producing the final verifiable build.

## Updating the Program ID

```bash
cp ~/.config/solana/<keypair>.json target/deploy/onreapp-keypair.json
anchor keys sync
anchor build
```

There are no package-level `set-program:*` scripts. After copying the keypair,
run `anchor keys sync` and review the resulting `declare_id!` / Anchor metadata
diff before rebuilding.

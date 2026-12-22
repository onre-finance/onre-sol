# OnRe EVM main and Solana programV6 comparison

Compared on 23 November 2026.

Both implementations have reusable managed-token, pricing, quoting, fee, vault,
offer and BUFFER components. They are **not functionally equivalent**.
Solana `programV6` has a more flexible offer and custody model and different
Prop AMM economics. EVM has broader token-level supply controls and live,
per-token circulating-supply reporting.

## Compared versions

| Repository | Branch | Exact commit |
| --- | --- | --- |
| `onre-evm` | `origin/main` | `2e7635f467ddd529cb968844d3a0f9f7e0f48449` |
| `onre-sol` | `origin/programV6` | `46598e12d3e8601d3da82233b0b3f6aea08448aa` |

The EVM repository has no `master` branch; `main` is used as its equivalent here.
Both remote branches were fetched before comparison. The current Solana checkout
matches the pinned `origin/programV6`; local `programV6` points to the older
`5718667` commit. Uncommitted files in both repositories are excluded.

This compares implemented source behavior, including modular and relevant legacy
Solana paths. It does not establish what is deployed or configured on any network.
In particular, the EVM working checkout's market-maker work is outside this
`main` baseline; it is not an EVM-main feature in this comparison.

## Main differences

| Area | EVM main | Solana programV6 | Practical effect |
| --- | --- | --- | --- |
| Offer identity | Directed pair + flow | Directed pair + instance ID | Solana supports multiple offers with the same pair and modes. |
| Access and settlement | One `Permissioned / Permissionless / Worker` enum | Independent access and execution enums | Solana can require approval for worker requests or make them permissionless. |
| Quoter selection | Restricted by flow | `Nav` or `PropAmm` with either access and execution mode | Solana supports permissioned Prop AMM and Prop AMM worker fills. |
| Price source | One canonical USD Pricer per managed token | Multiple Pricer instances; explicit offer selection | Solana offers can use different compatible prices while reporting retains canonical NAV. |
| Custody roles | One optional liquidity vault | Separate source, destination and haircut vaults | Solana supports inventory trades and retaining managed input. |
| Prop AMM curve | Sell-side haircut; buys execute at NAV | Curve and cadence in both directions | Identical configuration and input need not produce identical buys. |
| Pressure accounting | Only Prop AMM trades update their quoter's tracker | NAV offers can explicitly link a compatible tracker | Solana NAV flow can affect later Prop AMM quotes. |
| Prop AMM sell burn | Burns all net managed input | Without a destination, retains the haircut and burns the paid share | Supply changes differ even for equal asset payouts. |
| Fee minimum | Unbound raw input-token amount | Bound to input-token decimals | Solana rejects reuse across incompatible decimal scales. |
| Supply caps | Enforced inside `ManagedToken` on every mint | Enforced by OnRe program minting paths | Other Solana mint authorities can bypass program caps. |
| BUFFER and external supply | Token calls controller before ordinary mint/burn | Explicit program accrual and baseline updates | External Solana supply changes do not automatically accrue BUFFER. |
| Exclusions | Up to 20 addresses per managed token; live balances | Up to 20 token accounts per managed mint; cached balance | Solana refreshes the cache asynchronously. |
| Market stats | Calculated view | Stored, optional per-mint snapshot | Solana clients must check freshness and run refreshes. |

The sections below give the conditions and source references behind these rows.

## 1. Architecture and governance

**EVM:** one Diamond address dispatches calls to facets. Domain libraries operate
on shared namespaced storage. Application upgrades use `UPGRADER_ROLE` and
Diamond cuts. Managed-token contracts are separate UUPS proxies with their own
administrators, upgrade roles, mint/burn roles and CCIP administration.

**Solana:** one Anchor program operates on separate PDA accounts and SPL token
accounts. Global `State` stores one boss, one worker, an admin list and two
approvers. Program upgrades use Solana's program upgrade authority rather than an
application role stored in `State`. Registration accepts an existing SPL or
Token-2022 mint; it does not deploy a token or transfer its mint authority.

Both use a two-step boss transfer, allow admins to activate the global kill
switch, and reserve recovery for the boss. EVM role membership can include
multiple workers; Solana uses the single configured `State.worker`.

Sources: [EVM architecture][e-architecture], [EVM token][e-token],
[Solana State][s-state], [Solana registration][s-register].

## 2. Offer identity, access and execution

EVM offer IDs are derived from `(tokenIn, tokenOut, flow)`. There can be only one
offer per directed pair and flow. Solana uses
`["offer_config", token_in, token_out, instance_id]`; access and execution are
stored properties, not address seeds.

The supported combinations are:

| Mode | EVM main | Solana programV6 |
| --- | --- | --- |
| Permissioned instant | `Nav` only | `Nav` or `PropAmm` |
| Permissionless instant | `NavPermissionless` or `PropAmm` | `Nav` or `PropAmm` |
| Worker | NAV managed-to-asset only; request creation has no approver check | Either direction, either quoter; request creation follows permissioned or permissionless access |

Solana removed `NavPermissionless` as a separate quoter kind. Access no longer
determines pricing. An instant offer and a worker offer can share pricing and fee
components without having the same access policy.

For example, two permissionless ONyc-to-USDC offers with different fees can
coexist on Solana using different instance IDs. EVM's pair-and-flow identity
allows only one such offer at a time.

Sources: [EVM IDs][e-ids], [EVM offer validation][e-offer-config],
[EVM request creation][e-fulfillment], [Solana offer model][s-offer],
[Solana execution validation][s-validation], [Solana request creation][s-create-request].

## 3. Pricers and fees

EVM derives the sole USD Pricer from the managed-token address. Offers have no
Pricer reference. Offers, BUFFER and MarketStats all use that same source.

Solana Pricers include an instance ID and offers explicitly select a Pricer.
Assignments validate compatibility with the managed mint; replacement also
preserves denomination. BUFFER, market reporting and liquidity targets use the
canonical USD instance zero, even when the offer trades using another instance.
Both implementations currently support only USD denomination.

Both calculate the input fee as
`max(ceil(gross_input × basis_points / 10,000), minimum_fee)` and reject a fee
that consumes the entire input. Configuration caps the rate at 1,000 bps (10%).
Solana additionally stores immutable `FeeConfig.token_decimals` and checks it
against the offer input. EVM has no corresponding scale binding. On Solana, a
six-decimal USDC buy and six-decimal USDG buy can share a fee configuration;
a nine-decimal managed-token sell needs a nine-decimal configuration.

Sources: [EVM pricing dispatch][e-quoter], [EVM fee policy][e-fee],
[EVM fee rounding][e-math], [Solana Pricer][s-pricer],
[Solana fee model][s-fee], [Solana quote calculation][s-quote],
[Solana canonical valuation][s-target].

## 4. Custody and settlement

EVM tokens physically sit at the Diamond. A `(vault ID, token)` mapping assigns
logical balances to Fee, Proceeds, Liquidity and BufferReserve vaults.
Solana vaults have distinct PDA authorities and mint-specific ATAs; the actual
token-account balance is authoritative. Solana adds a fifth vault kind, `Haircut`.

The settlement choices differ substantially:

| Trade | EVM main | Solana programV6 |
| --- | --- | --- |
| Asset to managed | Refill optional liquidity vault, credit remaining assets to Proceeds, mint managed output | Refill optional destination, send remainder to Proceeds; pay managed output from a source vault when selected, otherwise mint |
| Managed to asset | Credit input fee, burn all net managed input, pay assets from liquidity vault | Credit fee; retain net managed input in a destination when selected, otherwise burn with the Prop AMM haircut rule below; pay assets from source |

Solana source and destination custody may explicitly reference modular Liquidity
vaults, compatible legacy configurable vaults, or legacy redemption custody.
Selecting legacy custody reuses its existing funds and authority. It does not
implicitly combine balances from other vaults. Prop AMM buys require a funded
asset destination for their curve; a new buy cannot price against an empty vault
merely because it will deposit assets later in the transaction.

For standard modular vault withdrawals, both allow anyone to trigger Fee and
Proceeds withdrawals to their configured recipient; protected kinds require the
boss. Solana's `withdraw_vault_config(amount = 0)` means withdraw all. EVM uses
an explicit `withdrawAllConfigurableVault`; its amount-based withdrawal rejects zero.

Sources: [EVM settlement][e-offer-execution], [EVM vault accounting][e-vault],
[Solana settlement][s-settlement], [Solana custody validation][s-liquidity],
[Solana vault withdrawal][s-withdraw], [Solana vault roles][s-vault-doc].

## 5. Prop AMM economics and pressure

EVM applies curve and cadence haircuts to managed-to-asset trades. Its buys use
the NAV output and record buy volume, which relieves sell pressure. It stores
previous net sell pressure and a sell trade counter.

Solana applies the curve to **both directions** and maintains previous net buy
and sell pressure plus separate directional trade counters. A buy can therefore
receive less managed output than its NAV quote. Its curve uses the asset
destination balance; sells use the asset source balance.

Solana also separates the pressure link from the quoter. A NAV offer can attach
to the same asset/managed pair tracker and record volume without applying the
curve. EVM NAV and NavPermissionless executions do not update Prop AMM pressure.

For a Solana Prop AMM sell without a destination, define:

```text
net   = managed input after the input fee
raw   = asset output at NAV
paid  = asset output after the Prop AMM haircut
burn  = ceil(net × paid / raw)
retain = net − burn
```

The retained managed tokens go to the configured Haircut vault. With a destination,
the entire net managed input is retained there instead. EVM burns the entire net
input even when the user receives a haircut-reduced payout.

**Example:** ignoring base-unit rounding, with net input of 100 managed tokens,
NAV output of 100 assets and actual payout of 90 assets, EVM burns 100 managed
tokens. Solana without a destination burns 90 and retains 10 in the Haircut vault.

Both pinned implementations already use scheduled epoch boundaries and linear
decay of previous pressure. The older late-rollover epoch discrepancy is not a
remaining difference at these commits. Shared curve formulas do not imply that
full trade economics match: directionality, custody and burn policy differ.

Sources: [EVM quoting and pressure dispatch][e-quoter],
[EVM sell curve and epochs][e-prop], [Solana symmetric curve][s-prop],
[Solana pressure recording][s-execution], [Solana haircut settlement][s-settlement],
[Solana fixed epochs][s-epoch].

## 6. BUFFER, issuance limits and external supply

Both have per-managed-token BUFFER state, reserve and fee allocation,
high-watermark policy, worker settlement, and boss-authorized reserve burns for
asset-base adjustments. The reserve-burn calculation uses floor TVL and ceiling
required post-adjustment supply in both implementations.

The important difference is **where supply changes are controlled**.

EVM's `ManagedToken` checks mint limits at token level, including ordinary,
CCIP and BUFFER mints. When a BUFFER controller is configured, every ordinary
mint/burn calls `onBeforeSupplyChange`: accrue against old supply, then record the
expected new supply. BUFFER-only mint/burn paths avoid recursive callbacks and
update their baselines explicitly. Accrual rejects a nonzero stored baseline that
does not match observed supply.

Solana accrues explicitly within OnRe instructions. It supports either direct
PDA mint authority or a configured 1-of-N SPL multisig containing that PDA.
The custom CCIP pool calls onreapp before each bridge mint or burn. onreapp checks
the configured pool signer and kill switch, accrues against pre-bridge supply,
and records the expected post-bridge supply for the next accrual and market stats.
The pool's own mint remains outside OnRe's issuance caps. SPL Token delegates
supply-change accounting to callers, so other multisig members can still mint
independently and OnRe accrual uses the stored previous supply.

ONyc also has a Solana-specific transition: a boss-only, one-way switch from the
legacy singleton BUFFER to per-mint BUFFER. It settles the legacy engine,
copies policy and watermark, and starts the per-mint baseline at current supply.
Legacy balances remain in their original vaults. After the switch, legacy BUFFER
settings/settlement are retired and legacy trades no longer accrue that engine.
EVM has no matching legacy-to-per-mint switch.

Sources: [EVM ManagedToken][e-token], [EVM BUFFER][e-buffer],
[Solana mint authority modes][s-minter], [Solana effective caps][s-managed-utils],
[Solana accrual][s-accrual], [Solana ONyc switch][s-switch],
[Solana reserve burn][s-burn].

## 7. Circulating supply and market reporting

EVM supports up to 20 excluded addresses per managed token and reads their
balances live when calculating circulating supply. MarketStats is a calculated
view using current supply, balances, time and the canonical Pricer. Excluding the
Diamond excludes its entire physical balance for that token, across logical
vaults and escrow. The reserve-burn path rejects an excluded Diamond.

Solana configures up to 20 token accounts per managed mint in
`ManagedTokenSupplyExclusions`. Balances cannot be read without supplying every
account, so the boss set and a permissionless refresh cache their sum, which
MarketStats, refill targets and reserve burns subtract. For ONyc the same amount is
mirrored into the legacy cache read by legacy instructions.

Solana MarketStats is a stored snapshot. Per-mint reporting is optional through
`ManagedTokenConfig.market_stats`, refreshed by relevant modular operations or
`refresh_managed_token_market_stats`. ONyc also has the legacy singleton report.
Refreshing stats does not itself refresh excluded balances. A recent stats
timestamp can therefore still incorporate an older exclusion cache.

Sources: [EVM exclusions][e-config], [EVM market calculations][e-stats],
[EVM reserve-burn guard][e-buffer], [Solana reporting and exclusion selection][s-stats],
[Solana snapshot refresh][s-refresh], [Solana account layouts][s-state],
[Solana unused per-mint exclusion model][s-exclusions], [Solana instruction surface][s-lib].

## 8. Worker requests and approvals

The pinned revisions compared here both escrow gross input, allow partial fills at the price and fee current at
each fill, and let the user or worker cancel the remaining request while the
kill switch is active. Neither request creation locks the eventual execution price.

EVM records escrow obligations inside Diamond storage and holds input at the
Diamond. Its Worker offer is NAV managed-to-asset, and creating a request does
not require an approver signature.

Solana escrows input in a request PDA's own ATA. Permissioned requests verify
approval at creation; permissionless requests reject an approval. Worker fills
reuse the same quoting, fees, custody and pressure pipeline as instant execution,
in either direction. Permissionless worker fills settle directly from escrow,
without the instant-flow intermediary. Closure refunds request/ATA rent to the
user. Cancellation returns the whole escrow, including unsolicited surplus;
a full fill sends any unsolicited surplus to the fee vault before closing.

For Solana's later upfront fee and output ATA recreation, see
[Worker fulfillment requests](MODULAR_TAKE_OFFER.md#worker-fulfillment-requests).

Instant permissioned approvals also differ in encoding: EVM uses EIP-712
ECDSA signatures with chain ID and Diamond address in the domain. Solana uses an
Ed25519 verification instruction immediately before the OnRe instruction,
with a message containing program ID, user and expiry.

Instant permissionless settlement uses a boss-configured, allowance-backed
account on EVM. Solana uses its canonical intermediary PDA and mint-specific
ATAs, moving exactly the current trade amounts and preserving existing balances.

Sources: [EVM requests][e-fulfillment], [EVM approvals][e-approval],
[EVM routing][e-offer-execution], [Solana request creation][s-create-request],
[Solana fills][s-fill-request], [Solana cancellation][s-cancel-request],
[Solana approval verification][s-approval], [Solana routing][s-settlement].

## 9. Integration and operations

EVM exposes an aggregate Diamond ABI, calculated getters and a generic
`previewExecution(offerConfigId, grossInputAmount)` view. Solana exposes an Anchor
IDL with explicit accounts. Modular `take_offer` has no equivalent standalone
generic preview instruction in this revision; existing `quote_swap_buy/sell`
belong to the legacy Prop AMM surface. Clients need modular quote calculation or
execution simulation against the correct accounts.

Solana retains legacy V2 offers, legacy Prop AMM instructions, separate redemption
offers/requests, legacy custody and legacy market reporting alongside modular
execution. Its CLI `offer take` still uses V2. EVM's compared architecture uses
worker OfferConfigs directly and has no separate legacy redemption-offer layer.

Token amounts use EVM `uint256` versus SPL-native Solana `u64`; Solana uses `u128`
for widened pressure and intermediate arithmetic, while stored MarketStats TVL is
`u64`. Both use NAV scale `1e9`, APR/APY scale `1e6`, and support token decimals
up to 18. Equal scales do not make numeric ranges or every operation equivalent.
EVM checks exact ERC-20 transfer deltas; Solana rejects active Token-2022 transfer
fees on the guarded modular paths.

Sources: [EVM public offer ABI][e-offer-facet], [EVM types][e-types],
[Solana instruction surface][s-lib], [Solana CLI compatibility][s-readme],
[Solana validation][s-validation], [Solana state][s-state].

## Remaining alignment work

| Direction | Work needed for equivalent behavior |
| --- | --- |
| EVM toward programV6 | Instance-based offer identity; split access/execution; selectable Pricers; source/destination custody; Haircut vault and paid-share burns; symmetric Prop AMM; explicit NAV pressure links; fee decimal binding. |
| Solana toward EVM | Executable per-mint supply exclusions; supply-change integration with external minters/burners; token-wide or pool-enforced issuance limits and emergency controls; reporting freshness guarantees appropriate to cached accounts. |
| Integrations | Map identities and account/ABI requirements explicitly; handle approval formats, worker access, custody routes, quote differences, cached exclusions, and ONyc BUFFER cutover. |

The existing parity plan is useful context, but planned models and unchecked
items are not evidence of implemented behavior. This comparison follows the
pinned instruction handlers and contracts.

## Verification scope

The comparison was checked against isolated Git archives of both fetched
commits, tracing configuration validation, quote dispatch, settlement, BUFFER,
exclusions and public entrypoints. Links below pin every referenced file to its
compared commit. No contracts, Rust code, generated interfaces or deployment
configuration were changed. Test suites and live-chain transactions were not run
for this documentation-only comparison.

[e-architecture]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/docs/ARCHITECTURE.md
[e-types]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/types/OnReTypes.sol
[e-ids]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/OnReIds.sol
[e-offer-config]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReOfferConfig.sol
[e-quoter]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReQuoter.sol
[e-fee]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReFeeConfig.sol
[e-math]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/OnReMath.sol
[e-offer-execution]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReOffer.sol
[e-vault]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReVault.sol
[e-prop]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnRePropAmm.sol
[e-token]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/ManagedToken.sol
[e-buffer]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReBuffer.sol
[e-config]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReConfig.sol
[e-stats]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReMarketStats.sol
[e-fulfillment]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReFulfillment.sol
[e-approval]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/libraries/LibOnReApproval.sol
[e-offer-facet]: https://github.com/onre-finance/onre-evm/blob/2e7635f467ddd529cb968844d3a0f9f7e0f48449/src/facets/OnReOfferFacet.sol
[s-state]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/state.rs
[s-register]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/configuration/register_managed_token.rs
[s-offer]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/model/offer.rs
[s-pricer]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/model/pricer.rs
[s-fee]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/model/fee.rs
[s-quote]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/quote.rs
[s-target]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/liquidity_target.rs
[s-validation]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/validation.rs
[s-settlement]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/settlement.rs
[s-liquidity]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/liquidity.rs
[s-withdraw]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/vault_operations/withdraw_vault_config.rs
[s-vault-doc]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/docs/OFFER_VAULT_ROLES.md
[s-prop]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/prop_amm.rs
[s-execution]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/execution/take_offer.rs
[s-epoch]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/prop_amm/epoch.rs
[s-minter]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/utils/program_minter.rs
[s-managed-utils]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/utils/managed_token.rs
[s-accrual]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/buffer/modular_accrual.rs
[s-switch]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/managed_buffer/switch_onyc_buffer.rs
[s-burn]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/managed_buffer/burn_for_nav.rs
[s-stats]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/market_info/market_stats.rs
[s-refresh]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/market_info/refresh_managed_token_market_stats.rs
[s-exclusions]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/model/supply_exclusions.rs
[s-lib]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/lib.rs
[s-create-request]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/fulfillment/create_fulfillment_request.rs
[s-fill-request]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/fulfillment/fulfill_fulfillment_request.rs
[s-cancel-request]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/instructions/fulfillment/cancel_fulfillment_request.rs
[s-approval]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/programs/onreapp/src/utils/approver/approver_utils.rs
[s-readme]: https://github.com/onre-finance/onre-sol/blob/46598e12d3e8601d3da82233b0b3f6aea08448aa/README.md

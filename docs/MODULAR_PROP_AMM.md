# Modular Prop AMM execution

The `PropAmm` quoter supports both directions through `take_offer`, for permissioned
and permissionless offers.
Each direction has its own OfferConfig, fees, and vault references. Both offers
can select the same quoter and its pair-bound PropAmmState to share pressure.
A reverse offer is optional: a standalone Prop AMM sell or buy offer can execute
without any corresponding opposite offer. Its pressure accumulates and expires
through the normal epoch decay; opposite-flow relief occurs only when a matching
offer exists and explicitly uses that tracker. Creation and execution do not
require a counterpart account.
Separate quoter instances have separate accounting even if they use the same
custody. Prop AMM offers may use either access mode and either execution mode;
a permissioned and a permissionless offer can share one quoter and its pressure,
with different fee configs. Legacy Prop AMM accounts, tracker math and execution are unchanged.

## Pressure link and symmetric pricing

`OfferConfig.pressure_state` explicitly selects the PropAmmState that receives
successful trade accounting, independently of quote selection. At creation,
provide `prop_amm_state` to attach the tracker, or omit it for untracked NAV.
The boss can replace a tracker's curve, cadence, epoch and wall settings with
`update_prop_amm_config` (creation limits apply); its pair and accumulated
pressure are kept, and a new epoch duration applies to the stored epoch start.
The cadence start shift is set separately with `set_prop_amm_cadence_u0_max`
(see [Cadence start shift](#cadence-start-shift)).

The boss can later call `set_offer_pressure_state` to attach, detach, or switch a
NAV offer's tracker. This emits `OfferPressureStateSetEvent` and never resets
tracker history. PropAmm pricing requires its own canonical state and cannot
switch to another quoter's tracker or detach it.

Both mint addresses must match the tracker's immutable asset/managed pair.
ONyc -> USDG sell pressure can receive buy relief only from USDG -> ONyc;
USDC -> ONyc and USDG -> another managed mint cannot link to that tracker.
The state PDA and stored bump are also checked. Execution must supply exactly
the stored tracker; omitting it, substituting another tracker, or supplying a
tracker for an unlinked offer fails. Sharing a liquidity vault does not link
pressure. A linked NAV offer retains NAV pricing while recording its executed
volume and directional trade count. Tracking does not require its parent pricing
quoter to be selected or enabled; the boss controls the offer's stored link.

Input fees are charged before quoting. The percentage fee rounds up and the
configured input-token minimum still applies.

| Direction | Asset value used for curve and accounting | NAV output reduced by curve |
| --- | --- | --- |
| Asset to managed | Entire net asset input, including refill and proceeds | Net asset input converted to managed tokens |
| Managed to asset | Raw NAV asset output before haircut | Net managed input converted to asset tokens |

For PropAmm pricing, both directions use the same curve with directional net
pressure: `max(buys - sells, 0)` for buys and `max(sells - buys, 0)` for sells.
Effective volume is decayed previous directional net pressure plus current
directional net pressure plus this trade's asset value. The dynamic wall is
`actual_asset_balance * 10000 / (10000 + sensitivity * effective_volume / actual_asset_balance)`,
with integer divisions, floored at one asset base unit. Effective pricing
liquidity is the minimum of that wall and the hard-wall reserve. The reserve is
actual liquidity when the vault sets no target, or `min(actual, token-wide TVL target)`
otherwise. The target is the lower of the vault's `refill_target_bps` and
`hard_wall_target_bps`, ignoring one that is zero, so the wall can sit below the level
the vault is refilled to. Utilization is this trade's asset value divided by effective liquidity.
The resulting factor multiplies the NAV output in the output mint's base units.

A PropAmm buy requires a funded destination asset vault; a sell requires a funded
source asset vault. These roles are independent of optional buy inventory sources
and sell destinations, as described in [OFFER_VAULT_ROLES.md](OFFER_VAULT_ROLES.md).
This trade's asset value must fit the current asset balance even if its discounted
output would fit. Pending asset input is not counted as existing pricing liquidity;
prefund a new Prop AMM vault before its first trade. NAV buys may omit liquidity.

The haircut is the greater of the utilization curve and cadence-wave haircut.
Output rounds down. Zero output, insufficient raw liquidity, or output below
`minimum_amount_out` fails. Cadence uses the prior count for the selected direction.
Opposite trades offset current net volume but do not erase cadence or already
carried previous-epoch pressure. Both directional counts advance on linked trades.
The integer curve and cadence math is shared with the legacy implementation;
the symmetric policy and tracker are modular. The fixed epoch rules below apply to
the modular tracker only.

## Cadence start shift

Each part of a split trade would otherwise start at utilization zero of the cadence
wave and pay almost no cadence haircut. `PropAmmState::cadence_u0_max_scaled`
(`u0 max`, a utilization with scale 10,000, at most 10,000; not basis points of
haircut) moves the wave's start up as the epoch's trade count of the priced
direction rises. It applies to buys and sells alike, each with its own prior count
(the same count that ramps its wave):

```
ramp      = min(prior_trade_count, cadence_threshold) / cadence_threshold
y         = cadence_wave * ramp                      (unchanged)
u0        = u0_max * ramp                            (0 outside the current epoch)
E(x)      = 8x / (7x + 1)
cadence   = E(u0 + (1 - u0) * u) * y / 3
haircut   = max(base_curve(u), cadence)              (base curve not shifted)
```

The math is `onre_pricing::hard_wall::cadence_start_shift_scaled` and
`cadence_haircut_shifted_scaled`, in integers: the ramp and `y` round down at scale
10,000, and the cadence wave clamps `u` to 1 (the dynamic wall can give `u > 1`),
so the shifted wave never exceeds its top `y / 3`. The shift is a floor on the
cadence haircut; where the base curve is the larger term, pricing is unchanged.
With `u0 max` 0.10 (1,000), wave 0.1 (1,000) and threshold 500, a near-zero trade
starts at 0.4938% after 250 prior trades in its direction and 1.5686% after 500.
New states start at 0, and with 0 (or no prior trades of that direction in the
epoch) every quote is identical to the unshifted one. The boss sets it with
`set_prop_amm_cadence_u0_max` (`NoChange` on a no-op, `PropAmmCadenceU0MaxSetEvent`).
It is a separate field, not part of `PropAmmConfig`, so `create_prop_amm_state`
and `update_prop_amm_config` keep their arguments.

Both `set_prop_amm_cadence_u0_max` (new value against the stored config) and
`update_prop_amm_config` (new config against the stored value) reject, with
`InvalidAmount`, a `u0 max` above 10,000 or a nonzero one whose starting haircut at
full cadence, `E(u0 max) * cadence_wave / 3`, is 100% or more (for example wave 5.0
accepts at most 1,578, and `u0 max` 1.0 needs a wave below 3.0). The comparison
is exact. Lower counts start no higher, so a zero-utilization trade never gets a
100% haircut from the shift. With
`u0 max` 0 every valid config is accepted, as before. The rule does not cap the
haircut of an individual trade: as without the shift, a trade can still fail when
its own utilization takes the haircut to 100% or its output rounds to zero. A wave
of 3.0 or more has a top of 100% or more and already rejects trades above some
utilization; the shift lowers that utilization.
The legacy Prop AMM (`PropAmmPairState`, `open_swap_buy`, `open_swap_sell`) has no
start shift: its code and the library functions it calls are unchanged.

## Fixed epoch boundaries

The modular tracker uses scheduled boundaries (`instructions/prop_amm/epoch.rs`,
with the decayed volume from `onre_pricing::hard_wall::effective_volume`). The legacy
tracker (`open_swap_buy`, `open_swap_sell`) keeps the deployed rules instead: the
first trade after an epoch ended restarts the epoch at its own timestamp, and until
then the ended epoch's net sell pressure counts in full. Integrators quoting the
legacy instructions therefore need no change. For the modular tracker, with epoch
duration `E` and stored start `S`:

- Before `S + E`, previous net pressure decays linearly and current net pressure
  contributes in full.
- From `S + E` through `S + 2E`, the old current net pressure becomes previous
  pressure and decays from the scheduled `S + E` boundary, even before a trade
  updates storage. Cadence count for quoting is zero in the new epoch.
- At or after `S + 2E`, old pressure expires. Recording advances to the latest
  scheduled boundary rather than resetting the start to the trade timestamp.

Quotes do not mutate the tracker. Successful execution records net buy volume or
raw sell value with checked `u128` aggregates and checked buy/sell counters. Any
later failure rolls back accounting, BUFFER accrual and token movements together.

## Buy-side liquidity refill

Refill works for both buy quoters, `Nav` and `PropAmm`, in either access mode. A NAV buy may omit liquidity;
a PropAmm buy must select a destination from the [supported custody authorities](VAULT_CONFIG_OPERATIONS.md).
Only a generic Liquidity VaultConfig has a modular `refill_target_bps` and
`refill_share_bps`; legacy configurable vaults and redemption custody use zero,
which disables refill.

For a nonzero target and share, execution calculates at quote time, before this
execution's BUFFER accrual and before user output settlement (inventory transfer
or mint). Like the hard wall, and as on EVM, the TVL uses the circulating supply
before accrual:

```
TVL = floor(circulating_managed_supply * canonical_NAV / 10^9)
target_asset_units = floor(TVL * target_bps * 10^asset_decimals
                          / (10_000 * 10^managed_decimals))
share = floor(net_asset_input * refill_share_bps / 10_000)
refill = min(share, max(target_asset_units - selected_balance, 0))
proceeds = net_asset_input - refill
```

TVL here is in managed-token base units before asset decimal conversion.
Every managed mint, ONyc included, values supply at its enabled canonical USD
instance-zero Pricer; `State::main_offer` is not used. Supply excludes the mint's
cached [supply exclusions](MODULAR_TAKE_OFFER.md#supply-exclusions). When the offer selects another Pricer, supply
`buffer_pricer` as the canonical instance-zero Pricer even if BUFFER is absent.
An initialized per-mint BUFFER retains its existing canonical Pricer requirement.

Curve hard-wall valuation in both directions uses pre-execution supply before
BUFFER accrual and user issuance/burn. Buy refill uses the same pre-execution supply. Both use
token-wide NAV rather than an offer's independently selected Pricer. Checked
arithmetic rejects unrepresentable intermediate values.

The selected asset ATA is created at the user's expense only for a positive
refill. Excess input goes to the Proceeds ATA. To have buys refill the funds used
by sells, configure the buy destination and sell source to select the same vault. Sharing a
quoter alone does not link their custody references.

`OfferExecutedEvent.liquidity_refill_amount` reports the actual refill, and
`proceeds_amount` reports the remainder. `source_amount` and `destination_amount`
report the actual inventory payout and input deposit in their respective mint units. Existing slippage, deadline, kill-switch,
mint-authority, issuance-limit, fee and transfer-fee controls remain enforced.
Every managed token, ONyc included, uses its initialized
[per-mint BUFFER](MODULAR_TAKE_OFFER.md#per-mint-buffer), independent of the
legacy ONyc BUFFER that V2 keeps using. No live market configuration is created by
this implementation, and the CLI still uses V2 entrypoints.

## Fresh modular layout

No modular accounts have been created yet. OfferConfig's initial layout includes
the pressure link and independent source/destination references (294 body bytes,
302 with discriminator). PropAmmState has 207 field bytes and 124 reserved bytes,
339 with discriminator; `cadence_u0_max_scaled` took the first four reserved bytes
(offset 211 with discriminator), so no existing field moved and older accounts read 0.
There is no migration requirement for these new accounts. New modular clients
use the generated IDL/types.

The existing `take_offer_v2`, `take_offer_permissionless_v2`, `open_swap_buy`, and
`open_swap_sell` retain their account lists and runtime behavior. Legacy Offer,
PropAmmPairState, ConfigurableVault and BUFFER layouts remain unchanged.

Production snapshot checks, representative transaction links, and the
intentional market getter removal are recorded in [MODULAR_PROP_AMM_VALIDATION.md](MODULAR_PROP_AMM_VALIDATION.md).

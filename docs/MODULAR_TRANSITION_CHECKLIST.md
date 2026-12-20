# Transition checklist: legacy ONyc offers → modular offers

Do the steps in order. Details are in [MODULAR_TAKE_OFFER.md](MODULAR_TAKE_OFFER.md).

**Zero-downtime rules**

- The legacy offers stay live until every partner has moved. Partners move one at a time, whenever they are ready.
- While both systems run, keep the base NAV, fees and caps aligned. During the transition, legacy and modular Prop AMMs maintain independent states with separate liquidity and pressure accounting. They apply different output adjustments, and their quotes may diverge, potentially creating arbitrage opportunities. Monitor both markets and minimize the period of parallel operation.
- Clients ship once, with every account they will ever need: both BUFFER account sets and the prepared mint multisig. The program ignores what it does not use yet, so neither the BUFFER switch nor the multisig flip needs a client release.
- Every step that changes who can mint or which BUFFER accrues is **one** Squads transaction. If any instruction fails, nothing changes.
- Do not turn on the kill switch during the transition; it stops both systems.

**Squads proposals**

The boss is a Squads v4 vault, so every boss step is a proposal. A proposal stores each account of its transaction as 32 bytes, and the transaction that creates it must fit 1,232 bytes.

- After the BUFFER switch, `mint_to` uses 25 account slots and 24 distinct accounts in the Squads message. The fork test measured 1,157 bytes to create the vault transaction, 1,229 bytes when bundled with proposal creation and first approval, and 1,121 bytes to execute.
- Two things do not fit a plain proposal and need an **address lookup table**:
    - the step 18 switch transaction (about 30 accounts, 1,468 bytes; 634 with a table);
    - `set_managed_token_supply_exclusions` with more than 18 accounts (a full list of 20 is 1,279 bytes; 507 with a table).
- To use a table:
    1. create it and add every account of the transaction that is neither a signer nor a program;
    2. wait one slot, then freeze it, so nobody can deactivate it while the proposal waits for approvals;
    3. build the proposal with the table. Approvers then see table indexes, so check the resolved account list before approving;
    4. execute with the same table.
- Fund the vault before step 3. It pays the rent of every account the transition creates, about 0.065 SOL in total, and it holds no SOL today.
- Set a compute limit on heavy executions: the switch alone uses about 214,000 units and the whole of step 18 about 320,000, above the 200,000 default.

These numbers come from `programs/onreapp/tests/squads_proposals.rs`, which sends every boss call through the Squads program from mainnet on a fork.

## A. Upgrade (nobody notices)

1. Update every `mint_to` caller (Squads templates, scripts, backend) to pass the ten new trailing accounts. Pass the canonical `supply_exclusions` PDA as writable and the canonical trailing `legacy_excluded_accounts` PDA as read-only, even if those PDAs are uninitialized. Mark the existing `circulating_supply_excluded_balance` writable. Use the program ID as `None` for other optional accounts that the current mode does not require. The deployed program ignores trailing accounts, so you can ship this account list before the upgrade. Saved transactions with the old account list fail after it.
2. Deploy the program upgrade. ONyc stays on the legacy BUFFER (`State::onyc_per_mint_buffer_active = false`). Legacy offers and BUFFER remain active, and `mint_to` uses the account list from step 1.
    - Verify that no modular `FulfillmentRequest` is open before deploying. The upgraded program records input and fulfilled amounts net of the fee charged at request creation.
    - Build: `anchor build` produces an SBPF v3 binary (ELF flags `0x3`). Mainnet accepts v3, and SIMD-0500 will reject v0, v1 and v2 builds on upgrade. Deploy with Solana CLI 4.3.0 or newer.
    - Extend first. The upgrade fails (`account data too small for instruction`) until the program is extended by the build size minus the deployed data length (`solana program show`): `solana program extend <program> <bytes>`. The number changes with every build, so compute it from the binary you deploy. For a 2,227,704-byte build against the 1,914,560 bytes deployed today, it is 313,144 bytes.
    - SOL: the payer needs the buffer rent (about 11.3 SOL for that build, returned by the upgrade) plus the extend rent (about 1.6 SOL, permanent).
    - Order: `write-buffer`, hand the buffer to the upgrade authority, `extend`, `upgrade`. Rehearse it first on a fork with the real CLI: `scripts/mainnet-fork/rehearse-upgrade.sh` does these steps against a local surfpool fork and prints the extend size and the SOL needed for the binary it is given.

## B. Register ONyc as a managed token (nobody notices)

3. `register_managed_token` for ONyc. The vault needs SOL from here on (see Squads proposals). Keep minting **direct** (the program PDA stays mint authority), because the legacy instructions can only mint directly.
4. `set_managed_token_mint_limits` to the **same** values as `State` `max_supply` / `max_mint_amount`. Registration starts with no caps (0 / 0), and setting the values already stored fails with `NoChange`, so skip this step while `State` has no caps either. That is the case on mainnet today.
5. `create_pricer` (USD, instance 0), then `sync_onyc_pricer_from_main_offer`. It copies the main offer's vectors unchanged, so the Pricer gives the same price and NAV adjustment. Before step 19 `add_pricer_vector` is rejected for this Pricer. The rejection applies only to ONyc's USD instance 0 Pricer; other ONyc Pricers and other tokens take `add_pricer_vector` as usual.
6. `set_managed_token_supply_exclusions` with the ATAs of the owners on the legacy exclusion list. It writes the legacy cache too. Keep both lists aligned until step 19 because `mint_to` uses each list to update its own cache. The instruction replaces the whole list, so a list of more than 18 accounts needs a lookup table (see Squads proposals).
7. Select ONyc's market stats: `set_managed_token_market_stats` with the legacy `["market_stats"]` singleton, or `initialize_managed_token_market_stats` for a per-mint account.
8. `initialize_managed_token_buffer` for ONyc. It stays inactive until step 19. The switch creates the ONyc ATAs of its three vaults if they are missing.
9. Create the SPL mint multisig now, even if CCIP comes much later (system `create_account` + `InitializeMultisig` under ONyc's token program):
    - `m = 1`;
    - signers: the program's `["mint_authority"]` PDA and the CCIP BurnMint pool's signer PDA, and nothing else.

    The signer set cannot change later. With `m = 1`, every signer can mint without the program's caps and can move mint authority away with SPL `set_authority`; after that the program cannot mint and the step 28 rollback fails. Add only program addresses that cannot do this, never a wallet. Creating the multisig changes nothing: the PDA stays mint authority, and the program ignores the multisig while minting is direct.

## C. Run both side by side (partners move at their own pace)

10. Create the modular offers for the active pairs:
   - `create_quoter` for Prop AMM and match the live legacy settings where they have a modular equivalent
   - `create_vault_config` for the fee, proceeds and liquidity vaults
   - `create_fee_config`, with the fees equal to the corresponding legacy fees (permissioned and permissionless). For each Prop AMM sell, read `minimum_sell_haircut_onyc` from the live legacy `PropAmmPairState` for that pair at migration and copy it into `minimum_fee_amount` in ONyc base units. The legacy field sets the minimum input-token fee before the legacy liquidity adjustment. The modular field sets the minimum input-token fee before modular curve and cadence adjustments. Use a minimum fee of 0 for the other offers.
   - `create_offer_config` for USDC → ONyc and USDG → ONyc buys, Prop AMM sells, and worker sell (redemption) offers. Creating any worker offer ends the simple program rollback window (see Rollback).
   - USDT → ONyc must never be used. Keep its legacy offer inactive, add no legacy vectors for it, and create no modular offer for it.
11. Fund the modular sell liquidity (`deposit_vault_config`). Keep the legacy redemption vault funded too until step 19.
12. Ship the client and SDK for the modular `take_offer`:
    - same approvers and `ApprovalMessage` for permissioned offers;
    - the same `["permissionless-1"]` intermediary for permissionless offers;
    - for ONyc, always pass **both** the legacy and the per-mint BUFFER accounts plus `legacy_market_stats`, so the step 19 switch needs no client change;
    - always pass the step 9 multisig as `mint_multisig`, so step F needs no client change.
13. Test a small buy, sell and worker redemption (`create_fulfillment_request` → `fulfill_fulfillment_request`) on mainnet.
14. Move your own frontend first, then each partner whenever they are ready. Compare live Prop AMM quotes on both paths before moving traffic.
15. Until step 19, change both systems in the **same** transaction:
    - prices: `add_offer_vector` on every active legacy ONyc offer + `sync_onyc_pricer_from_main_offer`, with the main offer changed before the copy. Skip USDT → ONyc. Never run the copy after deleting the main offer's vectors: it empties the Pricer too.
    - fees: `update_offer_fee` / `update_offer_permissionless_fee` + `update_fee_config`;
    - Prop AMM sell fees: `update_redemption_offer_prop_amm_sell_fee` for the percentage and `configure_prop_amm` for the minimum, paired with `update_fee_config` for the corresponding change;
    - caps: `configure_max_supply` / `configure_max_mint_amount` + `set_managed_token_mint_limits`;
    - exclusions: `set_circulating_supply_excluded_accounts` with the owners and `set_managed_token_supply_exclusions` with their corresponding ONyc ATAs.
16. Wait until legacy volume is zero and every partner has confirmed. Watch `OfferTakenEvent`, `OfferTakenPermissionlessEvent`, the Prop AMM swap events and new legacy redemption requests. Announce the cutoff date.
17. Stop creating legacy redemption requests. Fulfill or cancel every pending one. Fulfillment needs the legacy vectors, but cancelling does not.

## D. Switch (one Squads transaction)

18. Build **one** Squads transaction. It does not fit a plain proposal, so put its accounts in a lookup table first (see Squads proposals) and set a compute limit of at least 400,000 units on the execution:
    1. `switch_onyc_buffer_to_per_mint`: final legacy accrual, then the per-mint BUFFER takes over the APR, fees and high-water mark. This cannot be undone.
    2. `delete_all_offer_vectors` for **every** legacy ONyc offer, including `State::main_offer`.
    3. `set_offer_disabled(true)` on every legacy ONyc offer and `set_redemption_offer_disabled(true)` on every legacy redemption offer. Without this, a legacy redemption request can still be created after the switch and can never be fulfilled. Cancelling stays possible.

    Keep all of it in one transaction. Deleting the vectors first would break `mint_to` and `settle_buffer`, while switching first would let a legacy trade mint without accruing.
19. Execute it. Modular `take_offer` keeps working with the same accounts. Legacy `take_offer_v2`, `take_offer_permissionless_v2`, Prop AMM buy and sell, and redemption fulfillment now fail because there is no active vector.

## E. Turn off the old stuff

20. Check that every legacy ONyc offer and every legacy redemption offer is disabled (step 18), and that no legacy redemption request is pending.
21. Worker jobs (choose the instruction by the switch flag):
    - replace `settle_buffer` with `settle_managed_token_buffer`;
    - replace `refresh_market_stats` (it now fails) with `refresh_managed_token_supply_exclusions` + `refresh_managed_token_market_stats`.
22. Settings now go through the modular instructions:
    - `set_buffer_gross_apr` / `set_buffer_fee_config` → `set_managed_token_buffer_settings`
    - `burn_for_nav_increase` → `burn_managed_token_for_nav_increase`
    - caps → `set_managed_token_mint_limits` only (the `State` caps no longer matter)
23. Move balances out of the legacy vaults:
    - legacy BUFFER reserve (`withdraw_reserve_vault`) and fee vaults (`withdraw_configurable_vault`) → the per-mint BUFFER vaults;
    - legacy offer and redemption vaults (`offer_vault_withdraw`, `redemption_vault_withdraw`) → the modular vaults.
24. Rebuild any saved `mint_to` Squads transactions. They now need the per-mint accounts, which `buildMintToIx` fills in. Keep `supply_exclusions` writable. The trailing `legacy_excluded_accounts` can be `None` after the switch.
25. Verify:
    - a legacy `take_offer_v2` fails;
    - a modular `take_offer` and `mint_to` succeed;
    - `MarketStats` NAV equals the Pricer NAV;
    - an immediate `settle_managed_token_buffer` mints nothing.

## F. Optional: CCIP mint multisig (any time after step 19)

Not before step 19: legacy instructions only mint directly, so with a multisig they would fail or silently stop minting and burning. The program enforces this: before the switch, `enable_managed_token_mint_multisig` fails for ONyc (`MintMultisigBeforeBufferSwitch`).

26. Prepare. None of this changes who can mint:
    1. Use the step 9 multisig.
    2. Set up the CCIP token pool for ONyc on the Chainlink side.
    3. Check that every client already passes the multisig (step 12). Saved `mint_to` Squads transactions must pass it too.
27. Make the switch in **one** Squads transaction, in this order:
    1. `transfer_mint_authority_to_boss`: PDA → boss (the Squads vault).
    2. SPL Token `set_authority` (`MintTokens`), signed by the boss: boss → multisig.
    3. `enable_managed_token_mint_multisig` with the multisig. It checks that the multisig is `m = 1`, contains the PDA and holds mint authority.

    Never execute instruction 1 on its own, because then the program cannot mint at all.
28. Verify a modular `take_offer`, `mint_to` and `settle_managed_token_buffer`.
    - Rollback: `disable_managed_token_mint_multisig` alone. It reclaims mint authority to the PDA by signing as the multisig member.
    - Clients that always pass the multisig are not affected: the program ignored it before the flip and mints through it afterwards. A client that does not pass it fails with `MintMultisigRequired` from the flip on.
    - CCIP mints are outside ONyc's per-mint caps. The BUFFER accrues on them only from the next settle or trade.

## Rollback

- **Before step 19:** upgrading back to the previous program is safe only while no modular worker offers have been created or used. Legacy offers, the legacy BUFFER and `mint_to` work as before, and upgrading forward again preserves the modular accounts. The previous program cannot handle modular worker offers or fulfill or cancel their requests.
- **After step 19:** do not roll back. The previous program fails on buys, `mint_to` and `settle_buffer` until the legacy vectors are re-added and the offers re-enabled, and it goes back to the legacy BUFFER settings and timestamp.
- **Rollback binary:** keep the previous program built as SBPF v3. Once SIMD-0500 is active, the v0 binary deployed today cannot be deployed again.

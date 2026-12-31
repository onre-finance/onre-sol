# Transition checklist: legacy ONyc offers → modular offers

Do the steps in order. Details are in [MODULAR_TAKE_OFFER.md](MODULAR_TAKE_OFFER.md).

**Zero-downtime rules**

- The legacy offers stay live until every partner has moved. Partners move one at a time, whenever they are ready.
- While both systems run, keep the base NAV, fees and caps aligned. During the transition, legacy and modular Prop AMMs maintain independent states with separate liquidity and pressure accounting. They apply different output adjustments, and their quotes may diverge, potentially creating arbitrage opportunities. Monitor both markets and minimize the period of parallel operation.
- Clients ship once, with every account they will ever need: both BUFFER account sets and the prepared mint multisig. The program ignores what it does not use yet, so neither the BUFFER switch nor the multisig flip needs a client release.
- Every step that changes who can mint or which BUFFER accrues is **one** Squads transaction. If any instruction fails, nothing changes.
- Do not turn on the kill switch during the transition; it stops both systems.

**Squads proposals**

The boss is a Squads v4 vault. Creating a proposal and executing it each need a transaction that fits Solana's 1,232-byte packet limit.

The fork snapshot excludes the Squads vault's ATA, which is already a fixed mint account. After the BUFFER switch, the plain `mint_to` with the prepared multisig account measured 1,158 bytes to create, 1,230 bytes when bundled with proposal creation and first approval, and 1,121 bytes to execute. The bundle has no room for another distinct address.

The transition test keeps the same two excluded ATAs (the vault and another owner) in both lists. It mints, executes the full BUFFER switch, then mints again on the same fork. With the optional multisig omitted and the singleton stats selected, the plain mint bundles measured 1,039 and 1,231 bytes. With a lookup table the bundles were 577 and 583 bytes, and execution was 465 and 477 bytes, respectively.

`mint_to` with 20 distinct additional excluded ATAs exceeded the plain limit in all four configurations. The fork tests bundled creation and first approval and then executed using the same address lookup table (ALT). Sizes are in bytes.

| Mint configuration | Plain create | Plain bundle | Plain execute | ALT bundle | ALT execute | Execution CU |
|---|---:|---:|---:|---:|---:|---:|
| Legacy owner list and BUFFER | 1,625 | 1,697 | 1,583 | 615 | 505 | 247,537 |
| Per-mint list and legacy BUFFER | 1,593 | 1,665 | 1,550 | 614 | 503 | 183,339 |
| Per-mint list and BUFFER | 1,785 | 1,857 | 1,748 | 620 | 515 | 181,634 |
| Per-mint BUFFER, mint multisig and separate per-mint stats | 1,849 | 1,921 | 1,814 | 622 | 519 | 212,833 |

Use an ALT for these large mints, the full step 18 switch (1,468 bytes to create, 634 with a table), and `set_managed_token_supply_exclusions` with more than 18 accounts (1,279 bytes to create at 20, 507 with a table).

1. Create the table with the transaction's non-signer, non-program accounts. Wait one slot after extending it before use, then freeze it to prevent deactivation while the proposal waits for approvals.
2. Use an ALT-aware Squads proposal builder to compile the vault message. Lookup indexes replace the full addresses embedded in the create transaction. Verify the resolved account list before approving. The CLI's plain Base58 transaction export can exceed the packet limit before import.
3. Use the same table in the versioned execution transaction to load the message's accounts without listing their full addresses in the packet. Set a 400,000-CU limit for the large mint or full switch execution. The 20-account mint peaked at 247,537 CU and the full switch took about 316,000 CU with a table.

Fund the vault before transition step 3. It pays about 0.065 SOL in rent for the accounts the transition creates, and the snapshot vault holds no SOL. Measurements are from [the Squads fork tests](../programs/onreapp/tests/squads_proposals.rs).

## A. Upgrade (nobody notices)

1. Update every `mint_to` caller (Squads templates, scripts, backend) to pass the ten new trailing fixed accounts and then the excluded token accounts in order as read-only remaining accounts. Start with the canonical ONyc ATAs of the configured non-default owners, including off-curve owners. Include an excluded ATA in the remaining accounts even when it is also a fixed account. Pass the canonical `supply_exclusions` PDA as writable and the canonical trailing `legacy_excluded_accounts` PDA as read-only, even if those PDAs are uninitialized. Mark the existing `circulating_supply_excluded_balance` writable. Use the program ID as `None` for other optional accounts that the current mode does not require. The deployed program ignores trailing accounts, so you can ship this account list before the upgrade. Rebuild saved transactions with the old layout and whenever the active exclusion list or its order changes.
2. Deploy the program upgrade. ONyc stays on the legacy BUFFER (`State::onyc_per_mint_buffer_active = false`). Legacy offers and BUFFER remain active, and `mint_to` uses the account list from step 1.
    - Verify that no modular `FulfillmentRequest` is open before deploying. The upgraded program records input and fulfilled amounts net of the fee charged at request creation.
    - Coordinate the upgrade with the backend's `CirculatingSupplyExcludedBalanceRefreshJob` and any other legacy exclusion refresh callers. Starting at the upgrade, `update_circulating_supply_excluded_balance` requires the canonical read-only `["supply_exclusions", onyc_mint]` PDA immediately after `system_program` and before the owner ATAs, even while the PDA is uninitialized. Switch to the new account list at the upgrade. The old binary counts the extra PDA as a remaining account and rejects it, and the new binary rejects the old account list.
    - Build: `anchor build` produces an SBPF v3 binary (ELF flags `0x3`). Mainnet accepts v3, and SIMD-0500 will reject v0, v1 and v2 builds on upgrade. Deploy with Solana CLI 4.3.0 or newer.
    - Extend first. The upgrade fails (`account data too small for instruction`) until the program is extended by the build size minus the deployed data length (`solana program show`): `solana program extend <program> <bytes>`. The number changes with every build, so compute it from the binary you deploy. For a 2,227,704-byte build against the 1,914,560 bytes deployed today, it is 313,144 bytes.
    - SOL: the payer needs the buffer rent (about 11.3 SOL for that build, returned by the upgrade) plus the extend rent (about 1.6 SOL, permanent).
    - Order: `write-buffer`, hand the buffer to the upgrade authority, `extend`, `upgrade`. Rehearse it first on a fork with the real CLI: `scripts/mainnet-fork/rehearse-upgrade.sh` does these steps against a local surfpool fork and prints the extend size and the SOL needed for the binary it is given.

## B. Register ONyc as a managed token (nobody notices)

3. `register_managed_token` for ONyc. The vault needs SOL from here on (see Squads proposals). Keep minting **direct** (the program PDA stays mint authority), because the legacy instructions can only mint directly.
4. `set_managed_token_mint_limits` to the **same** values as `State` `max_supply` / `max_mint_amount`. Registration starts with no caps (0 / 0), and setting the values already stored fails with `NoChange`, so skip this step while `State` has no caps either. That is the case on mainnet today.
5. `create_pricer` (USD, instance 0), then `sync_onyc_pricer_from_main_offer`. It copies the main offer's vectors unchanged, so the Pricer gives the same price and NAV adjustment. Before step 19 `add_pricer_vector` is rejected for this Pricer. The rejection applies only to ONyc's USD instance 0 Pricer; other ONyc Pricers and other tokens take `add_pricer_vector` as usual.
6. `set_managed_token_supply_exclusions` with the ATAs of the owners on the legacy exclusion list. The per-mint list takes over immediately and the instruction writes the same amount into both caches. The instruction replaces the whole list, so a list of more than 18 accounts needs a lookup table (see Squads proposals).
    - From this step, append the stored per-mint token accounts to `mint_to` in order and pass `None` for `legacy_excluded_accounts`. An empty per-mint list takes effect immediately and has no remaining accounts. Rebuild saved mint transactions with the active list.
    - `buildMintToIx` builds the raw instruction with all accounts. For large exclusion lists, use a Squads proposal builder that supports address lookup tables. The CLI's plain Base58 transaction export can exceed the packet size. See Squads proposals above.
    - From this step, the refresh job must call `refresh_managed_token_supply_exclusions` with the stored token accounts in order and the legacy cache as `legacy_excluded_balance`. Select the instruction based on whether the per-mint PDA is initialized. `update_circulating_supply_excluded_balance` now fails, even though ONyc still uses the legacy BUFFER. Continue to run `refresh_market_stats` after the exclusion refresh until step 19.
7. Select ONyc's market stats: `set_managed_token_market_stats` with the legacy `["market_stats"]` singleton, or `initialize_managed_token_market_stats` for a per-mint account.
8. `initialize_managed_token_buffer` for ONyc. It stays inactive until step 19. The switch creates the ONyc ATAs of its three vaults if they are missing.
9. Create the SPL mint multisig now, even if CCIP comes much later (system `create_account` + `InitializeMultisig` under ONyc's token program). The CCIP pool's final program ID must exist first: the pool signer PDA is derived from it, and the multisig's signers cannot change. The pool's mainnet build still declares Chainlink's ID as a placeholder, so [set OnRe's ID](../ccip/README.md#program-id) before this step.
    - `m = 1`;
    - signers: the program's `["mint_authority"]` PDA and the CCIP BurnMint pool's signer PDA, and nothing else.

    The signer set cannot change later. With `m = 1`, every signer can mint without the program's caps and can move mint authority away with SPL `set_authority`; after that the program cannot mint and the step 28 rollback fails. Add only these two program addresses, never a wallet. onreapp moves mint authority only when the boss signs. The CCIP pool moves it when its upgrade authority signs, even without an upgrade, and its `owner` can add a source pool of its own and mint through it. Before step 27 the pool's upgrade authority, `owner` and `rate_limit_admin` must therefore all be the Squads vault that holds onreapp's upgrade authority. Creating the multisig changes nothing: the PDA stays mint authority, and the program ignores the multisig while minting is direct.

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
    - exclusions: `set_managed_token_supply_exclusions` updates both caches. Keep the corresponding legacy owners aligned with `set_circulating_supply_excluded_accounts` if preserving rollback readiness.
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
21. Worker jobs (choose the BUFFER and market-stat instructions by the switch flag):
    - replace `settle_buffer` with `settle_managed_token_buffer`;
    - replace `refresh_market_stats` (it now fails) with `refresh_managed_token_market_stats` and continue to run `refresh_managed_token_supply_exclusions` first.
22. Settings now go through the modular instructions:
    - `set_buffer_gross_apr` / `set_buffer_fee_config` → `set_managed_token_buffer_settings`
    - `burn_for_nav_increase` → `burn_managed_token_for_nav_increase`
    - caps → `set_managed_token_mint_limits` only (the `State` caps no longer matter)
23. Move balances out of the legacy vaults:
    - legacy BUFFER reserve (`withdraw_reserve_vault`) and fee vaults (`withdraw_configurable_vault`) → the per-mint BUFFER vaults;
    - legacy offer and redemption vaults (`offer_vault_withdraw`, `redemption_vault_withdraw`) → the modular vaults.
24. Rebuild any saved `mint_to` Squads transactions. They now need the fixed per-mint BUFFER accounts as well as the ordered excluded token accounts, which `buildMintToIx` fills in from the live configuration. Keep `supply_exclusions` writable.
25. Verify:
    - a legacy `take_offer_v2` fails;
    - a modular `take_offer` and `mint_to` succeed;
    - `MarketStats` NAV equals the Pricer NAV;
    - an immediate `settle_managed_token_buffer` mints nothing.

## F. Optional: CCIP mint multisig (any time after step 19)

Not before step 19: legacy instructions only mint directly, so with a multisig they would fail or silently stop minting and burning. The program enforces this: before the switch, `enable_managed_token_mint_multisig` fails for ONyc (`MintMultisigBeforeBufferSwitch`).

26. Prepare. None of this changes who can mint:
    1. Use the step 9 multisig.
    2. Set up the CCIP token pool for ONyc on the Chainlink side. Follow the pool's [custody rules](../ccip/README.md#custody):
        - Order: deploy the pool, transfer its upgrade authority to the Squads vault that holds onreapp's, then run `init_global_config` and `initialize` as transactions of that vault. The vault is then the pool's `owner` and `rate_limit_admin` from the start, and pays the rent.
        - After the transfer, `solana program dump` the pool and compare its sha256 with the release build.
        - Before step 27, verify the upgrade authority, `owner`, empty `proposed_owner`, `rate_limit_admin`, `router` and `rmn_remote`.
        - Open point: on mainnet the boss and the upgrade authority are vaults of different multisigs. The pool's `set_router` and `set_rmn` need one signer that is both upgrade authority and `owner`, and the upgrade multisig's 6-hour time lock then also applies to pool initialization.
    3. Check that every client already passes the multisig (step 12). Saved `mint_to` Squads transactions must pass it too.
    4. Set the pool signer with `set_managed_token_bridge_settler` and register the pool lookup table with the accounts needed for bridge settlement ([indexes and writable bits](../ccip/README.md#pool-lookup-table)).
    5. Register the pool on interface 2 (`set_pool_interface_implementation`, `WithoutExtendedLookupTable`). Before choosing it on mainnet, ask Chainlink for the production lane's default and mandated CCVs: a send has room for only one. Then create the pool's fee vault ATA for each fee token, and decide on CCVs, allowed finality, pool fees and rate limits: [what to configure and the defaults](../ccip/README.md#what-an-operator-configures-for-interface-2). The same registration serves CCIP 1.6 lanes.
27. Make the switch in **one** Squads transaction, in this order:
    1. `transfer_mint_authority_to_boss`: PDA → boss (the Squads vault).
    2. SPL Token `set_authority` (`MintTokens`), signed by the boss: boss → multisig.
    3. `enable_managed_token_mint_multisig` with the multisig. It checks that the multisig is `m = 1`, contains the PDA and holds mint authority.

    Never execute instruction 1 on its own, because then the program cannot mint at all.
28. Verify a modular `take_offer`, `mint_to` and `settle_managed_token_buffer`.
    - Rollback: `disable_managed_token_mint_multisig` alone. It reclaims mint authority to the PDA by signing as the multisig member.
    - Clients that always pass the multisig are not affected: the program ignored it before the flip and mints through it afterwards. A client that does not pass it fails with `MintMultisigRequired` from the flip on.
    - CCIP mints are outside ONyc's per-mint caps. The pool settles BUFFER before each bridge mint or burn. onreapp records the post-bridge supply for the next accrual and uses it to refresh market stats.

## Rollback

- **Before step 19:** upgrading back to the previous program is safe only while no modular worker offers have been created or used. Legacy offers, the legacy BUFFER and `mint_to` work as before, and upgrading forward again preserves the modular accounts. The previous program cannot handle modular worker offers or fulfill or cancel their requests. Restore the legacy exclusion refresh job and its old account list, and recompute the cache from the legacy owners before refreshing market stats.
- **When upgrading forward again:** if ONyc's per-mint list already exists and the legacy owner list changed, first replace the per-mint list with the corresponding ATAs. Refresh both exclusion caches with `mint_to` or `refresh_managed_token_supply_exclusions` before publishing market stats.
- **After step 19:** do not roll back. The previous program fails on buys, `mint_to` and `settle_buffer` until the legacy vectors are re-added and the offers re-enabled, and it goes back to the legacy BUFFER settings and timestamp.
- **Rollback binary:** keep the previous program built as SBPF v3. Once SIMD-0500 is active, the v0 binary deployed today cannot be deployed again.

mod common;

use anchor_lang::AccountDeserialize;
use anchor_spl::token::spl_token;
use common::*;
use onreapp::{instructions::MAX_BUFFER_GROSS_APR, state::CirculatingSupplyExcludedBalance};
use solana_sdk::clock::Clock;
use solana_sdk::instruction::AccountMeta;
use solana_sdk::pubkey::Pubkey;
use solana_sdk::signature::Keypair;
use solana_sdk::signer::Signer;

// NAV/price scale is 1e9: 1.0 NAV = 1_000_000_000.
const NAV_1_0: u64 = 1_000_000_000;
const NAV_AFTER_ONE_DAY_AT_5_PERCENT_APR: u64 = 1_000_136_986;
const YEAR_SECONDS: u64 = 31_536_000;
const HALF_YEAR_SECONDS: u64 = 15_768_000;
const THIRTY_DAYS_SECONDS: u64 = 2_592_000;

// BUFFER math reference used by tests:
//
// Accrue:
//   spread = max(0, gross_yield - current_yield)        // APR scale 1e6
//   gross_mint = lowest_supply * spread * dt / (YEAR * 1e6 + current_yield * dt)
//
// Fee split on accrual:
//   management_slice_apr = min(spread, management_fee_apr)
//   management_fee = floor(gross_mint * management_slice_apr / spread)
//   remaining = gross_mint - management_fee
//   if HWM is disabled, or performance_hwm_nav is initialized and current_nav >= it:
//     performance_fee = floor(remaining * performance_fee_bps / 10000)
//   else:
//     performance_fee = 0
//   buffer_mint = remaining - performance_fee
//
// High-water mark:
// - HWM is tracked in NAV/price units, not vault balance.
// - The first baseline accrual seeds HWM without charging performance fees.
// - With HWM enabled, performance fees are charged only after HWM has been initialized.
//
// Burn for NAV support:
//   total_assets      = circulating_supply * current_nav / 1e9
//   assets_after      = total_assets - asset_adjustment_amount
//   required_supply   = ceil(assets_after * 1e9 / quoted_nav)
//   burn_amount       = circulating_supply - required_supply
//
// Units:
// - quoted_nav/current_nav: 1e9 scale
// - asset_adjustment_amount/total_assets: token-in mint base units
//   (e.g. USDC offer => micro-USDC)
// - supply and burn amount: ONyc base units

const ONE_YEAR_SECONDS: u64 = 31_536_000;
const NAV_AFTER_ONE_YEAR_AT_5_PERCENT_APR: u64 = 1_051_411_506;

#[test]
fn test_mint_to_refreshes_legacy_exclusions_after_transfer_and_buffer_accrual() {
    let (mut svm, payer, _, onyc_mint, holder) = setup_buffer_context(250_000, 0, 100, 1_000);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;
    let reserve = find_reserve_vault_authority_pda().0;
    let management = find_management_fee_vault_pda().0;
    let performance = find_performance_fee_vault_pda().0;
    let holder_ata = create_token_account(&mut svm, &onyc_mint, &holder.pubkey(), 123_000_000);
    let excluded = set_and_refresh_circulating_supply_exclusions(
        &mut svm,
        &payer,
        &onyc_mint,
        &[boss, reserve, performance, holder.pubkey()],
    );
    let management_ata = derive_ata(&management, &onyc_mint, &TOKEN_PROGRAM_ID);
    let moved = 23_000_000;
    let transfer = spl_token::instruction::transfer(
        &TOKEN_PROGRAM_ID,
        &holder_ata,
        &management_ata,
        &holder.pubkey(),
        &[],
        moved,
    )
    .unwrap();
    send_tx(&mut svm, &[transfer], &[&payer, &holder]).unwrap();
    let before_management = get_token_balance(&svm, &management_ata);

    let supply_before = get_mint_supply(&svm, &onyc_mint);
    let amount = 100_000_000;
    advance_clock_by(&mut svm, THIRTY_DAYS_SECONDS);
    let mut mint =
        build_mint_to_ix_for_offer(&boss, &onyc_mint, amount, &TOKEN_PROGRAM_ID, &main_offer);
    mint.accounts.extend(
        excluded
            .iter()
            .map(|ata| AccountMeta::new_readonly(*ata, false)),
    );
    send_tx(&mut svm, &[mint], &[&payer]).unwrap();

    let supply_after = get_mint_supply(&svm, &onyc_mint);
    assert!(supply_after > supply_before + amount);
    assert_eq!(read_buffer_state(&svm).previous_supply, supply_after);
    let stats = read_market_stats(&svm);
    let management_delta = get_token_balance(&svm, &management_ata) - before_management;
    assert!(management_delta > 0);
    assert_eq!(stats.circulating_supply, moved + management_delta);
    assert_eq!(stats.tvl, moved + management_delta);
    let cache_pda = find_circulating_supply_excluded_balance_pda().0;
    let cache_data = svm.get_account(&cache_pda).unwrap().data;
    let cache =
        CirculatingSupplyExcludedBalance::try_deserialize(&mut cache_data.as_slice()).unwrap();
    let clock: Clock = svm.get_sysvar();
    assert_eq!(cache.amount, supply_after - stats.circulating_supply);
    assert_eq!(cache.last_updated_at, clock.unix_timestamp);
    assert_eq!(cache.last_updated_slot, clock.slot);
}

#[test]
fn test_mint_to_initializes_unrefreshed_legacy_exclusion_cache() {
    let (mut svm, payer, _, onyc_mint, _) = setup_buffer_context(50_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;
    let cache_pda = find_circulating_supply_excluded_balance_pda().0;
    assert!(svm.get_account(&cache_pda).is_none());
    let reserve = find_reserve_vault_authority_pda().0;
    let reserve_ata = derive_ata(&reserve, &onyc_mint, &TOKEN_PROGRAM_ID);
    assert_eq!(get_token_balance(&svm, &reserve_ata), 0);
    let reserve_balance = 123_000_000;
    create_token_account(&mut svm, &onyc_mint, &reserve, reserve_balance);
    let set = build_set_circulating_supply_excluded_accounts_ix(&boss, &[boss, reserve]);
    send_tx(&mut svm, &[set], &[&payer]).unwrap();

    let amount = 100_000_000;
    let mut mint =
        build_mint_to_ix_for_offer(&boss, &onyc_mint, amount, &TOKEN_PROGRAM_ID, &main_offer);
    let boss_ata = derive_ata(&boss, &onyc_mint, &TOKEN_PROGRAM_ID);
    mint.accounts
        .extend([boss_ata, reserve_ata].map(|ata| AccountMeta::new_readonly(ata, false)));
    send_tx(&mut svm, &[mint], &[&payer]).unwrap();

    assert!(svm.get_account(&cache_pda).is_some());
    assert_eq!(get_token_balance(&svm, &reserve_ata), reserve_balance);
    assert_eq!(read_market_stats(&svm).circulating_supply, 0);
}

#[test]
fn test_mint_to_requires_exact_legacy_exclusion_accounts_with_a_warm_cache() {
    let (mut svm, payer, _, onyc_mint, other) = setup_buffer_context(50_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;
    let owners = [boss, other.pubkey()];
    create_token_account(&mut svm, &onyc_mint, &owners[1], 123_000_000);
    let excluded =
        set_and_refresh_circulating_supply_exclusions(&mut svm, &payer, &onyc_mint, &owners);

    let amount = 100_000_000;
    let mut mint =
        build_mint_to_ix_for_offer(&boss, &onyc_mint, amount, &TOKEN_PROGRAM_ID, &main_offer);
    let supply = get_mint_supply(&svm, &onyc_mint);
    let cache_pda = find_circulating_supply_excluded_balance_pda().0;
    let cache_before = svm.get_account(&cache_pda).unwrap().data;
    for (accounts, error) in [
        (vec![excluded[0]], "MissingExcludedTokenAccount"),
        (
            vec![excluded[1], excluded[0]],
            "InvalidExcludedTokenAccount",
        ),
        (
            vec![excluded[0], excluded[1], excluded[0]],
            "TooManyExcludedTokenAccounts",
        ),
    ] {
        let mut invalid_mint = mint.clone();
        invalid_mint.accounts.extend(
            accounts
                .into_iter()
                .map(|ata| AccountMeta::new_readonly(ata, false)),
        );
        let failure = send_tx(&mut svm, &[invalid_mint], &[&payer]).unwrap_err();
        assert!(
            failure.meta.logs.iter().any(|log| log.contains(error)),
            "{:?}",
            failure.meta.logs
        );
        assert_eq!(get_mint_supply(&svm, &onyc_mint), supply);
        assert_eq!(svm.get_account(&cache_pda).unwrap().data, cache_before);
    }

    mint.accounts.extend(
        excluded
            .into_iter()
            .map(|ata| AccountMeta::new_readonly(ata, false)),
    );
    send_tx(&mut svm, &[mint], &[&payer]).unwrap();
    assert_eq!(read_market_stats(&svm).circulating_supply, 0);
}

fn setup_buffer_context(
    gross_yield: u64,
    current_yield: u64,
    management_fee_basis_points: u16,
    performance_fee_basis_points: u16,
) -> (litesvm::LiteSVM, Keypair, Pubkey, Pubkey, Keypair) {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);
    let yield_token_in_mint = create_mint(&mut svm, &payer, 6, &boss);
    let caller = Keypair::new();
    svm.airdrop(&caller.pubkey(), INITIAL_LAMPORTS).unwrap();

    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let now = get_clock_time(&svm);
    let ix = build_add_offer_vector_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        Some(now),
        now,
        NAV_1_0,
        0,
        86_400,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_make_offer_ix(
        &boss,
        &yield_token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);
    let (offer_pda, _) = find_offer_pda(&yield_token_in_mint, &onyc_mint);

    let ix = build_add_offer_vector_ix(
        &boss,
        &yield_token_in_mint,
        &onyc_mint,
        Some(now),
        now,
        NAV_1_0,
        current_yield,
        86_400,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_transfer_mint_authority_to_program_ix(&boss, &onyc_mint, &TOKEN_PROGRAM_ID);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_set_main_offer_ix(&boss, &offer_pda);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_mint_to_ix_for_offer(
        &boss,
        &onyc_mint,
        1_000_000_000,
        &TOKEN_PROGRAM_ID,
        &offer_pda,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_initialize_buffer_ix(&boss, &offer_pda, &onyc_mint);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_set_buffer_gross_yield_ix(&boss, &offer_pda, &onyc_mint, gross_yield);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    if management_fee_basis_points != 0 || performance_fee_basis_points != 0 {
        let ix = build_set_buffer_fee_config_ix(
            &boss,
            &offer_pda,
            &onyc_mint,
            management_fee_basis_points,
            performance_fee_basis_points,
            true,
        );
        send_tx(&mut svm, &[ix], &[&payer]).unwrap();
        advance_slot(&mut svm);
    }

    (svm, payer, token_in_mint, onyc_mint, caller)
}

fn setup_buffer_without_market_stats() -> (litesvm::LiteSVM, Keypair, Keypair, Pubkey, Pubkey) {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);

    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let now = get_clock_time(&svm);
    let ix = build_add_offer_vector_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        Some(now),
        now,
        NAV_1_0,
        0,
        86_400,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let main_offer = find_offer_pda(&token_in_mint, &onyc_mint).0;
    let ix = build_set_main_offer_ix(&boss, &main_offer);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    create_token_account(&mut svm, &onyc_mint, &boss, 1_000_000_000);
    let ix = build_transfer_mint_authority_to_program_ix(&boss, &onyc_mint, &TOKEN_PROGRAM_ID);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix = build_initialize_buffer_ix(&boss, &main_offer, &onyc_mint);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    assert!(svm.get_account(&find_market_stats_pda().0).is_none());

    // Keep the boss distinct from the transaction fee payer. Solana always
    // promotes the fee payer to writable, which would mask a missing
    // `#[account(mut)]` on the boss account metadata under test.
    let new_boss = Keypair::new();
    svm.airdrop(&new_boss.pubkey(), INITIAL_LAMPORTS).unwrap();
    let ix = build_propose_boss_ix(&boss, &new_boss.pubkey());
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    let ix = build_accept_boss_ix(&new_boss.pubkey());
    send_tx(&mut svm, &[ix], &[&payer, &new_boss]).unwrap();

    (svm, payer, new_boss, onyc_mint, main_offer)
}

fn setup_transfer_fee_onyc_buffer() -> (litesvm::LiteSVM, Keypair, Pubkey, Keypair) {
    let (mut svm, payer, _default_onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let onyc_mint = create_mint_2022_with_transfer_fee(&mut svm, &payer, 9, &boss, 100, 1_000_000);
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);
    let caller = Keypair::new();
    svm.airdrop(&caller.pubkey(), INITIAL_LAMPORTS).unwrap();

    let ix = build_set_onyc_mint_ix(&boss, &onyc_mint);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let (offer_pda, _) = find_offer_pda(&token_in_mint, &onyc_mint);
    let ix = build_set_main_offer_ix(&boss, &offer_pda);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_initialize_buffer_ix_with_token_program(
        &boss,
        &offer_pda,
        &onyc_mint,
        &TOKEN_2022_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    (svm, payer, onyc_mint, caller)
}

fn assert_discounted_buffer_accrual(
    gross_yield: u64,
    current_yield: u64,
    seconds_elapsed: u64,
    old_flat_mint_amount: u64,
    expected_discounted_mint_amount: u64,
    expected_overmint_amount: u64,
) {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(gross_yield, current_yield, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    advance_slot(&mut svm);
    advance_clock_by(&mut svm, seconds_elapsed);

    let ix = build_mint_to_ix_for_offer(&boss, &onyc_mint, 0, &TOKEN_PROGRAM_ID, &state.main_offer);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let buffer_state_after_accrual = read_buffer_state(&svm);
    assert_eq!(
        old_flat_mint_amount - expected_discounted_mint_amount,
        expected_overmint_amount
    );
    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        expected_discounted_mint_amount
    );
    assert_eq!(
        get_mint_supply(&svm, &onyc_mint),
        1_000_000_000 + expected_discounted_mint_amount
    );
    assert_eq!(
        buffer_state_after_accrual.previous_supply,
        1_000_000_000 + expected_discounted_mint_amount
    );
}

fn trigger_buffer_accrual(svm: &mut litesvm::LiteSVM, payer: &Keypair, onyc_mint: &Pubkey) {
    let boss = payer.pubkey();
    let main_offer = read_state(svm).main_offer;
    let ix = build_mint_to_ix_for_offer(&boss, onyc_mint, 0, &TOKEN_PROGRAM_ID, &main_offer);
    send_tx(svm, &[ix], &[payer]).unwrap();
}

#[test]
fn test_worker_can_settle_buffer_without_a_trade() {
    let (mut svm, payer, _token_in_mint, onyc_mint, worker) =
        setup_buffer_context(100_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;

    let ix = build_set_worker_ix(&boss, &worker.pubkey());
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);

    let supply_before = get_mint_supply(&svm, &onyc_mint);
    let ix = build_settle_buffer_ix(&worker.pubkey(), &main_offer, &onyc_mint);
    send_tx(&mut svm, &[ix], &[&worker]).unwrap();

    let buffer_state = read_buffer_state(&svm);
    let supply_after = get_mint_supply(&svm, &onyc_mint);
    assert!(supply_after > supply_before);
    assert_eq!(buffer_state.previous_supply, supply_after);
}

#[test]
fn test_non_worker_cannot_settle_buffer() {
    let (mut svm, payer, _token_in_mint, onyc_mint, worker) =
        setup_buffer_context(100_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;
    let unauthorized = Keypair::new();
    svm.airdrop(&unauthorized.pubkey(), INITIAL_LAMPORTS)
        .unwrap();

    let ix = build_set_worker_ix(&boss, &worker.pubkey());
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);

    let ix = build_settle_buffer_ix(&unauthorized.pubkey(), &main_offer, &onyc_mint);
    let result = send_tx(&mut svm, &[ix], &[&unauthorized]);
    assert!(result.is_err(), "non-worker should not settle BUFFER");
}

#[test]
fn test_initialize_buffer_success() {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);
    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    let (offer_pda, _) = find_offer_pda(&token_in_mint, &onyc_mint);

    let ix = build_set_main_offer_ix(&boss, &offer_pda);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix = build_initialize_buffer_ix(&boss, &offer_pda, &onyc_mint);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let buffer_state = read_buffer_state(&svm);
    assert_eq!(buffer_state.onyc_mint, onyc_mint);
    assert_eq!(buffer_state.gross_yield, 0);
    assert_eq!(buffer_state.previous_supply, 0);
    assert_eq!(buffer_state.management_fee_basis_points, 0);
    assert_eq!(buffer_state.performance_fee_basis_points, 0);
    assert_eq!(buffer_state.performance_fee_high_watermark, 0);
    assert!(buffer_state.performance_fee_high_watermark_enabled);

    let (reserve_vault_authority_pda, _) = find_reserve_vault_authority_pda();
    let buffer_vault_ata = derive_ata(&reserve_vault_authority_pda, &onyc_mint, &TOKEN_PROGRAM_ID);
    let (management_fee_vault_pda, _) = find_management_fee_vault_pda();
    let management_fee_vault_ata =
        derive_ata(&management_fee_vault_pda, &onyc_mint, &TOKEN_PROGRAM_ID);
    let (performance_fee_vault_pda, _) = find_performance_fee_vault_pda();
    let performance_fee_vault_ata =
        derive_ata(&performance_fee_vault_pda, &onyc_mint, &TOKEN_PROGRAM_ID);
    assert!(svm.get_account(&buffer_vault_ata).is_some());
    assert!(svm.get_account(&management_fee_vault_ata).is_some());
    assert!(svm.get_account(&performance_fee_vault_ata).is_some());
}

#[test]
fn test_initialize_buffer_requires_state_main_offer() {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);
    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    let (offer_pda, _) = find_offer_pda(&token_in_mint, &onyc_mint);

    let ix = build_initialize_buffer_ix(&boss, &offer_pda, &onyc_mint);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "initialize_buffer should require state.main_offer"
    );
}

#[test]
fn test_set_main_offer_updates_program_state() {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint_a = create_mint(&mut svm, &payer, 6, &boss);
    let token_in_mint_b = create_mint(&mut svm, &payer, 6, &boss);
    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint_a,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint_b,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let (offer_a_pda, _) = find_offer_pda(&token_in_mint_a, &onyc_mint);
    let (offer_b_pda, _) = find_offer_pda(&token_in_mint_b, &onyc_mint);

    let ix = build_set_main_offer_ix(&boss, &offer_a_pda);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix = build_initialize_buffer_ix(&boss, &offer_a_pda, &onyc_mint);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_set_main_offer_ix(&boss, &offer_b_pda);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    assert_eq!(read_state(&svm).main_offer, offer_b_pda);
}

#[test]
fn test_set_main_offer_rejects_offer_with_wrong_token_out_mint() {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);
    let wrong_token_out_mint = create_mint(&mut svm, &payer, 9, &boss);

    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &wrong_token_out_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let (offer_pda, _) = find_offer_pda(&token_in_mint, &wrong_token_out_mint);
    let ix = build_set_main_offer_ix(&boss, &offer_pda);
    let result = send_tx(&mut svm, &[ix], &[&payer]);

    assert!(
        result.is_err(),
        "set_main_offer should reject offers whose token_out_mint is not state.onyc_mint"
    );
    assert_eq!(read_state(&svm).main_offer, Pubkey::default());
    assert_ne!(wrong_token_out_mint, onyc_mint);
}

#[test]
fn test_mint_to_rejects_noncanonical_buffer_state_account() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(100_000, 0, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;

    let mut ix =
        build_mint_to_ix_for_offer(&boss, &onyc_mint, 1_000_000, &TOKEN_PROGRAM_ID, &main_offer);
    ix.accounts[9].pubkey = Pubkey::new_unique();

    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "mint_to should reject a non-canonical buffer_state account instead of skipping accrual"
    );
}

#[test]
fn test_deposit_reserve_vault_allows_any_depositor() {
    let (mut svm, _payer, _token_in_mint, onyc_mint, caller) = setup_buffer_context(1, 0, 0, 0);
    let deposit_amount = 250_000_000;
    let caller_onyc_ata =
        create_token_account(&mut svm, &onyc_mint, &caller.pubkey(), deposit_amount);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    let ix = build_deposit_reserve_vault_ix(&caller.pubkey(), &onyc_mint, deposit_amount);
    send_tx(&mut svm, &[ix], &[&caller]).unwrap();

    assert_eq!(get_token_balance(&svm, &caller_onyc_ata), 0);
    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        deposit_amount
    );
}

#[test]
fn test_deposit_reserve_vault_rejects_when_killed() {
    let (mut svm, payer, _token_in_mint, onyc_mint, caller) = setup_buffer_context(1, 0, 0, 0);
    let boss = payer.pubkey();
    let deposit_amount = 250_000_000;
    create_token_account(&mut svm, &onyc_mint, &caller.pubkey(), deposit_amount);

    let ix = build_set_kill_switch_ix(&boss, true);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix = build_deposit_reserve_vault_ix(&caller.pubkey(), &onyc_mint, deposit_amount);
    let result = send_tx(&mut svm, &[ix], &[&caller]);
    assert!(
        result.is_err(),
        "kill switch should block reserve vault deposits"
    );
}

#[test]
fn test_deposit_reserve_vault_rejects_transfer_fee_onyc() {
    let (mut svm, _payer, onyc_mint, caller) = setup_transfer_fee_onyc_buffer();
    let deposit_amount = 250_000_000;
    let caller_onyc_ata =
        create_token_account_2022(&mut svm, &onyc_mint, &caller.pubkey(), deposit_amount);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_2022_PROGRAM_ID,
    );

    let ix = build_deposit_reserve_vault_ix_with_token_program(
        &caller.pubkey(),
        &onyc_mint,
        deposit_amount,
        &TOKEN_2022_PROGRAM_ID,
    );
    let result = send_tx(&mut svm, &[ix], &[&caller]);
    assert!(
        result.is_err(),
        "reserve deposits should reject Token-2022 ONyc with transfer fees"
    );
    assert_eq!(get_token_balance(&svm, &caller_onyc_ata), deposit_amount);
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 0);
}

#[test]
fn test_withdraw_reserve_vault_allows_boss() {
    let (mut svm, payer, _token_in_mint, onyc_mint, caller) = setup_buffer_context(1, 0, 0, 0);
    let deposit_amount = 300_000_000;
    let withdraw_amount = 120_000_000;
    create_token_account(&mut svm, &onyc_mint, &caller.pubkey(), deposit_amount);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let boss_onyc_ata = derive_ata(&payer.pubkey(), &onyc_mint, &TOKEN_PROGRAM_ID);

    let deposit_ix = build_deposit_reserve_vault_ix(&caller.pubkey(), &onyc_mint, deposit_amount);
    send_tx(&mut svm, &[deposit_ix], &[&caller]).unwrap();

    let withdraw_ix = build_withdraw_reserve_vault_ix(&payer.pubkey(), &onyc_mint, withdraw_amount);
    send_tx(&mut svm, &[withdraw_ix], &[&payer]).unwrap();

    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        deposit_amount - withdraw_amount
    );
    assert_eq!(
        get_token_balance(&svm, &boss_onyc_ata),
        1_000_000_000 + withdraw_amount
    );
}

#[test]
fn test_withdraw_reserve_vault_rejects_transfer_fee_onyc() {
    let (mut svm, payer, onyc_mint, _caller) = setup_transfer_fee_onyc_buffer();
    let boss = payer.pubkey();
    let reserve_amount = 300_000_000;
    let reserve_vault_onyc_ata = create_token_account_2022(
        &mut svm,
        &onyc_mint,
        &find_reserve_vault_authority_pda().0,
        reserve_amount,
    );

    let ix = build_withdraw_reserve_vault_ix_with_token_program(
        &boss,
        &onyc_mint,
        120_000_000,
        &TOKEN_2022_PROGRAM_ID,
    );
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "reserve withdrawals should reject Token-2022 ONyc with transfer fees"
    );
    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        reserve_amount
    );
}

#[test]
fn test_withdraw_reserve_vault_rejects_non_boss() {
    let (mut svm, _payer, _token_in_mint, onyc_mint, caller) = setup_buffer_context(1, 0, 0, 0);
    let deposit_amount = 150_000_000;
    create_token_account(&mut svm, &onyc_mint, &caller.pubkey(), deposit_amount);

    let deposit_ix = build_deposit_reserve_vault_ix(&caller.pubkey(), &onyc_mint, deposit_amount);
    send_tx(&mut svm, &[deposit_ix], &[&caller]).unwrap();

    let withdraw_ix = build_withdraw_reserve_vault_ix(&caller.pubkey(), &onyc_mint, 1);
    let result = send_tx(&mut svm, &[withdraw_ix], &[&caller]);
    assert!(result.is_err(), "non-boss withdrawal should fail");
}

#[test]
fn test_withdraw_reserve_vault_rejects_when_killed() {
    let (mut svm, payer, _token_in_mint, onyc_mint, caller) = setup_buffer_context(1, 0, 0, 0);
    let boss = payer.pubkey();
    let deposit_amount = 150_000_000;
    create_token_account(&mut svm, &onyc_mint, &caller.pubkey(), deposit_amount);

    let deposit_ix = build_deposit_reserve_vault_ix(&caller.pubkey(), &onyc_mint, deposit_amount);
    send_tx(&mut svm, &[deposit_ix], &[&caller]).unwrap();

    let ix = build_set_kill_switch_ix(&boss, true);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let withdraw_ix = build_withdraw_reserve_vault_ix(&boss, &onyc_mint, 1);
    let result = send_tx(&mut svm, &[withdraw_ix], &[&payer]);
    assert!(
        result.is_err(),
        "kill switch should block reserve vault withdrawals"
    );
}

#[test]
fn test_set_main_offer_rejects_no_change() {
    let (mut svm, payer, onyc_mint) = setup_initialized();
    let boss = payer.pubkey();
    let token_in_mint = create_mint(&mut svm, &payer, 6, &boss);

    let ix = build_make_offer_ix(
        &boss,
        &token_in_mint,
        &onyc_mint,
        0,
        false,
        true,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let (offer_pda, _) = find_offer_pda(&token_in_mint, &onyc_mint);
    let ix = build_set_main_offer_ix(&boss, &offer_pda);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix = build_set_main_offer_ix(&boss, &offer_pda);
    let result = send_tx(&mut svm, &[ix], &[&payer]);

    assert!(
        result.is_err(),
        "set_main_offer should reject no-op updates"
    );
}

#[test]
fn test_set_buffer_gross_yield_lazily_initializes_market_stats() {
    let (mut svm, payer, boss, onyc_mint, main_offer) = setup_buffer_without_market_stats();

    let ix = build_set_buffer_gross_yield_ix(&boss.pubkey(), &main_offer, &onyc_mint, 150_000);
    send_tx(&mut svm, &[ix], &[&payer, &boss]).unwrap();

    assert_eq!(read_buffer_state(&svm).gross_yield, 150_000);
    assert_eq!(read_market_stats(&svm).nav, NAV_1_0);
}

#[test]
fn test_set_buffer_fee_config_lazily_initializes_market_stats() {
    let (mut svm, payer, boss, onyc_mint, main_offer) = setup_buffer_without_market_stats();

    let ix =
        build_set_buffer_fee_config_ix(&boss.pubkey(), &main_offer, &onyc_mint, 100, 1_000, true);
    send_tx(&mut svm, &[ix], &[&payer, &boss]).unwrap();

    let buffer_state = read_buffer_state(&svm);
    assert_eq!(buffer_state.management_fee_basis_points, 100);
    assert_eq!(buffer_state.performance_fee_basis_points, 1_000);
    assert!(buffer_state.performance_fee_high_watermark_enabled);
    assert_eq!(read_market_stats(&svm).nav, NAV_1_0);
}

#[test]
fn test_burn_for_nav_increase_lazily_initializes_market_stats() {
    let (mut svm, payer, boss, onyc_mint, main_offer) = setup_buffer_without_market_stats();

    let ix = build_deposit_reserve_vault_ix(&payer.pubkey(), &onyc_mint, 300_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    assert!(svm.get_account(&find_market_stats_pda().0).is_none());

    let ix = build_burn_for_nav_increase_ix(&boss.pubkey(), &main_offer, &onyc_mint, 100_000_000);
    send_tx(&mut svm, &[ix], &[&payer, &boss]).unwrap();

    assert_eq!(get_mint_supply(&svm, &onyc_mint), 900_000_000);
    assert_eq!(read_market_stats(&svm).nav, NAV_1_0);
}

#[test]
fn test_set_buffer_gross_yield_rejects_no_change() {
    let (mut svm, payer, _token_in_mint, _onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);
    let onyc_mint = state.onyc_mint;

    let ix = build_set_buffer_gross_yield_ix(&boss, &state.main_offer, &onyc_mint, 150_000);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(result.is_err(), "setting same gross yield should fail");
}

#[test]
fn test_set_buffer_gross_yield_accepts_maximum_apr() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix =
        build_set_buffer_gross_yield_ix(&boss, &state.main_offer, &onyc_mint, MAX_BUFFER_GROSS_APR);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    assert_eq!(read_buffer_state(&svm).gross_yield, MAX_BUFFER_GROSS_APR);
}

#[test]
fn test_set_buffer_gross_yield_rejects_apr_above_maximum() {
    let initial_gross_yield = 150_000;
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(initial_gross_yield, 50_000, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix = build_set_buffer_gross_yield_ix(
        &boss,
        &state.main_offer,
        &onyc_mint,
        MAX_BUFFER_GROSS_APR + 1,
    );

    assert!(
        send_tx(&mut svm, &[ix], &[&payer]).is_err(),
        "gross APR above 100% should fail"
    );
    assert_eq!(read_buffer_state(&svm).gross_yield, initial_gross_yield);
}

#[test]
fn test_set_buffer_gross_yield_rejects_non_boss() {
    let (mut svm, _payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 0, 0);
    let state = read_state(&svm);
    let non_boss = Keypair::new();
    svm.airdrop(&non_boss.pubkey(), INITIAL_LAMPORTS).unwrap();

    let ix =
        build_set_buffer_gross_yield_ix(&non_boss.pubkey(), &state.main_offer, &onyc_mint, 200_000);
    let result = send_tx(&mut svm, &[ix], &[&non_boss]);
    assert!(result.is_err(), "non-boss should not update gross APR");
    assert_eq!(read_buffer_state(&svm).gross_yield, 150_000);
}

#[test]
fn test_set_buffer_gross_yield_rejects_when_killed() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix = build_set_kill_switch_ix(&boss, true);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix = build_set_buffer_gross_yield_ix(&boss, &state.main_offer, &onyc_mint, 200_000);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "kill switch should block gross APR updates that can settle accrual"
    );
    assert_eq!(read_buffer_state(&svm).gross_yield, 150_000);
}

#[test]
fn test_set_buffer_fee_config_rejects_no_change() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix = build_set_buffer_fee_config_ix(&boss, &state.main_offer, &onyc_mint, 100, 1_000, true);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(result.is_err(), "setting same fee config should fail");
}

#[test]
fn test_set_buffer_fee_config_allows_high_watermark_toggle_only() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix =
        build_set_buffer_fee_config_ix(&boss, &state.main_offer, &onyc_mint, 100, 1_000, false);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    assert!(!read_buffer_state(&svm).performance_fee_high_watermark_enabled);
}

#[test]
fn test_set_buffer_fee_config_rejects_non_boss() {
    let (mut svm, _payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let state = read_state(&svm);
    let non_boss = Keypair::new();
    svm.airdrop(&non_boss.pubkey(), INITIAL_LAMPORTS).unwrap();

    let ix = build_set_buffer_fee_config_ix(
        &non_boss.pubkey(),
        &state.main_offer,
        &onyc_mint,
        200,
        2_000,
        false,
    );
    let result = send_tx(&mut svm, &[ix], &[&non_boss]);
    assert!(result.is_err(), "non-boss should not update buffer fees");

    let buffer_state = read_buffer_state(&svm);
    assert_eq!(buffer_state.management_fee_basis_points, 100);
    assert_eq!(buffer_state.performance_fee_basis_points, 1_000);
    assert!(buffer_state.performance_fee_high_watermark_enabled);
}

#[test]
fn test_set_buffer_fee_config_rejects_when_killed() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix = build_set_kill_switch_ix(&boss, true);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let ix =
        build_set_buffer_fee_config_ix(&boss, &state.main_offer, &onyc_mint, 200, 2_000, false);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "kill switch should block fee config updates that can settle accrual"
    );

    let buffer_state = read_buffer_state(&svm);
    assert_eq!(buffer_state.management_fee_basis_points, 100);
    assert_eq!(buffer_state.performance_fee_basis_points, 1_000);
    assert!(buffer_state.performance_fee_high_watermark_enabled);
}

#[test]
fn test_burn_for_nav_increase_uses_circulating_supply_basis() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) = setup_buffer_context(1, 0, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);
    let main_offer = state.main_offer;
    assert_ne!(main_offer, Pubkey::default());

    let boss_onyc_ata = derive_ata(&boss, &onyc_mint, &TOKEN_PROGRAM_ID);
    let offer_vault_onyc_ata = derive_ata(
        &find_offer_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    let ix = build_offer_vault_deposit_ix(&boss, &onyc_mint, 100_000_000, &TOKEN_PROGRAM_ID);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_deposit_reserve_vault_ix(&boss, &onyc_mint, 300_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    assert_eq!(get_token_balance(&svm, &offer_vault_onyc_ata), 100_000_000);
    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        300_000_000
    );
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_000_000_000);

    let ix = build_burn_for_nav_increase_ix(&boss, &main_offer, &onyc_mint, 100_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    assert_eq!(get_token_balance(&svm, &offer_vault_onyc_ata), 100_000_000);
    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        200_000_000
    );
    assert_eq!(get_token_balance(&svm, &boss_onyc_ata), 600_000_000);
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 900_000_000);

    let buffer_state = read_buffer_state(&svm);
    assert_eq!(buffer_state.previous_supply, 900_000_000);

    let circulating_supply =
        get_mint_supply(&svm, &onyc_mint) - get_token_balance(&svm, &offer_vault_onyc_ata);
    assert_eq!(circulating_supply, 800_000_000);
}

#[test]
fn test_burn_for_nav_increase_rejects_when_no_burn_is_needed() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) = setup_buffer_context(1, 0, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;

    let ix = build_deposit_reserve_vault_ix(&boss, &onyc_mint, 100_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);

    let ix = build_burn_for_nav_increase_ix(&boss, &main_offer, &onyc_mint, 0);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "zero asset adjustment should require no burn"
    );

    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        100_000_000
    );
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_000_000_000);
}

#[test]
fn test_set_buffer_gross_yield_settles_pending_accrual_before_rate_change() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(50_000, 0, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);
    let initial_buffer_state = read_buffer_state(&svm);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    assert_eq!(initial_buffer_state.previous_supply, 1_000_000_000);

    advance_slot(&mut svm);
    advance_clock_by(&mut svm, HALF_YEAR_SECONDS);

    let ix = build_set_buffer_gross_yield_ix(&boss, &state.main_offer, &onyc_mint, 100_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let buffer_state_after_update = read_buffer_state(&svm);
    assert_eq!(buffer_state_after_update.gross_yield, 100_000);
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 25_000_000);
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_025_000_000);
    assert_eq!(buffer_state_after_update.previous_supply, 1_025_000_000);

    advance_slot(&mut svm);
    advance_clock_by(&mut svm, HALF_YEAR_SECONDS);
    let ix = build_mint_to_ix_for_offer(&boss, &onyc_mint, 0, &TOKEN_PROGRAM_ID, &state.main_offer);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let buffer_state_after_second_accrual = read_buffer_state(&svm);
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 76_250_000);
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_076_250_000);
    assert_eq!(
        buffer_state_after_second_accrual.previous_supply,
        1_076_250_000
    );
}

#[test]
fn test_buffer_accrual_discounts_mint_by_current_yield_growth() {
    assert_discounted_buffer_accrual(
        150_000,
        50_000,
        HALF_YEAR_SECONDS,
        50_000_000,
        48_780_487,
        1_219_513,
    );
    assert_discounted_buffer_accrual(
        120_000,
        20_000,
        YEAR_SECONDS,
        100_000_000,
        98_039_215,
        1_960_785,
    );
    assert_discounted_buffer_accrual(
        80_000,
        60_000,
        THIRTY_DAYS_SECONDS,
        1_643_835,
        1_635_768,
        8_067,
    );
}

#[test]
fn test_buffer_baseline_accrual_seeds_performance_fee_high_watermark() {
    let (svm, _payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let management_fee_vault_onyc_ata = derive_ata(
        &find_management_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let performance_fee_vault_onyc_ata = derive_ata(
        &find_performance_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    let buffer_state = read_buffer_state(&svm);
    assert_eq!(buffer_state.previous_supply, 1_000_000_000);
    assert_eq!(
        buffer_state.performance_fee_high_watermark,
        NAV_AFTER_ONE_DAY_AT_5_PERCENT_APR
    );
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 0);
    assert_eq!(get_token_balance(&svm, &management_fee_vault_onyc_ata), 0);
    assert_eq!(get_token_balance(&svm, &performance_fee_vault_onyc_ata), 0);
}

#[test]
fn test_set_buffer_fee_config_settles_pending_accrual_before_fee_change() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(100_000, 0, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);
    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let management_fee_vault_onyc_ata = derive_ata(
        &find_management_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let performance_fee_vault_onyc_ata = derive_ata(
        &find_performance_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    advance_slot(&mut svm);
    advance_clock_by(&mut svm, HALF_YEAR_SECONDS);

    let ix =
        build_set_buffer_fee_config_ix(&boss, &state.main_offer, &onyc_mint, 100, 1_000, false);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let buffer_state_after_update = read_buffer_state(&svm);
    assert_eq!(buffer_state_after_update.management_fee_basis_points, 100);
    assert_eq!(
        buffer_state_after_update.performance_fee_basis_points,
        1_000
    );
    assert!(!buffer_state_after_update.performance_fee_high_watermark_enabled);
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 50_000_000);
    assert_eq!(get_token_balance(&svm, &management_fee_vault_onyc_ata), 0);
    assert_eq!(get_token_balance(&svm, &performance_fee_vault_onyc_ata), 0);
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_050_000_000);
    assert_eq!(buffer_state_after_update.previous_supply, 1_050_000_000);

    advance_slot(&mut svm);
    advance_clock_by(&mut svm, HALF_YEAR_SECONDS);
    let ix = build_mint_to_ix_for_offer(&boss, &onyc_mint, 0, &TOKEN_PROGRAM_ID, &state.main_offer);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let buffer_state_after_second_accrual = read_buffer_state(&svm);
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 92_525_000);
    assert_eq!(
        get_token_balance(&svm, &management_fee_vault_onyc_ata),
        5_250_000
    );
    assert_eq!(
        get_token_balance(&svm, &performance_fee_vault_onyc_ata),
        4_725_000
    );
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_102_500_000);
    assert_eq!(
        buffer_state_after_second_accrual.previous_supply,
        1_102_500_000
    );
}

#[test]
fn test_set_buffer_fee_config_rejects_fee_above_max() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 0, 0);
    let boss = payer.pubkey();
    let state = read_state(&svm);

    let ix = build_set_buffer_fee_config_ix(&boss, &state.main_offer, &onyc_mint, 10_001, 0, true);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(result.is_err(), "management fee above max bps should fail");

    let ix = build_set_buffer_fee_config_ix(&boss, &state.main_offer, &onyc_mint, 0, 10_001, true);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(result.is_err(), "performance fee above max bps should fail");
}

#[test]
fn test_accrue_buffer_splits_gross_mint_across_reserve_and_fee_vaults() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);

    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let management_fee_vault_onyc_ata = derive_ata(
        &find_management_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let performance_fee_vault_onyc_ata = derive_ata(
        &find_performance_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let buffer_state = read_buffer_state(&svm);

    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 77_142_858);
    assert_eq!(
        get_token_balance(&svm, &management_fee_vault_onyc_ata),
        9_523_809
    );
    assert_eq!(
        get_token_balance(&svm, &performance_fee_vault_onyc_ata),
        8_571_428
    );
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_095_238_095);
    assert_eq!(buffer_state.previous_supply, 1_095_238_095);
    assert_eq!(
        buffer_state.performance_fee_high_watermark,
        NAV_AFTER_ONE_YEAR_AT_5_PERCENT_APR
    );
}

#[test]
fn test_accrue_buffer_respects_max_mint_amount_for_total_accrual() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let boss = payer.pubkey();
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);

    let ix = build_configure_max_mint_amount_ix(&boss, 80_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    advance_slot(&mut svm);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);

    let main_offer = read_state(&svm).main_offer;
    let ix = build_mint_to_ix_for_offer(&boss, &onyc_mint, 0, &TOKEN_PROGRAM_ID, &main_offer);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(
        result.is_err(),
        "buffer accrual should enforce max_mint_amount against the total gross mint"
    );
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_000_000_000);
}

#[test]
fn test_accrue_buffer_mints_nothing_when_spread_is_zero() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(50_000, 50_000, 0, 0);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);

    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let buffer_state = read_buffer_state(&svm);

    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 0);
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_000_000_000);
    assert_eq!(buffer_state.previous_supply, 1_000_000_000);
    assert_eq!(
        buffer_state.performance_fee_high_watermark,
        NAV_AFTER_ONE_YEAR_AT_5_PERCENT_APR
    );
}

#[test]
fn test_withdraw_management_and_performance_fees_transfers_out_of_fee_vaults() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(150_000, 50_000, 100, 1_000);
    let boss = payer.pubkey();
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);

    let boss_onyc_ata = derive_ata(&boss, &onyc_mint, &TOKEN_PROGRAM_ID);
    let management_fee_vault_onyc_ata = derive_ata(
        &find_management_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let performance_fee_vault_onyc_ata = derive_ata(
        &find_performance_fee_vault_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );

    let ix = build_set_configurable_vault_destination_ix(
        &boss,
        &find_management_fee_vault_pda().0,
        onreapp::state::ConfigurableVaultKind::ManagementFee.as_u8(),
        &boss,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();
    let ix = build_set_configurable_vault_destination_ix(
        &boss,
        &find_performance_fee_vault_pda().0,
        onreapp::state::ConfigurableVaultKind::PerformanceFee.as_u8(),
        &boss,
    );
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let withdraw_management_ix = build_withdraw_configurable_vault_ix(
        &boss,
        &find_management_fee_vault_pda().0,
        &boss,
        &onyc_mint,
        onreapp::state::ConfigurableVaultKind::ManagementFee.as_u8(),
        9_523_809,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[withdraw_management_ix], &[&payer]).unwrap();

    let withdraw_performance_ix = build_withdraw_configurable_vault_ix(
        &boss,
        &find_performance_fee_vault_pda().0,
        &boss,
        &onyc_mint,
        onreapp::state::ConfigurableVaultKind::PerformanceFee.as_u8(),
        8_571_428,
        &TOKEN_PROGRAM_ID,
    );
    send_tx(&mut svm, &[withdraw_performance_ix], &[&payer]).unwrap();

    assert_eq!(get_token_balance(&svm, &management_fee_vault_onyc_ata), 0);
    assert_eq!(get_token_balance(&svm, &performance_fee_vault_onyc_ata), 0);
    assert_eq!(get_token_balance(&svm, &boss_onyc_ata), 1_018_095_237);
}

#[test]
fn test_burn_for_nav_increase_works_and_non_boss_fails() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(100_000, 0, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;

    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);

    let ix = build_burn_for_nav_increase_ix(&boss, &main_offer, &onyc_mint, 50_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    assert_eq!(get_token_balance(&svm, &reserve_vault_onyc_ata), 50_000_000);
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_050_000_000);
    assert_eq!(read_buffer_state(&svm).previous_supply, 1_050_000_000);

    let non_boss = Keypair::new();
    svm.airdrop(&non_boss.pubkey(), INITIAL_LAMPORTS).unwrap();
    let ix =
        build_burn_for_nav_increase_ix(&non_boss.pubkey(), &main_offer, &onyc_mint, 10_000_000);
    let result = send_tx(&mut svm, &[ix], &[&non_boss]);
    assert!(result.is_err(), "non-boss burn should fail");
}

#[test]
fn test_burn_for_nav_increase_settles_pending_accrual_before_burning() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(100_000, 0, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;

    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);
    trigger_buffer_accrual(&mut svm, &payer, &onyc_mint);
    advance_clock_by(&mut svm, ONE_YEAR_SECONDS);

    let ix = build_burn_for_nav_increase_ix(&boss, &main_offer, &onyc_mint, 50_000_000);
    send_tx(&mut svm, &[ix], &[&payer]).unwrap();

    let reserve_vault_onyc_ata = derive_ata(
        &find_reserve_vault_authority_pda().0,
        &onyc_mint,
        &TOKEN_PROGRAM_ID,
    );
    let buffer_state = read_buffer_state(&svm);

    assert_eq!(
        get_token_balance(&svm, &reserve_vault_onyc_ata),
        160_000_000
    );
    assert_eq!(get_mint_supply(&svm, &onyc_mint), 1_160_000_000);
    assert_eq!(buffer_state.previous_supply, 1_160_000_000);
}

#[test]
fn test_burn_for_nav_increase_rejects_invalid_parameters() {
    let (mut svm, payer, _token_in_mint, onyc_mint, _caller) =
        setup_buffer_context(100_000, 0, 0, 0);
    let boss = payer.pubkey();
    let main_offer = read_state(&svm).main_offer;

    advance_slot(&mut svm);

    let ix = build_burn_for_nav_increase_ix(&boss, &main_offer, &onyc_mint, 200_000_000);
    let result = send_tx(&mut svm, &[ix], &[&payer]);
    assert!(result.is_err(), "invalid burn parameters should fail");
}

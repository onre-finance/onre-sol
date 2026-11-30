use crate::constants::{seeds, MAX_BASIS_POINTS};
use crate::instructions::market_info::read_market_stats_account;
use crate::instructions::redemption::load_optional_checked_redemption_offer;
use anchor_lang::prelude::*;

use super::config::PropAmmPairState;
use crate::utils::pricing::pricing_error;
use onre_pricing::{hard_wall, sell, DampeningState};

pub(crate) struct RedemptionOfferConfig {
    pub fee_basis_points_prop_amm_sell: u16,
    pub vault_target_bps: u16,
}

pub(crate) struct SellQuoteLiquidityContext {
    pub fee_basis_points_prop_amm_sell: u16,
    pub actual_liquidity: u64,
    pub hard_wall_reserve: u64,
}

pub(crate) fn redemption_offer_config(
    program_id: &Pubkey,
    redemption_offer_account: &UncheckedAccount,
    offer_key: Pubkey,
    token_in_mint: Pubkey,
    token_out_mint: Pubkey,
) -> Result<RedemptionOfferConfig> {
    let Some(redemption_offer) = load_optional_checked_redemption_offer(
        program_id,
        redemption_offer_account,
        offer_key,
        token_in_mint,
        token_out_mint,
    )?
    else {
        return Ok(RedemptionOfferConfig {
            fee_basis_points_prop_amm_sell: 0,
            vault_target_bps: 0,
        });
    };
    redemption_offer.require_enabled()?;

    Ok(RedemptionOfferConfig {
        fee_basis_points_prop_amm_sell: redemption_offer.fee_basis_points_prop_amm_sell,
        vault_target_bps: redemption_offer.vault_target_bps,
    })
}

pub(crate) fn sell_quote_liquidity_context(
    program_id: &Pubkey,
    redemption_offer_account: &UncheckedAccount,
    offer_key: Pubkey,
    token_in_mint: Pubkey,
    token_out_mint: Pubkey,
    market_stats_account: &UncheckedAccount,
    actual_liquidity: u64,
    token_out_decimals: u8,
    onyc_decimals: u8,
) -> Result<SellQuoteLiquidityContext> {
    let redemption_config = redemption_offer_config(
        program_id,
        redemption_offer_account,
        offer_key,
        token_in_mint,
        token_out_mint,
    )?;
    let hard_wall_reserve = resolve_hard_wall_reserve(
        market_stats_account,
        actual_liquidity,
        redemption_config.vault_target_bps,
        token_out_decimals,
        onyc_decimals,
    )?;
    Ok(SellQuoteLiquidityContext {
        fee_basis_points_prop_amm_sell: redemption_config.fee_basis_points_prop_amm_sell,
        actual_liquidity,
        hard_wall_reserve,
    })
}

pub(crate) fn validate_market_stats_pda(
    program_id: &Pubkey,
    market_stats_account: &UncheckedAccount,
) -> Result<()> {
    let (market_stats_pda, _) = Pubkey::find_program_address(&[seeds::MARKET_STATS], program_id);
    require_keys_eq!(
        market_stats_pda,
        market_stats_account.key(),
        crate::OnreError::InvalidMarketStatsPda
    );
    Ok(())
}

pub(crate) fn resolve_hard_wall_reserve(
    market_stats_account: &UncheckedAccount,
    actual_liquidity: u64,
    vault_target_bps: u16,
    token_out_decimals: u8,
    onyc_decimals: u8,
) -> Result<u64> {
    if vault_target_bps == 0 {
        return Ok(actual_liquidity);
    }

    // The sell curve cannot use liquidity that is not actually in the redemption
    // vault. If operators configure a target below the vault's current balance,
    // surplus balance is ignored for pricing by taking min(actual, TVL target).
    let market_stats = read_market_stats_account(&market_stats_account.to_account_info())?;
    let target_reserve = hard_wall_reserve_from_tvl(
        market_stats.tvl,
        vault_target_bps,
        token_out_decimals,
        onyc_decimals,
    )?;
    Ok(actual_liquidity.min(target_reserve))
}

pub(crate) fn apply_hard_wall_liquidity_factor(
    token_out_amount: u64,
    actual_liquidity: u64,
    hard_wall_reserve: u64,
    prop_amm_pair_state: &PropAmmPairState,
) -> Result<u64> {
    let now = Clock::get()?.unix_timestamp;
    apply_hard_wall_liquidity_factor_at_time(
        token_out_amount,
        actual_liquidity,
        hard_wall_reserve,
        prop_amm_pair_state,
        now,
    )
}

/// Final sell output, computed by `onre-pricing`:
///   effective_liquidity = min(dynamic_wall(actual, sell_pressure), hard_wall_reserve)
///   utilization = token_out_amount / effective_liquidity
///   base_haircut = peg_haircut * utilization^curve_exponent
///   cadence_target = cadence_wave(utilization, prior_sell_count)
///   haircut = max(base_haircut, cadence_target)
///   output = token_out_amount * max(0, 1 - haircut)
///
/// `actual_liquidity` is the solvency bound. `hard_wall_reserve` is either the
/// same actual balance or min(actual balance, TVL target), depending on
/// redemption-offer configuration.
pub fn apply_hard_wall_liquidity_factor_at_time(
    token_out_amount: u64,
    actual_liquidity: u64,
    hard_wall_reserve: u64,
    prop_amm_pair_state: &PropAmmPairState,
    now: i64,
) -> Result<u64> {
    require!(actual_liquidity > 0, crate::OnreError::InsufficientBalance);
    require!(hard_wall_reserve > 0, crate::OnreError::InsufficientBalance);
    require!(
        token_out_amount <= actual_liquidity,
        crate::OnreError::InsufficientBalance
    );
    let (dampening, time) = dampening_state(prop_amm_pair_state, now)?;
    sell::apply_hard_wall_liquidity_factor_at_time(
        token_out_amount,
        actual_liquidity,
        hard_wall_reserve,
        &dampening,
        time,
    )
    .map_err(|error| pricing_error(error, crate::OnreError::MathOverflow))
}

/// The pair's curve settings and volume tracker as `onre-pricing` reads them, with
/// `now`. A stored start after `now` (or zero) means no epoch has started.
fn dampening_state(
    prop_amm_pair_state: &PropAmmPairState,
    now: i64,
) -> Result<(DampeningState, u64)> {
    let epoch_duration = prop_amm_pair_state.epoch_duration_seconds;
    require!(epoch_duration > 0, crate::OnreError::InvalidAmount);
    require!(now >= 0, crate::OnreError::InvalidTimestamp);
    Ok((
        DampeningState {
            max_haircut_bps: prop_amm_pair_state.curve_peg_haircut_bps,
            exponent_scaled: prop_amm_pair_state.curve_exponent_scaled,
            cadence_threshold: prop_amm_pair_state.cadence_threshold,
            cadence_wave_scaled: prop_amm_pair_state.cadence_wave_scaled,
            wall_sensitivity_scaled: prop_amm_pair_state.wall_sensitivity_scaled,
            // A negative start cannot be stored by this program; as "not started".
            epoch_start: u64::try_from(prop_amm_pair_state.epoch_start).unwrap_or(0),
            epoch_duration_seconds: epoch_duration as u64,
            sell_volume: prop_amm_pair_state.curr_sell_value_stable,
            buy_volume: prop_amm_pair_state.curr_buy_value_stable,
            sell_trade_count: prop_amm_pair_state.curr_sell_trade_count,
            prev_net_sell_volume: prop_amm_pair_state.prev_net_sell_value_stable,
        },
        now as u64,
    ))
}

/// Legacy epochs are anchored to trades, as on the deployed program: the first trade
/// after the stored epoch ended restarts it at its own timestamp, carrying the net
/// sell pressure forward once, or clearing it after two or more epochs. The modular
/// Prop AMM uses the fixed boundaries of `epoch` instead.
pub fn roll_prop_amm_volume_tracker(
    prop_amm_pair_state: &mut PropAmmPairState,
    now: i64,
) -> Result<()> {
    let epoch_duration = prop_amm_pair_state.epoch_duration_seconds;
    require!(epoch_duration > 0, crate::OnreError::InvalidAmount);

    if prop_amm_pair_state.epoch_start == 0 || now < prop_amm_pair_state.epoch_start {
        prop_amm_pair_state.epoch_start = now;
        prop_amm_pair_state.prev_net_sell_value_stable = 0;
        prop_amm_pair_state.curr_sell_value_stable = 0;
        prop_amm_pair_state.curr_buy_value_stable = 0;
        prop_amm_pair_state.curr_sell_trade_count = 0;
        return Ok(());
    }

    let elapsed = now
        .checked_sub(prop_amm_pair_state.epoch_start)
        .ok_or(crate::OnreError::ArithmeticUnderflow)?;
    if elapsed >= epoch_duration.saturating_mul(2) {
        prop_amm_pair_state.prev_net_sell_value_stable = 0;
        prop_amm_pair_state.curr_sell_value_stable = 0;
        prop_amm_pair_state.curr_buy_value_stable = 0;
        prop_amm_pair_state.curr_sell_trade_count = 0;
        prop_amm_pair_state.epoch_start = now;
    } else if elapsed >= epoch_duration {
        prop_amm_pair_state.prev_net_sell_value_stable = prop_amm_pair_state
            .curr_sell_value_stable
            .saturating_sub(prop_amm_pair_state.curr_buy_value_stable);
        prop_amm_pair_state.curr_sell_value_stable = 0;
        prop_amm_pair_state.curr_buy_value_stable = 0;
        prop_amm_pair_state.curr_sell_trade_count = 0;
        prop_amm_pair_state.epoch_start = now;
    }

    Ok(())
}

pub fn record_prop_amm_sell(
    prop_amm_pair_state: &mut PropAmmPairState,
    sell_value_stable: u64,
    now: i64,
) -> Result<()> {
    roll_prop_amm_volume_tracker(prop_amm_pair_state, now)?;
    prop_amm_pair_state.curr_sell_value_stable = prop_amm_pair_state
        .curr_sell_value_stable
        .checked_add(sell_value_stable)
        .ok_or(crate::OnreError::MathOverflow)?;
    prop_amm_pair_state.curr_sell_trade_count = prop_amm_pair_state
        .curr_sell_trade_count
        .checked_add(1)
        .ok_or(crate::OnreError::MathOverflow)?;
    Ok(())
}

pub fn record_prop_amm_buy(
    prop_amm_pair_state: &mut PropAmmPairState,
    buy_value_stable: u64,
    now: i64,
) -> Result<()> {
    roll_prop_amm_volume_tracker(prop_amm_pair_state, now)?;
    prop_amm_pair_state.curr_buy_value_stable = prop_amm_pair_state
        .curr_buy_value_stable
        .checked_add(buy_value_stable)
        .ok_or(crate::OnreError::MathOverflow)?;
    Ok(())
}

pub fn preview_effective_sell_volume(
    prop_amm_pair_state: &PropAmmPairState,
    current_sell_value_stable: u64,
    now: i64,
) -> Result<u64> {
    let (dampening, time) = dampening_state(prop_amm_pair_state, now)?;
    sell::preview_effective_sell_volume(&dampening, current_sell_value_stable, time)
        .map_err(|error| pricing_error(error, crate::OnreError::MathOverflow))
}

/// W = L / (1 + sensitivity * V / L), computed by `onre-pricing`.
///
/// `L` is the current redemption-vault balance and `V` is decayed sell
/// pressure plus this order's raw sell value. Larger sell pressure lowers W,
/// making the same raw sell amount consume more of the wall.
pub fn dynamic_wall_position(
    actual_liquidity: u64,
    effective_sell_volume: u64,
    wall_sensitivity_scaled: u32,
) -> Result<u64> {
    hard_wall::wall_position(
        actual_liquidity,
        effective_sell_volume as u128,
        wall_sensitivity_scaled,
    )
    .map_err(|error| pricing_error(error, crate::OnreError::MathOverflow))
}

pub fn dynamic_wall_liquidity(
    current_sell_value_stable: u64,
    actual_liquidity: u64,
    hard_wall_reserve: u64,
    prop_amm_pair_state: &PropAmmPairState,
) -> Result<u64> {
    let now = Clock::get()?.unix_timestamp;
    dynamic_wall_liquidity_at_time(
        current_sell_value_stable,
        actual_liquidity,
        hard_wall_reserve,
        prop_amm_pair_state,
        now,
    )
}

pub fn dynamic_wall_liquidity_at_time(
    current_sell_value_stable: u64,
    actual_liquidity: u64,
    hard_wall_reserve: u64,
    prop_amm_pair_state: &PropAmmPairState,
    now: i64,
) -> Result<u64> {
    if prop_amm_pair_state.wall_sensitivity_scaled == 0 {
        return Ok(actual_liquidity.min(hard_wall_reserve));
    }

    let effective_sell_volume =
        preview_effective_sell_volume(prop_amm_pair_state, current_sell_value_stable, now)?;
    if effective_sell_volume == 0 {
        require!(actual_liquidity > 0, crate::OnreError::InsufficientBalance);
        return Ok(actual_liquidity.min(hard_wall_reserve));
    }

    let wall_position = dynamic_wall_position(
        actual_liquidity,
        effective_sell_volume,
        prop_amm_pair_state.wall_sensitivity_scaled,
    )?;
    Ok(wall_position.min(hard_wall_reserve))
}

pub fn apply_hard_wall_reserve_curve_with_params(
    token_out_amount: u64,
    actual_liquidity: u64,
    hard_wall_reserve: u64,
    curve_peg_haircut_bps: u16,
    curve_exponent_scaled: u32,
) -> Result<u64> {
    let prop_amm_pair_state = PropAmmPairState {
        curve_peg_haircut_bps,
        curve_exponent_scaled,
        cadence_threshold: super::config::DEFAULT_CADENCE_THRESHOLD,
        cadence_wave_scaled: 0,
        epoch_duration_seconds: super::config::DEFAULT_EPOCH_DURATION_SECONDS,
        wall_sensitivity_scaled: 0,
        curr_sell_value_stable: 0,
        curr_buy_value_stable: 0,
        prev_net_sell_value_stable: 0,
        curr_sell_trade_count: 0,
        epoch_start: Clock::get().map(|clock| clock.unix_timestamp).unwrap_or(0),
        bump: 0,
        ..Default::default()
    };
    apply_hard_wall_liquidity_factor_at_time(
        token_out_amount,
        actual_liquidity,
        hard_wall_reserve,
        &prop_amm_pair_state,
        prop_amm_pair_state.epoch_start,
    )
}

pub fn hard_wall_reserve_from_tvl(
    tvl: u64,
    vault_target_bps: u16,
    token_out_decimals: u8,
    onyc_decimals: u8,
) -> Result<u64> {
    let target_in_onyc_decimals = (tvl as u128)
        .checked_mul(vault_target_bps as u128)
        .ok_or(crate::OnreError::MathOverflow)?
        .checked_div(MAX_BASIS_POINTS as u128)
        .ok_or(crate::OnreError::DivByZero)?;
    let token_out_scale = 10_u128
        .checked_pow(token_out_decimals as u32)
        .ok_or(crate::OnreError::MathOverflow)?;
    let onyc_scale = 10_u128
        .checked_pow(onyc_decimals as u32)
        .ok_or(crate::OnreError::MathOverflow)?;
    let target = target_in_onyc_decimals
        .checked_mul(token_out_scale)
        .ok_or(crate::OnreError::MathOverflow)?
        .checked_div(onyc_scale)
        .ok_or(crate::OnreError::DivByZero)?;
    require!(target > 0, crate::OnreError::InsufficientBalance);
    require!(target <= u64::MAX as u128, crate::OnreError::MathOverflow);
    Ok(target as u64)
}

/// Cadence-wave amplitude for a quote at `now`, computed by `onre-pricing`: the
/// configured wave ramped by the stored epoch's sell count, zero outside that epoch.
pub fn cadence_wave_y_for_quote_scaled(
    prop_amm_pair_state: &PropAmmPairState,
    now: i64,
) -> Result<u128> {
    let (dampening, time) = dampening_state(prop_amm_pair_state, now)?;
    sell::cadence_wave_y_scaled(&dampening, time)
        .map_err(|error| pricing_error(error, crate::OnreError::MathOverflow))
}

/// Cadence-wave target haircut for utilization `u`, computed by `onre-pricing`.
pub fn cadence_wave_target_haircut_scaled(u: u128, wave_y_scaled: u128) -> Result<u128> {
    hard_wall::cadence_haircut_scaled(u, wave_y_scaled)
        .map_err(|error| pricing_error(error, crate::OnreError::MathOverflow))
}

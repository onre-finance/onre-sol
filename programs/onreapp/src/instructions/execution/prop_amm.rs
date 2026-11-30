//! Symmetric modular Prop AMM pricing/accounting. Volume epochs use the shared
//! fixed-boundary rules in `prop_amm::epoch`, like the legacy tracker.
use crate::{
    instructions::prop_amm::{epoch::Epoch, HARD_WALL_SCALE},
    model::{OfferDirection, PropAmmState},
    utils::pricing::pricing_error,
    OnreError,
};
use anchor_lang::prelude::*;
use onre_pricing::hard_wall;

const CADENCE_SCALE: u128 = 10_000;

fn epoch(state: &PropAmmState, now: i64) -> Result<Epoch> {
    Epoch::at(state.epoch_start, state.config.epoch_duration_seconds, now)
}

fn net_volume(state: &PropAmmState, direction: OfferDirection) -> u128 {
    match direction {
        OfferDirection::AssetToManaged => state
            .current_buy_value_stable
            .saturating_sub(state.current_sell_value_stable),
        OfferDirection::ManagedToAsset => state
            .current_sell_value_stable
            .saturating_sub(state.current_buy_value_stable),
    }
}

/// Pure directional preview including this trade's asset value, without mutation.
fn effective_volume(
    state: &PropAmmState,
    direction: OfferDirection,
    raw: u64,
    now: i64,
) -> Result<u128> {
    let previous_net = match direction {
        OfferDirection::AssetToManaged => state.previous_net_buy_value_stable,
        OfferDirection::ManagedToAsset => state.previous_net_sell_value_stable,
    };
    // `Epoch::at` validates the duration and timestamps.
    epoch(state, now)?;
    hard_wall::effective_volume(
        state.epoch_start as u64,
        state.config.epoch_duration_seconds,
        now as u64,
        previous_net,
        net_volume(state, direction),
        raw as u128,
    )
    .map_err(overflow)
}

fn overflow(error: onre_pricing::PricingError) -> Error {
    pricing_error(error, OnreError::MathOverflow)
}

/// Apply the same asset-denominated curve to either direction's NAV output.
pub(super) fn quote(
    state: &PropAmmState,
    direction: OfferDirection,
    asset_value: u64,
    raw_output: u64,
    actual: u64,
    hard_wall: u64,
    now: i64,
) -> Result<u64> {
    require!(
        actual > 0 && hard_wall > 0 && asset_value <= actual,
        OnreError::InsufficientBalance
    );
    let volume = effective_volume(state, direction, asset_value, now)?;
    let wall = hard_wall::wall_position(actual, volume, state.config.wall_sensitivity_scaled)
        .map_err(overflow)?
        .min(hard_wall);
    let utilization = asset_value as u128 * HARD_WALL_SCALE / wall as u128;
    let base = hard_wall::curve_haircut_scaled(
        utilization,
        state.config.curve_peg_haircut_bps,
        state.config.curve_exponent_scaled,
    )
    .map_err(overflow)?;
    let mut wave = 0;
    if epoch(state, now)?.is_current() {
        require!(state.config.cadence_threshold > 0, OnreError::InvalidAmount);
        let count = match direction {
            OfferDirection::AssetToManaged => state.current_buy_trade_count,
            OfferDirection::ManagedToAsset => state.current_sell_trade_count,
        };
        let ramp = (count as u128 * CADENCE_SCALE / state.config.cadence_threshold as u128)
            .min(CADENCE_SCALE);
        wave = state.config.cadence_wave_scaled as u128 * ramp / CADENCE_SCALE;
    }
    let cadence = hard_wall::cadence_haircut_scaled(utilization, wave).map_err(overflow)?;
    let factor = HARD_WALL_SCALE.saturating_sub(base.max(cadence));
    let out = (raw_output as u128 * factor / HARD_WALL_SCALE) as u64;
    require!(out > 0, OnreError::InvalidAmount);
    Ok(out)
}

/// Record successful net asset input or raw NAV sell value and directional cadence.
pub(super) fn record(
    state: &mut PropAmmState,
    direction: OfferDirection,
    value: u64,
    now: i64,
) -> Result<()> {
    roll(state, now)?;
    match direction {
        OfferDirection::AssetToManaged => {
            state.current_buy_value_stable = state
                .current_buy_value_stable
                .checked_add(value as u128)
                .ok_or(OnreError::MathOverflow)?;
            state.current_buy_trade_count = state
                .current_buy_trade_count
                .checked_add(1)
                .ok_or(OnreError::MathOverflow)?;
        }
        OfferDirection::ManagedToAsset => {
            state.current_sell_value_stable = state
                .current_sell_value_stable
                .checked_add(value as u128)
                .ok_or(OnreError::MathOverflow)?;
            state.current_sell_trade_count = state
                .current_sell_trade_count
                .checked_add(1)
                .ok_or(OnreError::MathOverflow)?;
        }
    }
    Ok(())
}

fn roll(state: &mut PropAmmState, now: i64) -> Result<()> {
    let Some(rollover) = epoch(state, now)?.rollover(state.config.epoch_duration_seconds, now)
    else {
        return Ok(());
    };
    (
        state.previous_net_buy_value_stable,
        state.previous_net_sell_value_stable,
    ) = if rollover.carry_current_net {
        (
            net_volume(state, OfferDirection::AssetToManaged),
            net_volume(state, OfferDirection::ManagedToAsset),
        )
    } else {
        (0, 0)
    };
    state.current_sell_value_stable = 0;
    state.current_buy_value_stable = 0;
    state.current_sell_trade_count = 0;
    state.current_buy_trade_count = 0;
    state.epoch_start = rollover.start;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PropAmmConfig;

    fn state() -> PropAmmState {
        PropAmmState {
            quoter: Pubkey::default(),
            asset_mint: Pubkey::default(),
            managed_mint: Pubkey::default(),
            config: PropAmmConfig {
                epoch_duration_seconds: 100,
                curve_exponent_scaled: 20_000,
                cadence_threshold: 2,
                cadence_wave_scaled: 10_000,
                wall_sensitivity_scaled: 20_000,
                curve_peg_haircut_bps: 700,
            },
            current_sell_value_stable: 100,
            current_buy_value_stable: 0,
            previous_net_sell_value_stable: 20,
            previous_net_buy_value_stable: 0,
            current_buy_trade_count: 0,
            epoch_start: 100,
            current_sell_trade_count: 2,
            bump: 0,
            reserved: [0; 128],
        }
    }

    fn quote_sell(s: &PropAmmState, raw: u64, actual: u64, cap: u64, now: i64) -> Result<u64> {
        quote(
            s,
            OfferDirection::ManagedToAsset,
            raw,
            raw,
            actual,
            cap,
            now,
        )
    }

    #[test]
    fn both_directions_have_identical_factors_and_epoch_behavior() {
        let mut sell = state();
        let mut buy = state();
        buy.current_buy_value_stable = sell.current_sell_value_stable;
        buy.current_sell_value_stable = sell.current_buy_value_stable;
        buy.previous_net_buy_value_stable = sell.previous_net_sell_value_stable;
        buy.previous_net_sell_value_stable = 0;
        buy.current_buy_trade_count = sell.current_sell_trade_count;
        buy.current_sell_trade_count = 0;
        for now in [100, 199, 200, 250, 299, 300, 450] {
            assert_eq!(
                effective_volume(&sell, OfferDirection::ManagedToAsset, 50, now).unwrap(),
                effective_volume(&buy, OfferDirection::AssetToManaged, 50, now).unwrap()
            );
            assert_eq!(
                quote_sell(&sell, 50, 1000, 1000, now).unwrap(),
                quote(
                    &buy,
                    OfferDirection::AssetToManaged,
                    50,
                    50,
                    1000,
                    1000,
                    now
                )
                .unwrap()
            );
        }
        record(&mut sell, OfferDirection::AssetToManaged, 1000, 200).unwrap();
        record(&mut buy, OfferDirection::ManagedToAsset, 1000, 200).unwrap();
        assert_eq!(
            sell.previous_net_sell_value_stable,
            buy.previous_net_buy_value_stable
        );
        assert_eq!(sell.current_buy_trade_count, buy.current_sell_trade_count);
        assert_eq!(
            quote_sell(&sell, 50, 1000, 1000, 200).unwrap(),
            quote(
                &buy,
                OfferDirection::AssetToManaged,
                50,
                50,
                1000,
                1000,
                200
            )
            .unwrap()
        );
        buy.current_buy_trade_count = u32::MAX;
        assert!(record(&mut buy, OfferDirection::AssetToManaged, 1, 200).is_err());
    }

    #[test]
    fn scheduled_boundary_preview_and_recording_agree() {
        for (now, expected) in [
            (199, 110),
            (200, 110),
            (250, 60),
            (299, 11),
            (300, 10),
            (450, 10),
        ] {
            let mut s = state();
            assert_eq!(
                effective_volume(&s, OfferDirection::ManagedToAsset, 10, now).unwrap(),
                expected
            );
            record(&mut s, OfferDirection::AssetToManaged, 0, now).unwrap();
            assert_eq!(
                effective_volume(&s, OfferDirection::ManagedToAsset, 10, now).unwrap(),
                expected
            );
            if now >= 200 {
                assert_eq!(s.epoch_start, now - now % 100);
                assert_eq!(s.current_sell_trade_count, 0);
            }
        }
    }

    #[test]
    fn buy_relief_preserves_cadence_and_cannot_erase_this_sell() {
        let mut s = state();
        let before = effective_volume(&s, OfferDirection::ManagedToAsset, 50, 100).unwrap();
        record(&mut s, OfferDirection::AssetToManaged, 1000, 100).unwrap();
        assert_eq!(s.current_sell_trade_count, 2);
        assert_eq!(
            effective_volume(&s, OfferDirection::ManagedToAsset, 50, 100).unwrap(),
            70
        );
        assert!(effective_volume(&s, OfferDirection::ManagedToAsset, 50, 100).unwrap() < before);
        assert!(quote_sell(&s, 1_000_001, 1_000_000, 1_000_000, 100).is_err());
        assert!(quote_sell(&s, 1, 0, 0, 100).is_err());
    }

    #[test]
    fn curve_matches_reference_golden_vectors() {
        // EVM: test_PropAmmMathMatchesSolanaCurveAndCadenceVectors.
        for (raw, exponent, expected) in [
            (100_000, 25_000, 99_999),
            (5_000_000, 25_000, 4_938_128),
            (5_000_000, 10_000, 4_825_000),
            (5_000_000, 20_000, 4_912_500),
        ] {
            let mut s = state();
            s.current_sell_value_stable = 0;
            s.previous_net_sell_value_stable = 0;
            s.current_sell_trade_count = 0;
            s.config.cadence_wave_scaled = 0;
            s.config.wall_sensitivity_scaled = 1;
            s.config.curve_exponent_scaled = exponent;
            assert_eq!(
                quote_sell(&s, raw, 10_000_000, 10_000_000, 100).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn relief_improves_sell_quote_and_cadence_resets_at_scheduled_boundary() {
        let mut s = state();
        s.current_sell_value_stable = 1_000_000;
        s.previous_net_sell_value_stable = 0;
        s.config.cadence_wave_scaled = 0;
        let before = quote_sell(&s, 100_000, 1_000_000, 1_000_000, 100).unwrap();
        record(&mut s, OfferDirection::AssetToManaged, 1_000_000, 100).unwrap();
        assert!(quote_sell(&s, 100_000, 1_000_000, 1_000_000, 100).unwrap() > before);
        s.current_sell_value_stable = 0;
        s.current_buy_value_stable = 0;
        s.config.cadence_wave_scaled = 50_000;
        let before = quote_sell(&s, 100_000, 1_000_000, 1_000_000, 199).unwrap();
        let after = quote_sell(&s, 100_000, 1_000_000, 1_000_000, 200).unwrap();
        assert!(after > before);
        record(&mut s, OfferDirection::AssetToManaged, 0, 200).unwrap();
        assert_eq!(
            quote_sell(&s, 100_000, 1_000_000, 1_000_000, 200).unwrap(),
            after
        );
    }

    #[test]
    fn counters_widen_beyond_single_transfers_and_overflow_fails() {
        let mut s = state();
        s.current_buy_value_stable = u64::MAX as u128;
        record(&mut s, OfferDirection::AssetToManaged, 1, 100).unwrap();
        assert_eq!(s.current_buy_value_stable, u64::MAX as u128 + 1);
        s.current_buy_value_stable = u128::MAX;
        assert!(record(&mut s, OfferDirection::AssetToManaged, 1, 100).is_err());
        s.previous_net_sell_value_stable = u128::MAX;
        s.current_sell_value_stable = 0;
        assert_eq!(
            effective_volume(&s, OfferDirection::ManagedToAsset, 0, 100).unwrap(),
            u128::MAX
        );
    }
}

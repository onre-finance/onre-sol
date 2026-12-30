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
    let mut shift = 0;
    if epoch(state, now)?.is_current() {
        require!(state.config.cadence_threshold > 0, OnreError::InvalidAmount);
        let count = match direction {
            OfferDirection::AssetToManaged => state.current_buy_trade_count,
            OfferDirection::ManagedToAsset => state.current_sell_trade_count,
        };
        let ramp = (count as u128 * CADENCE_SCALE / state.config.cadence_threshold as u128)
            .min(CADENCE_SCALE);
        wave = state.config.cadence_wave_scaled as u128 * ramp / CADENCE_SCALE;
        shift = hard_wall::cadence_start_shift_scaled(
            state.cadence_u0_max_scaled,
            count,
            state.config.cadence_threshold,
        )
        .map_err(overflow)?;
    }
    // A zero shift is exactly the unshifted `cadence_haircut_scaled`.
    let cadence =
        hard_wall::cadence_haircut_shifted_scaled(utilization, wave, shift).map_err(overflow)?;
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
    use crate::{
        instructions::{
            configuration::set_prop_amm_cadence_u0_max::validate_cadence_start_shift,
            prop_amm::{CADENCE_WAVE_STEP, MAX_CADENCE_WAVE_SCALED},
        },
        model::PropAmmConfig,
    };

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
            cadence_u0_max_scaled: 0,
            reserved: [0; 124],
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

    /// `quote` as it was before the cadence start shift (ONR-65).
    fn unshifted_quote(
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

    /// A result's output or its Anchor error code.
    fn code<T>(result: Result<T>) -> std::result::Result<T, u32> {
        result.map_err(|error| match error {
            Error::AnchorError(error) => error.error_code_number,
            Error::ProgramError(_) => 0,
        })
    }

    /// The issue's model: threshold 500, wave y 0.1, `sell_count` prior sells, no volume.
    fn shifted(u0_max: u32, sell_count: u32) -> PropAmmState {
        let mut s = state();
        s.config.cadence_threshold = 500;
        s.config.cadence_wave_scaled = 1_000;
        s.current_sell_value_stable = 0;
        s.previous_net_sell_value_stable = 0;
        s.current_sell_trade_count = sell_count;
        s.cadence_u0_max_scaled = u0_max;
        s
    }

    /// Haircut (scale `HARD_WALL_SCALE`) of a near-zero trade: its utilization
    /// floors to zero, so the base curve and the unshifted wave charge nothing.
    fn starting_haircut(s: &PropAmmState, direction: OfferDirection, now: i64) -> u128 {
        let actual = 1_000_000_000_000_000_000;
        let out = quote(s, direction, 1, HARD_WALL_SCALE as u64, actual, actual, now).unwrap();
        HARD_WALL_SCALE - out as u128
    }

    /// `s` with `count` prior trades of `direction` in the current epoch.
    fn with_count(mut s: PropAmmState, direction: OfferDirection, count: u32) -> PropAmmState {
        match direction {
            OfferDirection::AssetToManaged => s.current_buy_trade_count = count,
            OfferDirection::ManagedToAsset => s.current_sell_trade_count = count,
        }
        s
    }

    fn opposite(direction: OfferDirection) -> OfferDirection {
        match direction {
            OfferDirection::AssetToManaged => OfferDirection::ManagedToAsset,
            OfferDirection::ManagedToAsset => OfferDirection::AssetToManaged,
        }
    }

    const DIRECTIONS: [OfferDirection; 2] = [
        OfferDirection::AssetToManaged,
        OfferDirection::ManagedToAsset,
    ];

    #[test]
    fn zero_u0_max_zero_prior_trades_and_next_epoch_quote_exactly_as_before() {
        for u0_max in [0, 1, 1_000, 10_000] {
            for count in [0, 1, 2, 7, 250, 499, 500, 1_000] {
                for now in [-1, 100, 150, 199, 200, 250, 300] {
                    // The last two rows fail: zero output, and more than the liquidity.
                    for (value, actual, raw) in [
                        (1, 1_000_000, 1_000_000_000),
                        (50, 1_000, 1_000_000_000),
                        (100_000, 1_000_000, 1_000_000_000),
                        (900_000, 1_000_000, 1_000_000_000),
                        (100_000, 1_000_000, 0),
                        (1_000_001, 1_000_000, 1_000_000_000),
                    ] {
                        for direction in [
                            OfferDirection::AssetToManaged,
                            OfferDirection::ManagedToAsset,
                        ] {
                            // The other direction's count is busy and must not leak.
                            let mut s = with_count(state(), opposite(direction), 500);
                            s = with_count(s, direction, count);
                            s.config.cadence_threshold = 500;
                            s.cadence_u0_max_scaled = u0_max;
                            let new = code(quote(&s, direction, value, raw, actual, actual, now));
                            let old = code(unshifted_quote(
                                &s, direction, value, raw, actual, actual, now,
                            ));
                            let unchanged = u0_max == 0 || count == 0 || !(100..200).contains(&now);
                            match (new, old) {
                                (Ok(new), Ok(old)) if !unchanged => assert!(new <= old),
                                (new, old) => assert_eq!(new, old),
                            }
                        }
                    }
                }
            }
        }
    }

    /// [`shifted`] with the `count` prior trades in `direction` and none in the other.
    fn busy(u0_max: u32, direction: OfferDirection, count: u32) -> PropAmmState {
        with_count(shifted(u0_max, 0), direction, count)
    }

    #[test]
    fn starting_haircut_matches_the_model_and_ramps_to_the_threshold() {
        for direction in DIRECTIONS {
            let start =
                |u0_max, count| starting_haircut(&busy(u0_max, direction, count), direction, 100);
            // ONR-65 model, u0 max 0.10: 0.4938% after 250 of 500 trades, 1.5686% after 500.
            let (at_250, at_500) = (start(1_000, 250), start(1_000, 500));
            assert_eq!(at_250, 4_938_271_604);
            assert_eq!(at_500, 15_686_274_509);
            let percent = |h: u128| format!("{:.4}", h as f64 * 100.0 / HARD_WALL_SCALE as f64);
            assert_eq!(
                (percent(at_250), percent(at_500)),
                ("0.4938".into(), "1.5686".into())
            );
            // Capped at the threshold; nothing without prior trades or without u0 max.
            assert_eq!(start(1_000, 1_000), at_500);
            assert_eq!(start(1_000, 0), 0);
            assert_eq!(start(0, 500), 0);
            let ramp: Vec<_> = [1, 100, 250, 499, 500]
                .map(|count| start(1_000, count))
                .to_vec();
            assert!(ramp.windows(2).all(|pair| pair[0] < pair[1]));
            // u0 max 1.0 at the threshold starts at E(1) * y / 3 = 0.1 / 3.
            assert_eq!(start(10_000, 500), HARD_WALL_SCALE / 30);
        }
    }

    #[test]
    fn no_start_shift_outside_the_current_epoch() {
        let sell = OfferDirection::ManagedToAsset;
        assert!(starting_haircut(&shifted(1_000, 500), sell, 199) > 0);
        for now in [200, 250, 450] {
            assert_eq!(starting_haircut(&shifted(1_000, 500), sell, now), 0);
            assert_eq!(
                quote_sell(&shifted(1_000, 500), 100_000, 1_000_000, 1_000_000, now).unwrap(),
                quote_sell(&shifted(0, 500), 100_000, 1_000_000, 1_000_000, now).unwrap()
            );
        }
    }

    #[test]
    fn each_direction_is_shifted_by_its_own_trade_count() {
        for busy_side in DIRECTIONS {
            let quiet = opposite(busy_side);
            for u0_max in [1_000, 10_000] {
                // 500 prior trades in one direction, none in the other.
                let s = busy(u0_max, busy_side, 500);
                let mut off = s.clone();
                off.cadence_u0_max_scaled = 0;
                assert_eq!(
                    starting_haircut(&s, busy_side, 100),
                    starting_haircut(&busy(u0_max, quiet, 500), quiet, 100)
                );
                assert!(starting_haircut(&s, busy_side, 100) > 0);
                assert_eq!(starting_haircut(&s, quiet, 100), 0);
                let trade = |s: &PropAmmState, direction| {
                    quote(s, direction, 100_000, 100_000, 1_000_000, 1_000_000, 100).unwrap()
                };
                assert!(trade(&s, busy_side) < trade(&off, busy_side));
                assert_eq!(trade(&s, quiet), trade(&off, quiet));
            }
        }
    }

    #[test]
    fn start_shift_guard_enforces_wave_and_utilization_limits() {
        let mut config = state().config;
        for wave in (0..=MAX_CADENCE_WAVE_SCALED).step_by(CADENCE_WAVE_STEP as usize) {
            config.cadence_wave_scaled = wave;
            let max_shift = match wave {
                0..30_000 => 10_000,
                30_000 => 9_999,
                _ => 0,
            };
            for u0_max in 0..=10_001 {
                let result = code(validate_cadence_start_shift(&config, u0_max));
                let expected = if u0_max <= max_shift {
                    Ok(())
                } else {
                    Err(u32::from(OnreError::InvalidAmount))
                };
                assert_eq!(result, expected, "wave {wave}, u0 max {u0_max}");
            }
        }
    }

    #[test]
    fn accepted_start_shifts_do_not_introduce_a_full_cadence_haircut() {
        let scale = HARD_WALL_SCALE as u64;
        let direction = OfferDirection::ManagedToAsset;
        let mut s = shifted(0, 0);
        // Keep the dynamic wall above the cap and turn off the base haircut.
        // Using the cap and raw output at the haircut scale makes the input
        // equal to utilization and the output equal to the scale minus cadence.
        let actual = 4 * scale;
        s.config.curve_peg_haircut_bps = 0;
        let threshold = s.config.cadence_threshold;
        let utilization_grid = (0..=10)
            .map(|tenth| scale * tenth / 10)
            .chain([1, scale - 1]);

        for wave in (0..=MAX_CADENCE_WAVE_SCALED).step_by(CADENCE_WAVE_STEP as usize) {
            s.config.cadence_wave_scaled = wave;
            for u0_max in [0, 1, 100, 1_000, 5_000, 9_999, 10_000] {
                if validate_cadence_start_shift(&s.config, u0_max).is_err() {
                    continue;
                }
                s.cadence_u0_max_scaled = u0_max;
                for count in 0..=threshold {
                    s.current_sell_trade_count = count;
                    for utilization in utilization_grid.clone() {
                        let shifted =
                            code(quote(&s, direction, utilization, scale, actual, scale, 100));
                        let context = || {
                            format!("wave {wave}, u0 max {u0_max}, count {count}, utilization {utilization}")
                        };
                        if wave <= 30_000 {
                            // E(x) reaches 1 only at x = 1. At wave 3.0 the
                            // guard keeps u0 below 1, so that requires u = 1.
                            let full = wave == 30_000 && count == threshold && utilization == scale;
                            let expected = if full {
                                Err(u32::from(OnreError::InvalidAmount))
                            } else {
                                Ok(())
                            };
                            assert_eq!(shifted.map(|_| ()), expected, "{}", context());
                        }
                        if u0_max == 0 || shifted.is_err() {
                            let unshifted = code(unshifted_quote(
                                &s,
                                direction,
                                utilization,
                                scale,
                                actual,
                                scale,
                                100,
                            ));
                            assert_eq!(shifted, unshifted, "{}", context());
                        }
                    }
                }
            }
        }
    }

    /// Asset paid for 10 USDC of sells against 1,000 USDC liquidity after the epoch's
    /// 500th sell, in `parts` equal sells recorded one by one, and the smallest
    /// haircut of any part (scale `HARD_WALL_SCALE`).
    fn split_sell(u0_max: u32, parts: u64) -> (u64, u128) {
        const LIQUIDITY: u64 = 1_000_000_000;
        const TOTAL: u64 = 10_000_000;
        let mut s = shifted(u0_max, 500);
        let part = TOTAL / parts;
        let (mut paid, mut least) = (0, u128::MAX);
        for _ in 0..parts {
            let actual = LIQUIDITY - paid;
            let out = quote_sell(&s, part, actual, actual, 100).unwrap();
            record(&mut s, OfferDirection::ManagedToAsset, part, 100).unwrap();
            least = least.min((part - out) as u128 * HARD_WALL_SCALE / part as u128);
            paid += out;
        }
        (paid, least)
    }

    #[test]
    fn start_shift_charges_every_part_of_a_split_sell() {
        const TOTAL: u64 = 10_000_000;
        let (whole_off, _) = split_sell(0, 1);
        let (split_off, _) = split_sell(0, 20);
        let (whole_on, _) = split_sell(1_000, 1);
        let (split_on, least_on) = split_sell(1_000, 20);
        let haircut = |paid: u64| TOTAL - paid;
        println!(
            "haircut on 10 USDC: u0 max 0 whole {} split {}; u0 max 0.10 whole {} split {} \
             (least part {least_on})",
            haircut(whole_off),
            haircut(split_off),
            haircut(whole_on),
            haircut(split_on)
        );
        // Without the shift, splitting avoids almost all of the cadence haircut.
        assert!(haircut(split_off) * 10 < haircut(whole_off));
        // With it, every part pays at least the 1.5686% starting haircut, and
        // splitting saves little.
        assert!(least_on >= 15_686_274_509);
        assert!(haircut(split_on) * 10 >= haircut(whole_on) * 9);
        assert!(haircut(split_on) > haircut(split_off) * 50);
    }
}

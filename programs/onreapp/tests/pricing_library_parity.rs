//! Differential check of the program's own math against the `onre-pricing` library:
//! what the program delegates to it must match, and what it keeps is pinned here so a
//! library update that closes the gap is noticed.
use onre_pricing::{
    buy, sell,
    types::{DampeningState, LiquidityParams},
};
use onreapp::instructions::prop_amm::{apply_hard_wall_liquidity_factor_at_time, PropAmmPairState};
use onreapp::utils::{calculate_fees, calculate_token_out_amount, pricing};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

#[test]
fn step_price_matches() {
    let mut r = Rng(0x9E3779B97F4A7C15);
    let mut checked = 0;
    for _ in 0..200_000 {
        let apr = r.range(0, 1_000_000);
        let base_price = r.range(1, 5_000_000_000);
        let base_time = r.range(1, 2_000_000_000);
        let duration = r.range(1, 86_400);
        let time = base_time + r.range(0, 3 * 365 * 86_400);
        let ours = pricing::calculate_step_price_at(apr, base_price, base_time, duration, time);
        let theirs =
            onre_pricing::calculate_step_price_at(apr, base_price, base_time, duration, time);
        assert_eq!(
            ours.is_ok(),
            theirs.is_ok(),
            "{apr} {base_price} {base_time} {duration} {time}"
        );
        if let (Ok(a), Ok(b)) = (ours, theirs) {
            assert_eq!(a, b, "{apr} {base_price} {base_time} {duration} {time}");
            checked += 1;
        }
    }
    assert!(checked > 190_000);
}

#[test]
fn fee_and_buy_conversion_match() {
    let mut r = Rng(0xD1B54A32D192ED03);
    let mut zero_out = 0;
    for _ in 0..200_000 {
        let amount = if r.next() % 4 == 0 {
            r.range(0, 1_000)
        } else {
            r.range(0, 10_u64.pow(15))
        };
        let bps = r.range(0, 1_000) as u16;
        let price = r.range(1, 5_000_000_000);
        let (din, dout) = (r.range(0, 12) as u8, r.range(0, 12) as u8);
        let fees = calculate_fees(amount, bps).unwrap();
        assert_eq!(
            fees.token_in_fee_amount,
            onre_pricing::calculate_fee(amount, bps).unwrap()
        );
        let ours = calculate_token_out_amount(fees.token_in_net_amount, price, din, dout);
        let theirs = buy::calculate_amount_out(amount, price, bps, din, dout);
        match (ours, theirs) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            // The program rejects a zero output; the library returns 0.
            (Err(_), Ok(0)) => zero_out += 1,
            (Err(_), Err(_)) => {}
            (a, b) => panic!("{a:?} vs {b:?} for {amount} {bps} {price} {din} {dout}"),
        }
    }
    println!("zero-output cases where only the program errors: {zero_out}");
}

fn states(r: &mut Rng, now: i64, phase: u64) -> (PropAmmPairState, DampeningState) {
    let duration = r.range(60, 86_400);
    let elapsed = match phase {
        0 => r.range(0, duration - 1),
        1 => r.range(duration, 2 * duration - 1),
        _ => r.range(2 * duration, 5 * duration),
    };
    let ours = PropAmmPairState {
        enabled: true,
        curve_peg_haircut_bps: (r.range(0, 10) * 500) as u16,
        curve_exponent_scaled: (r.range(0, 60) * 1_000) as u32,
        cadence_threshold: r.range(1, 200) as u32,
        cadence_wave_scaled: (r.range(0, 50) * 1_000) as u32,
        epoch_duration_seconds: duration as i64,
        wall_sensitivity_scaled: r.range(0, 50_000) as u32,
        curr_sell_value_stable: r.range(0, 5_000_000_000_000),
        curr_buy_value_stable: r.range(0, 5_000_000_000_000),
        prev_net_sell_value_stable: r.range(0, 5_000_000_000_000),
        curr_sell_trade_count: r.range(0, 300) as u32,
        epoch_start: now - elapsed as i64,
        ..Default::default()
    };
    let theirs = DampeningState {
        max_haircut_bps: ours.curve_peg_haircut_bps,
        exponent_scaled: ours.curve_exponent_scaled,
        cadence_threshold: ours.cadence_threshold,
        cadence_wave_scaled: ours.cadence_wave_scaled,
        wall_sensitivity_scaled: ours.wall_sensitivity_scaled,
        epoch_start: ours.epoch_start as u64,
        epoch_duration_seconds: duration,
        sell_volume: ours.curr_sell_value_stable,
        buy_volume: ours.curr_buy_value_stable,
        sell_trade_count: ours.curr_sell_trade_count,
        prev_net_sell_volume: ours.prev_net_sell_value_stable,
    };
    (ours, theirs)
}

/// Sell dampening per epoch phase: 0 inside the stored epoch, 1 in the epoch after
/// it, 2 once two or more epochs have passed. Returns `(compared, different, max_diff_bps)`.
fn compare_sell(phase: u64) -> (u32, u32, u128) {
    let mut r = Rng(0xA0761D6478BD642F ^ phase);
    let now = 1_800_000_000_i64;
    let price = 1_170_000_000_u64;
    let (mut compared, mut different, mut max_bps) = (0, 0, 0_u128);
    for _ in 0..100_000 {
        let (ours_state, dampening) = states(&mut r, now, phase);
        let liquidity = r.range(1_000_000, 50_000_000_000_000);
        let amount_in = r.range(1_000_000, 20_000_000_000_000_000);
        // ONyc (9 decimals) to a 6-decimal asset, no fee: the raw NAV output.
        let raw = (amount_in as u128 * price as u128 * 1_000_000 / 10_u128.pow(18)) as u64;
        let ours =
            apply_hard_wall_liquidity_factor_at_time(raw, liquidity, liquidity, &ours_state, now);
        let theirs = sell::calculate_amount_out(
            amount_in,
            price,
            now as u64,
            0,
            9,
            6,
            0,
            &LiquidityParams {
                liquidity,
                liquidity_cap_target_bps: 0,
                circulating_supply: 0,
                dampening,
            },
        );
        match (ours, theirs) {
            (Ok(a), Ok(b)) => {
                compared += 1;
                if a != b {
                    different += 1;
                    let diff = (a as u128).abs_diff(b as u128) * 10_000 / (a.max(b).max(1) as u128);
                    max_bps = max_bps.max(diff);
                }
            }
            (Err(_), Err(_)) => {}
            (a, b) => panic!("phase {phase}: {a:?} vs {b:?}"),
        }
    }
    (compared, different, max_bps)
}

/// The library's sell dampening still follows the deployed program: an ended epoch's
/// net sell volume counts in full until a trade restarts the epoch. This program
/// uses fixed epoch boundaries and decays it from the scheduled boundary, so the two
/// agree inside the stored epoch and once it has expired, and differ in between.
/// Sell dampening therefore stays in the program until the library follows.
#[test]
fn sell_dampening_matches_except_in_the_epoch_after_the_stored_one() {
    let (compared, different, _) = compare_sell(0);
    assert!(compared > 50_000);
    assert_eq!(different, 0, "inside the stored epoch");
    let (compared, different, _) = compare_sell(2);
    assert!(compared > 50_000);
    assert_eq!(different, 0, "after two or more epochs");
    let (compared, different, max_bps) = compare_sell(1);
    println!("epoch after the stored one: {different} of {compared} differ, up to {max_bps} bps");
    assert!(
        different > 0,
        "the library now uses fixed epoch boundaries: move sells to it"
    );
}

use anchor_lang::prelude::*;

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropAmmConfig {
    pub epoch_duration_seconds: u64,
    pub curve_exponent_scaled: u32,
    pub cadence_threshold: u32,
    pub cadence_wave_scaled: u32,
    pub wall_sensitivity_scaled: u32,
    pub curve_peg_haircut_bps: u16,
}

/// One immutable pair per Prop AMM quoter; both directed offers may share its pressure.
#[account]
#[derive(InitSpace)]
pub struct PropAmmState {
    pub quoter: Pubkey,
    pub asset_mint: Pubkey,
    pub managed_mint: Pubkey,
    pub config: PropAmmConfig,
    /// Aggregate values in asset base units; widened beyond individual SPL transfers.
    pub current_sell_value_stable: u128,
    pub current_buy_value_stable: u128,
    pub previous_net_sell_value_stable: u128,
    pub previous_net_buy_value_stable: u128,
    /// Scheduled epoch boundary. Rollover preserves alignment, even after idle time.
    pub epoch_start: i64,
    pub current_sell_trade_count: u32,
    pub current_buy_trade_count: u32,
    pub bump: u8,
    /// Utilization the cadence wave of each direction starts from once that
    /// direction's trade count has reached `cadence_threshold` (ramped below it).
    /// Scale 10_000 (10_000 = utilization 1.0, at most 10_000); a utilization, not
    /// basis points of haircut. 0 disables the shift. Taken from the front of
    /// `reserved`, so earlier accounts read 0 and no other field moves.
    pub cadence_u0_max_scaled: u32,
    /// Zeroed space for fields added by later versions, so existing accounts need
    /// no reallocation.
    pub reserved: [u8; 124],
}

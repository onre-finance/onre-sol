//! Boss-only setting of a modular Prop AMM's cadence start shift (`u0 max`), for
//! both directions. A separate field from `PropAmmConfig`; the config, bound pair
//! and accumulated pressure are kept.
use crate::{
    constants::seeds::STATE,
    model::{seeds::PROP_AMM, PropAmmConfig, PropAmmState},
    state::State,
    OnreError,
};
use anchor_lang::prelude::*;

/// Upper bound of `PropAmmState::cadence_u0_max_scaled`: utilization 1.0.
pub const MAX_CADENCE_U0_MAX_SCALED: u32 = 10_000;

#[event]
pub struct PropAmmCadenceU0MaxSetEvent {
    pub boss: Pubkey,
    pub prop_amm_state: Pubkey,
    pub previous: u32,
    pub cadence_u0_max_scaled: u32,
    pub timestamp: i64,
}

#[derive(Accounts)]
pub struct SetPropAmmCadenceU0Max<'info> {
    #[account(
        mut,
        seeds = [PROP_AMM, prop_amm_state.quoter.as_ref()],
        bump = prop_amm_state.bump,
    )]
    pub prop_amm_state: Box<Account<'info, PropAmmState>>,

    #[account(seeds = [STATE], bump = state.bump, has_one = boss @ OnreError::InvalidBoss)]
    pub state: Box<Account<'info, State>>,

    pub boss: Signer<'info>,
}

/// Sets the utilization (scale 10_000, at most 10_000) the cadence wave of either
/// direction starts from once that direction's epoch trade count reaches
/// `cadence_threshold`. 0 disables it. Checked against the stored config by
/// [`validate_cadence_start_shift`].
pub fn set_prop_amm_cadence_u0_max(
    ctx: Context<SetPropAmmCadenceU0Max>,
    cadence_u0_max_scaled: u32,
) -> Result<()> {
    let a = ctx.accounts;
    validate_cadence_start_shift(&a.prop_amm_state.config, cadence_u0_max_scaled)?;
    let previous = a.prop_amm_state.cadence_u0_max_scaled;
    require!(previous != cadence_u0_max_scaled, OnreError::NoChange);
    a.prop_amm_state.cadence_u0_max_scaled = cadence_u0_max_scaled;
    emit!(PropAmmCadenceU0MaxSetEvent {
        boss: a.boss.key(),
        prop_amm_state: a.prop_amm_state.key(),
        previous,
        cadence_u0_max_scaled,
        timestamp: Clock::get()?.unix_timestamp,
    });
    Ok(())
}

/// Start-shift limits shared by this setter and `update_prop_amm_config`, run after
/// `validate_prop_amm_config`. Requires `cadence_u0_max_scaled <= 10_000` and, when it
/// is nonzero, a starting haircut at full cadence, `E(u0 max) × cadence_wave / 3` with
/// `E(x) = 8x / (7x + 1)`, strictly below 100%: otherwise every trade of a direction
/// would fail once its count reaches the threshold. Lower counts start no higher. The
/// comparison is exact, not the floored haircut `quote` computes. A zero start shift
/// accepts every config. A trade can still fail when its own utilization takes the
/// haircut to 100% or its output rounds to zero, as without the shift.
pub(crate) fn validate_cadence_start_shift(
    config: &PropAmmConfig,
    cadence_u0_max_scaled: u32,
) -> Result<()> {
    require!(
        cadence_u0_max_scaled <= MAX_CADENCE_U0_MAX_SCALED,
        OnreError::InvalidAmount
    );
    // Both at scale 10_000: 8·u0·y / (3·(7·u0 + 1)) < 1  ⇔  8·u0·y < 3·(7·u0 + 1).
    // Safe: u0 ≤ 1e4 and y ≤ u32::MAX, so both sides are below 2^64.
    let u0_max = cadence_u0_max_scaled as u128;
    let wave = config.cadence_wave_scaled as u128;
    require!(
        8 * u0_max * wave < 30_000 * (7 * u0_max + 10_000),
        OnreError::InvalidAmount
    );
    Ok(())
}

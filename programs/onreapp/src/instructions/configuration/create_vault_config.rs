use crate::{
    constants::{seeds::STATE, MAX_BASIS_POINTS},
    model::{seeds::VAULT, VaultConfig, VaultKind},
    state::State,
    OnreError,
};
use anchor_lang::prelude::*;

/// Records the created account and its complete initial configuration.
#[event]
pub struct VaultConfigCreatedEvent {
    pub boss: Pubkey,
    pub vault: Pubkey,
    pub configuration: VaultConfig,
    pub timestamp: i64,
}

/// Creates a reusable vault authority/configuration. Does not create or fund token accounts.
#[derive(Accounts)]
#[instruction(kind: VaultKind, instance_id: u64)]
pub struct CreateVaultConfig<'info> {
    #[account(
        init,
        payer = boss,
        space = 8 + VaultConfig::INIT_SPACE,
        seeds = [
            VAULT,
            &[kind as u8],
            &instance_id.to_le_bytes()
        ],
        bump
    )]
    pub vault: Box<Account<'info, VaultConfig>>,

    #[account(
        seeds = [STATE],
        bump = state.bump,
        has_one = boss @ OnreError::InvalidBoss
    )]
    pub state: Box<Account<'info, State>>,

    #[account(mut)]
    pub boss: Signer<'info>,

    pub system_program: Program<'info, System>,
}

pub fn create_vault_config(
    ctx: Context<CreateVaultConfig>,
    kind: VaultKind,
    instance_id: u64,
    withdrawal_destination: Pubkey,
    refill_target_bps: u16,
    refill_share_bps: u16,
    hard_wall_target_bps: u16,
) -> Result<()> {
    validate_vault_settings(
        kind,
        withdrawal_destination,
        refill_target_bps,
        refill_share_bps,
        hard_wall_target_bps,
    )?;
    ctx.accounts.vault.set_inner(VaultConfig {
        kind,
        instance_id,
        withdrawal_destination,
        refill_target_bps,
        refill_share_bps,
        bump: ctx.bumps.vault,
        hard_wall_target_bps,
        reserved: [0; 62],
    });
    emit!(VaultConfigCreatedEvent {
        boss: ctx.accounts.boss.key(),
        vault: ctx.accounts.vault.key(),
        configuration: (**ctx.accounts.vault).clone(),
        timestamp: Clock::get()?.unix_timestamp,
    });
    Ok(())
}

/// Destination, refill and hard-wall rules shared by creation and updates: a
/// nonzero destination, and a refill target, refill share and hard-wall target of
/// at most 10,000 bps each that only Liquidity vaults may set.
pub(crate) fn validate_vault_settings(
    kind: VaultKind,
    withdrawal_destination: Pubkey,
    refill_target_bps: u16,
    refill_share_bps: u16,
    hard_wall_target_bps: u16,
) -> Result<()> {
    require!(
        withdrawal_destination != Pubkey::default(),
        OnreError::MissingConfigurableVaultDestination
    );
    require!(
        refill_target_bps <= MAX_BASIS_POINTS
            && refill_share_bps <= MAX_BASIS_POINTS
            && hard_wall_target_bps <= MAX_BASIS_POINTS,
        OnreError::InvalidAmount
    );
    require!(
        kind == VaultKind::Liquidity
            || (refill_target_bps == 0 && refill_share_bps == 0 && hard_wall_target_bps == 0),
        OnreError::InvalidAmount
    );
    Ok(())
}

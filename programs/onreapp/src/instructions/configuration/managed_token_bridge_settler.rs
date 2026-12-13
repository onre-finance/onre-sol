//! Boss-only selection of the bridge pool signer that may settle a managed token's
//! per-mint BUFFER before each bridge mint or burn (see
//! `settle_managed_token_buffer_for_bridge`).
use crate::{
    constants::seeds::STATE, model::seeds::MANAGED_TOKEN, model::ManagedTokenConfig,
    state::State, OnreError,
};
use anchor_lang::prelude::*;

#[event]
pub struct ManagedTokenBridgeSettlerSetEvent {
    pub boss: Pubkey,
    pub managed_mint: Pubkey,
    pub previous: Pubkey,
    /// Default when bridge settlement was disabled.
    pub bridge_settler: Pubkey,
    pub timestamp: i64,
}

#[derive(Accounts)]
pub struct SetManagedTokenBridgeSettler<'info> {
    #[account(
        mut,
        seeds = [MANAGED_TOKEN, managed_token.managed_mint.as_ref()],
        bump = managed_token.bump,
    )]
    pub managed_token: Box<Account<'info, ManagedTokenConfig>>,

    #[account(
        seeds = [STATE],
        bump = state.bump,
        has_one = boss @ OnreError::InvalidBoss
    )]
    pub state: Box<Account<'info, State>>,

    pub boss: Signer<'info>,
}

/// Sets the bridge settler, or disables bridge settlement with `Pubkey::default()`.
/// Disabling makes every bridge mint and burn of a pool that requires settlement fail,
/// so it also pauses that bridge.
pub fn set_managed_token_bridge_settler(
    ctx: Context<SetManagedTokenBridgeSettler>,
    bridge_settler: Pubkey,
) -> Result<()> {
    let managed_token = &mut ctx.accounts.managed_token;
    let previous = managed_token.bridge_settler;
    require_keys_neq!(previous, bridge_settler, OnreError::NoChange);
    managed_token.bridge_settler = bridge_settler;
    emit!(ManagedTokenBridgeSettlerSetEvent {
        boss: ctx.accounts.boss.key(),
        managed_mint: managed_token.managed_mint,
        previous,
        bridge_settler,
        timestamp: Clock::get()?.unix_timestamp,
    });
    Ok(())
}

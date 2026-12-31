use super::accounts::{
    __client_accounts_managed_buffer_accounts, __cpi_client_accounts_managed_buffer_accounts,
    ManagedBufferAccountsBumps,
};
use super::{accrue, accrue_and_refresh, refresh_market_stats, ManagedBufferAccounts};
use crate::instructions::buffer::modular_accrual;
use crate::OnreError;
use anchor_lang::prelude::*;

/// Worker-only settlement of a mint's per-mint BUFFER. No trade or custody movement.
#[derive(Accounts)]
pub struct SettleManagedTokenBuffer<'info> {
    pub buffer_accounts: ManagedBufferAccounts<'info>,

    #[account(
        address = buffer_accounts.state.worker @ OnreError::InvalidWorker,
    )]
    pub worker: Signer<'info>,

    /// CHECK: Must equal `ManagedTokenConfig::market_stats` when one is selected;
    /// ignored otherwise.
    #[account(mut)]
    pub market_stats: UncheckedAccount<'info>,

    /// CHECK: Legacy ONyc `["market_stats"]` singleton. Required when the managed
    /// mint is ONyc and refreshed from the canonical Pricer once it exists (address
    /// validated in the handler); ignored for other mints.
    #[account(mut)]
    pub legacy_market_stats: Option<UncheckedAccount<'info>>,

    /// CHECK: The mint's `["supply_exclusions", mint]` cache, validated where read;
    /// may be absent except for ONyc.
    pub supply_exclusions: UncheckedAccount<'info>,
}

pub fn settle_managed_token_buffer(ctx: Context<SettleManagedTokenBuffer>) -> Result<()> {
    let a = ctx.accounts;
    accrue_and_refresh(
        ctx.program_id,
        &mut a.buffer_accounts,
        ctx.bumps.buffer_accounts.mint_authority,
        Clock::get()?.unix_timestamp,
        a.market_stats.to_account_info(),
        a.legacy_market_stats
            .as_ref()
            .map(|account| account.to_account_info()),
        a.supply_exclusions.to_account_info(),
    )
}

/// The supply change a bridge pool makes right after it settles the BUFFER.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeSupplyChange {
    /// The pool mints this amount to the receiver.
    Mint(u64),
    /// The pool burns this amount.
    Burn(u64),
}

/// Per-mint BUFFER settlement signed by the managed token's configured bridge settler,
/// a bridge pool's signer PDA that calls it by CPI right before every bridge mint or
/// burn, as an EVM ManagedToken notifies its BUFFER controller. The pool changes
/// supply only after this returns, so it passes the change: the next accrual starts
/// from the supply after it and the market stats report it, as after every onreapp
/// mint or burn. Same accounts as
/// `SettleManagedTokenBuffer`, with the signer first so the pool can prepend its PDA
/// to the accounts it forwards.
#[derive(Accounts)]
pub struct SettleManagedTokenBufferForBridge<'info> {
    #[account(
        constraint = buffer_accounts.managed_token.bridge_settler() == Some(settler.key())
            @ OnreError::InvalidBridgeSettler,
    )]
    pub settler: Signer<'info>,

    pub buffer_accounts: ManagedBufferAccounts<'info>,

    /// CHECK: As in `SettleManagedTokenBuffer`.
    #[account(mut)]
    pub market_stats: UncheckedAccount<'info>,

    /// CHECK: As in `SettleManagedTokenBuffer`.
    #[account(mut)]
    pub legacy_market_stats: Option<UncheckedAccount<'info>>,

    /// CHECK: As in `SettleManagedTokenBuffer`.
    pub supply_exclusions: UncheckedAccount<'info>,
}

pub fn settle_managed_token_buffer_for_bridge(
    ctx: Context<SettleManagedTokenBufferForBridge>,
    supply_change: BridgeSupplyChange,
) -> Result<()> {
    let a = ctx.accounts;
    let now = Clock::get()?.unix_timestamp;
    accrue(
        ctx.program_id,
        &mut a.buffer_accounts,
        ctx.bumps.buffer_accounts.mint_authority,
        now,
    )?;
    let supply_after = modular_accrual::store_supply_after_bridge(
        ctx.program_id,
        &a.buffer_accounts.context(),
        supply_change,
        now,
    )?;
    refresh_market_stats(
        ctx.program_id,
        &a.buffer_accounts,
        supply_after,
        a.market_stats.to_account_info(),
        a.legacy_market_stats
            .as_ref()
            .map(|account| account.to_account_info()),
        a.supply_exclusions.to_account_info(),
    )
}

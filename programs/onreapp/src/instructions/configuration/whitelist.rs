//! Boss-only whitelist of an offer's users: adding creates the user's
//! `WhitelistEntry`, removing closes it.
use crate::{
    constants::seeds::STATE,
    model::{seeds::WHITELIST, OfferAccess, OfferConfig, WhitelistEntry},
    state::State,
    OnreError,
};
use anchor_lang::prelude::*;

/// `user` can now take `offer_config`.
#[event]
pub struct WhitelistEntryAddedEvent {
    pub boss: Pubkey,
    pub offer_config: Pubkey,
    pub user: Pubkey,
    pub whitelist_entry: Pubkey,
    pub timestamp: i64,
}

/// `user` can no longer take `offer_config`; the entry's rent went back to the boss.
#[event]
pub struct WhitelistEntryRemovedEvent {
    pub boss: Pubkey,
    pub offer_config: Pubkey,
    pub user: Pubkey,
    pub whitelist_entry: Pubkey,
    pub timestamp: i64,
}

#[derive(Accounts)]
#[instruction(user: Pubkey)]
pub struct AddToWhitelist<'info> {
    /// Only Whitelisted offers read entries; on any other offer one would do nothing.
    #[account(
        constraint = offer_config.access == OfferAccess::Whitelisted @ OnreError::OfferNotWhitelisted
    )]
    pub offer_config: Box<Account<'info, OfferConfig>>,

    #[account(
        init,
        payer = boss,
        space = 8 + WhitelistEntry::INIT_SPACE,
        seeds = [WHITELIST, offer_config.key().as_ref(), user.as_ref()],
        bump
    )]
    pub whitelist_entry: Account<'info, WhitelistEntry>,

    #[account(seeds = [STATE], bump = state.bump, has_one = boss @ OnreError::InvalidBoss)]
    pub state: Box<Account<'info, State>>,

    #[account(mut)]
    pub boss: Signer<'info>,

    pub system_program: Program<'info, System>,
}

pub fn add_to_whitelist(ctx: Context<AddToWhitelist>, user: Pubkey) -> Result<()> {
    let a = ctx.accounts;
    a.whitelist_entry.set_inner(WhitelistEntry {
        offer_config: a.offer_config.key(),
        user,
        bump: ctx.bumps.whitelist_entry,
        reserved: [0; 32],
    });
    emit!(WhitelistEntryAddedEvent {
        boss: a.boss.key(),
        offer_config: a.offer_config.key(),
        user,
        whitelist_entry: a.whitelist_entry.key(),
        timestamp: Clock::get()?.unix_timestamp,
    });
    Ok(())
}

#[derive(Accounts)]
pub struct RemoveFromWhitelist<'info> {
    #[account(mut, close = boss)]
    pub whitelist_entry: Account<'info, WhitelistEntry>,

    #[account(seeds = [STATE], bump = state.bump, has_one = boss @ OnreError::InvalidBoss)]
    pub state: Box<Account<'info, State>>,

    #[account(mut)]
    pub boss: Signer<'info>,
}

pub fn remove_from_whitelist(ctx: Context<RemoveFromWhitelist>) -> Result<()> {
    let a = ctx.accounts;
    emit!(WhitelistEntryRemovedEvent {
        boss: a.boss.key(),
        offer_config: a.whitelist_entry.offer_config,
        user: a.whitelist_entry.user,
        whitelist_entry: a.whitelist_entry.key(),
        timestamp: Clock::get()?.unix_timestamp,
    });
    Ok(())
}

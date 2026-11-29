//! Boss-only whitelist of an offer's users: adding creates the user's
//! `WhitelistEntry`, removing closes it.
use crate::{
    constants::seeds::STATE,
    model::{seeds::WHITELIST, OfferConfig, WhitelistEntry},
    state::State,
    OnreError,
};
use anchor_lang::prelude::*;

#[derive(Accounts)]
#[instruction(user: Pubkey)]
pub struct AddToWhitelist<'info> {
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
    ctx.accounts.whitelist_entry.set_inner(WhitelistEntry {
        offer_config: ctx.accounts.offer_config.key(),
        user,
        bump: ctx.bumps.whitelist_entry,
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

pub fn remove_from_whitelist(_ctx: Context<RemoveFromWhitelist>) -> Result<()> {
    Ok(())
}

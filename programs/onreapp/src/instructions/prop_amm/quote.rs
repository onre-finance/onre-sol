use crate::constants::seeds;
use crate::instructions::offer::process_offer_core;
use crate::instructions::redemption::process_redemption_core;
use crate::instructions::Offer;
use crate::state::State;
use crate::utils::has_transfer_fee;
use anchor_lang::solana_program::program::set_return_data;
use anchor_lang::{prelude::*, Accounts, AnchorDeserialize, AnchorSerialize};
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use super::config::PropAmmPairState;
use super::pricing::{
    apply_hard_wall_liquidity_factor, sell_quote_liquidity_context, validate_market_stats_pda,
};
use super::validation::{validate_prop_amm_pair_for_side, SwapSide};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct SwapQuote {
    pub offer: Pubkey,
    pub token_in_mint: Pubkey,
    pub token_out_mint: Pubkey,
    pub token_in_amount: u64,
    pub token_in_net_amount: u64,
    pub token_in_fee_amount: u64,
    pub token_out_amount: u64,
    pub minimum_out: u64,
    pub current_price: u64,
    pub quoted_at: i64,
}

#[derive(Accounts)]
pub struct QuoteSwapBuy<'info> {
    pub offer: AccountLoader<'info, Offer>,

    #[account(
        seeds = [seeds::PROP_AMM_PAIR_STATE, offer.key().as_ref()],
        bump = prop_amm_pair_state.bump
    )]
    pub prop_amm_pair_state: Box<Account<'info, PropAmmPairState>>,

    #[account(
        seeds = [seeds::STATE],
        bump = state.bump,
        constraint = !state.is_killed @ crate::OnreError::KillSwitchActivated
    )]
    pub state: Box<Account<'info, State>>,

    pub token_in_mint: Box<InterfaceAccount<'info, Mint>>,
    pub token_out_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(Accounts)]
pub struct QuoteSwapSell<'info> {
    pub offer: AccountLoader<'info, Offer>,

    #[account(
        seeds = [seeds::PROP_AMM_PAIR_STATE, offer.key().as_ref()],
        bump = prop_amm_pair_state.bump
    )]
    pub prop_amm_pair_state: Box<Account<'info, PropAmmPairState>>,

    #[account(
        seeds = [
            seeds::REDEMPTION_OFFER,
            token_in_mint.key().as_ref(),
            token_out_mint.key().as_ref()
        ],
        bump
    )]
    /// CHECK: PDA address is validated by seeds; data is optional and loaded in instruction logic.
    pub redemption_offer: UncheckedAccount<'info>,

    #[account(
        seeds = [seeds::STATE],
        bump = state.bump,
        constraint = !state.is_killed @ crate::OnreError::KillSwitchActivated
    )]
    pub state: Box<Account<'info, State>>,

    /// CHECK: PDA derivation validated by seeds constraint
    #[account(seeds = [seeds::REDEMPTION_OFFER_VAULT_AUTHORITY], bump)]
    pub redemption_vault_authority: UncheckedAccount<'info>,

    #[account(
        associated_token::mint = token_out_mint,
        associated_token::authority = redemption_vault_authority,
        associated_token::token_program = token_out_program
    )]
    pub redemption_vault_token_out_account: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_in_mint: Box<InterfaceAccount<'info, Mint>>,
    pub token_out_mint: Box<InterfaceAccount<'info, Mint>>,
    pub token_out_program: Interface<'info, TokenInterface>,

    /// CHECK: PDA address is validated in instruction logic; data is loaded only if initialized.
    pub market_stats: UncheckedAccount<'info>,
}

pub fn quote_swap_buy(ctx: Context<QuoteSwapBuy>, token_in_amount: u64) -> Result<()> {
    let a = ctx.accounts;
    let offer = a.offer.load()?;
    require_quote_mints_without_transfer_fees(&a.token_in_mint, &a.token_out_mint)?;
    let quoted_at = Clock::get()?.unix_timestamp;
    offer.require_enabled()?;
    validate_prop_amm_pair_for_side(
        ctx.program_id,
        &a.state,
        &a.prop_amm_pair_state,
        a.offer.key(),
        a.token_in_mint.key(),
        a.token_out_mint.key(),
        SwapSide::Buy,
    )?;
    let result = process_offer_core(
        &offer,
        token_in_amount,
        &a.token_in_mint,
        &a.token_out_mint,
        offer.permissionless_fee_basis_points(),
    )?;
    set_swap_quote_return_data(&SwapQuote {
        offer: a.offer.key(),
        token_in_mint: a.token_in_mint.key(),
        token_out_mint: a.token_out_mint.key(),
        token_in_amount,
        token_in_net_amount: result.token_in_net_amount,
        token_in_fee_amount: result.token_in_fee_amount,
        token_out_amount: result.token_out_amount,
        minimum_out: result.token_out_amount,
        current_price: result.current_price,
        quoted_at,
    })?;

    msg!(
        "Swap buy quote - offer: {}, token_in: {}, minimum_out: {}",
        a.offer.key(),
        token_in_amount,
        result.token_out_amount
    );

    Ok(())
}

pub fn quote_swap_sell(ctx: Context<QuoteSwapSell>, token_in_amount: u64) -> Result<()> {
    let a = ctx.accounts;
    let offer = a.offer.load()?;
    require_quote_mints_without_transfer_fees(&a.token_in_mint, &a.token_out_mint)?;
    validate_market_stats_pda(ctx.program_id, &a.market_stats)?;
    let liquidity = sell_quote_liquidity_context(
        ctx.program_id,
        &a.redemption_offer,
        a.offer.key(),
        a.token_in_mint.key(),
        a.token_out_mint.key(),
        &a.market_stats,
        a.redemption_vault_token_out_account.amount,
        a.token_out_mint.decimals,
        a.token_in_mint.decimals,
    )?;
    let quoted_at = Clock::get()?.unix_timestamp;
    offer.require_enabled()?;
    validate_prop_amm_pair_for_side(
        ctx.program_id,
        &a.state,
        &a.prop_amm_pair_state,
        a.offer.key(),
        a.token_in_mint.key(),
        a.token_out_mint.key(),
        SwapSide::Sell,
    )?;
    let result = process_redemption_core(
        &offer,
        token_in_amount,
        &a.token_in_mint,
        &a.token_out_mint,
        liquidity.fee_basis_points_prop_amm_sell,
        a.prop_amm_pair_state.minimum_sell_haircut_onyc,
    )?;
    let token_out_amount = apply_hard_wall_liquidity_factor(
        result.token_out_amount,
        liquidity.actual_liquidity,
        liquidity.hard_wall_reserve,
        &a.prop_amm_pair_state,
    )?;
    set_swap_quote_return_data(&SwapQuote {
        offer: a.offer.key(),
        token_in_mint: a.token_in_mint.key(),
        token_out_mint: a.token_out_mint.key(),
        token_in_amount,
        token_in_net_amount: result.token_in_net_amount,
        token_in_fee_amount: result.token_in_fee_amount,
        token_out_amount,
        minimum_out: token_out_amount,
        current_price: result.price,
        quoted_at,
    })?;

    msg!(
        "Swap sell quote - offer: {}, redemption_offer: {}, token_in: {}, minimum_out: {}",
        a.offer.key(),
        a.redemption_offer.key(),
        token_in_amount,
        token_out_amount
    );

    Ok(())
}

fn require_quote_mints_without_transfer_fees(
    token_in_mint: &InterfaceAccount<Mint>,
    token_out_mint: &InterfaceAccount<Mint>,
) -> Result<()> {
    require!(
        !has_transfer_fee(token_in_mint)?,
        crate::OnreError::TransferFeeNotSupported
    );
    require!(
        !has_transfer_fee(token_out_mint)?,
        crate::OnreError::TransferFeeNotSupported
    );
    Ok(())
}

fn set_swap_quote_return_data(quote: &SwapQuote) -> Result<()> {
    let mut serialized_quote = Vec::new();
    quote.serialize(&mut serialized_quote)?;
    set_return_data(&serialized_quote);
    Ok(())
}

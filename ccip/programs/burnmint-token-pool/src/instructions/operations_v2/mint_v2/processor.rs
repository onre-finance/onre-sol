use anchor_lang::{prelude::*, solana_program::program::invoke_signed};
use anchor_spl::{
    associated_token::get_associated_token_address_with_program_id,
    token_2022::spl_token_2022::{self, instruction::mint_to},
    token_interface::{Mint, TokenAccount, TokenInterface},
};
use base_token_pool::{constants::*, errors::*, events::*, helpers::*, state::*, v2::*};
use ccip_common::state::PoolChainConfigOverrideType;

use crate::{error::CcipBnMTokenPoolError, state::*};
use crate::{ChainConfig, State};

#[event_cpi]
#[derive(Accounts)]
#[instruction(release_or_mint: ReleaseOrMintInV2)]
pub struct TokenOfframpV2<'info> {
    // CCIP accounts ------------------------
    #[account(
        seeds = [EXTERNAL_TOKEN_POOLS_SIGNER, crate::ID.as_ref()],
        bump,
        seeds::program = offramp_program.key(),
    )]
    pub authority: Signer<'info>,

    /// CHECK offramp program: exists only to derive the allowed offramp PDA
    /// and the authority PDA.
    pub offramp_program: UncheckedAccount<'info>,

    /// CHECK PDA of the router program verifying the signer is an allowed offramp.
    /// If PDA does not exist, the router doesn't allow this offramp
    #[account(
        owner = state.config.router @ CcipTokenPoolError::InvalidPoolCaller,
        seeds = [
            ALLOWED_OFFRAMP,
            release_or_mint.remote_chain_selector.to_le_bytes().as_ref(),
            offramp_program.key().as_ref()
        ],
        bump,
        seeds::program = state.config.router,
    )]
    pub allowed_offramp: UncheckedAccount<'info>,

    // Token pool accounts ------------------
    #[account(
        seeds = [POOL_STATE_SEED, mint.key().as_ref()],
        bump,
        constraint = valid_version(state.version, MAX_POOL_STATE_V) @ CcipTokenPoolError::InvalidVersion,
    )]
    pub state: Box<Account<'info, State>>,

    pub token_program: Interface<'info, TokenInterface>,

    #[account(mut, owner = token_program.key())]
    pub mint: InterfaceAccount<'info, Mint>,

    #[account(
        seeds = [POOL_SIGNER_SEED, mint.key().as_ref()],
        bump,
        address = state.config.pool_signer,
    )]
    /// CHECK: unchecked CPI signer
    pub pool_signer: UncheckedAccount<'info>,

    #[account(
        mut,
        dup,
        associated_token::mint = mint,
        associated_token::authority = pool_signer,
        associated_token::token_program = token_program
    )]
    pub pool_token_account: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        seeds = [POOL_CHAINCONFIG_SEED, release_or_mint.remote_chain_selector.to_le_bytes().as_ref(), mint.key().as_ref()],
        bump,
    )]
    pub chain_config: Box<Account<'info, ChainConfig>>,

    /// CHECK: Optional FTF override PDA. May or may not be initialized.
    /// When initialized (owner == this program), its rate limit buckets
    /// override the default ones for faster-than-finality transfers.
    #[account(
        mut,
        seeds = [POOL_OVERRIDE_CHAINCONFIG_SEED, release_or_mint.remote_chain_selector.to_le_bytes().as_ref(), mint.key().as_ref(), PoolChainConfigOverrideType::FTF.as_bytes()],
        bump,
    )]
    pub chain_config_override: UncheckedAccount<'info>,

    // User specific accounts ---------------
    #[account(
        mut,
        address = if release_or_mint.receiver_usage.should_derive_ata() {
            get_associated_token_address_with_program_id(&release_or_mint.receiver, &mint.key(), &token_program.key())
        } else {
            release_or_mint.receiver
        },
        owner = token_program.key(),
        // the SPL token programs both check for correct mint when processing the mint_to and transfer instructions,
        // so we don't need to check that here
    )]
    pub receiver_token_account: Box<InterfaceAccount<'info, TokenAccount>>,
}

pub fn mint_tokens_v2<'info>(
    ctx: Context<'info, TokenOfframpV2<'info>>,
    release_or_mint: ReleaseOrMintInV2,
) -> Result<ReleaseOrMintOutV2> {
    validate_source_pool_decimals(
        &release_or_mint.source_pool_data,
        ctx.accounts.chain_config.base.remote.decimals,
    )?;

    // Rate-limit bucket selection logic for override types:
    // - FTF (Faster Than Finality): uses override's inbound_rate_limit if initialized
    // When adding new override types, extend this section to check for and use their buckets.
    let parsed_amount = protocol_amount_to_svm_token_amount(
        release_or_mint.amount,
        ctx.accounts.chain_config.base.remote.decimals,
        ctx.accounts.state.config.decimals,
    )?;

    let BaseChain {
        remote,
        inbound_rate_limit,
        ..
    } = &mut ctx.accounts.chain_config.base;

    // Try to load FTF override config if the account is initialized
    let ftf_account_info = &ctx.accounts.chain_config_override;
    let mut ftf_override = ChainConfigOverride::try_load(ftf_account_info)?;

    let ftf_inbound = ftf_override
        .as_mut()
        .map(|o| &mut o.base.inbound_rate_limit);

    validate_release_or_mint_v2(
        &release_or_mint,
        parsed_amount,
        ctx.accounts.state.config.mint,
        &remote.pool_addresses,
        inbound_rate_limit,
        ftf_inbound,
    )?;

    // Persist FTF override changes if it was loaded
    if let Some(override_config) = &ftf_override {
        let mut data = ftf_account_info.try_borrow_mut_data()?;
        override_config
            .try_serialize(&mut data.as_mut())
            .map_err(|_| CcipTokenPoolError::InvalidInputs)?;
    }

    // If the Token does not have a mint authority then it cannot be minted to, so we error out early
    let mint_authority = ctx
        .accounts
        .mint
        .mint_authority
        .ok_or(error!(CcipBnMTokenPoolError::FixedMintToken))?;

    // OnRe: settle the BUFFER at the pre-mint supply.
    crate::onre::settle_buffer(
        crate::onre::SupplyChange::Mint(parsed_amount),
        ctx.remaining_accounts,
        &ctx.accounts.pool_signer.to_account_info(),
        ctx.bumps.pool_signer,
        &ctx.accounts.mint.key(),
        &ctx.accounts.token_program.key(),
    )?;

    // Mint authority check: support both direct pool_signer and multisig
    let multisig = if mint_authority != ctx.accounts.pool_signer.key() {
        let multisig_account = ctx
            .remaining_accounts
            .iter()
            .find(|acc| acc.key() == mint_authority)
            .ok_or(CcipBnMTokenPoolError::InvalidMultisig)?;
        Some(multisig_account)
    } else {
        None
    };

    // Mint tokens to receiver
    let mut ix = mint_to(
        &spl_token_2022::ID, // use spl-token-2022 to compile instruction - change program later
        &ctx.accounts.mint.key(),
        &ctx.accounts.receiver_token_account.key(),
        &multisig
            .map(|m| m.key())
            .unwrap_or(ctx.accounts.pool_signer.key()),
        &[ctx.accounts.pool_signer.key],
        parsed_amount,
    )?;
    ix.program_id = ctx.accounts.token_program.key(); // set to user specified program

    let seeds = &[
        POOL_SIGNER_SEED,
        &ctx.accounts.mint.key().to_bytes(),
        &[ctx.bumps.pool_signer],
    ];

    let account_infos: Vec<AccountInfo> = if let Some(multisig_acc) = multisig {
        vec![
            ctx.accounts.receiver_token_account.to_account_info(),
            ctx.accounts.mint.to_account_info(),
            multisig_acc.clone(),
            ctx.accounts.pool_signer.to_account_info(),
        ]
    } else {
        vec![
            ctx.accounts.receiver_token_account.to_account_info(),
            ctx.accounts.mint.to_account_info(),
            ctx.accounts.pool_signer.to_account_info(),
        ]
    };

    invoke_signed(&ix, &account_infos, &[&seeds[..]])?;

    emit_cpi!(ReleasedOrMinted {
        mint: ctx.accounts.mint.key(),
        remote_chain_selector: release_or_mint.remote_chain_selector,
        sender: ctx.accounts.pool_signer.key(),
        recipient: release_or_mint.receiver,
        user_token_account: ctx.accounts.receiver_token_account.key(),
        amount: parsed_amount,
    });

    Ok(ReleaseOrMintOutV2 {
        destination_amount: parsed_amount,
    })
}

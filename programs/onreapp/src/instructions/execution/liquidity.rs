use super::Execution;
use crate::{
    model::{OfferDirection, VaultConfig},
    utils::vault_authority::validate_liquidity_vault,
    OnreError, ID,
};
use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::get_associated_token_address_with_program_id,
    token_interface::{self, TokenAccount, TransferChecked},
};

#[derive(Default)]
pub(super) struct VaultContext {
    pub balance: u64,
    pub refill_target_bps: u16,
    pub refill_share_bps: u16,
    /// Hard-wall target the Prop AMM curve uses; see `VaultConfig::curve_target_bps`.
    pub curve_target_bps: u16,
}

pub(super) struct LiquidityContext {
    pub source: VaultContext,
    pub destination: VaultContext,
}

/// Validate each configured role against its own mint and canonical ATA. Missing
/// inventory never falls back to minting; only an absent buy source permits minting.
pub(super) fn validate(program_id: &Pubkey, a: &Execution) -> Result<LiquidityContext> {
    require!(
        a.config.offer_config.direction != OfferDirection::ManagedToAsset
            || a.config.offer_config.source_vault().is_some(),
        OnreError::LiquidityVaultRequired
    );
    Ok(LiquidityContext {
        source: validate_role(
            program_id,
            a.config.offer_config.source_vault(),
            a.custody.source_vault.as_ref(),
            a.custody.source_token_out.as_ref(),
            a.token_out_mint.key(),
            a.token_out_program.key(),
        )?,
        destination: validate_role(
            program_id,
            a.config.offer_config.destination_vault(),
            a.custody.destination_vault.as_ref(),
            a.custody.destination_token_in.as_ref(),
            a.token_in_mint.key(),
            a.token_in_program.key(),
        )?,
    })
}

fn validate_role(
    program_id: &Pubkey,
    reference: Option<Pubkey>,
    vault: Option<&UncheckedAccount>,
    token: Option<&UncheckedAccount>,
    mint: Pubkey,
    program: Pubkey,
) -> Result<VaultContext> {
    let Some(reference) = reference else {
        require!(
            vault.is_none() && token.is_none(),
            OnreError::InvalidConfigurableVault
        );
        return Ok(VaultContext::default());
    };
    let vault = vault.ok_or(OnreError::LiquidityVaultRequired)?;
    require_keys_eq!(vault.key(), reference, OnreError::InvalidConfigurableVault);
    validate_liquidity_vault(&vault.to_account_info(), program_id)?;
    let token = token.ok_or(OnreError::InvalidConfigurableVaultTokenAccount)?;
    require_keys_eq!(
        token.key(),
        get_associated_token_address_with_program_id(&reference, &mint, &program),
        OnreError::InvalidConfigurableVaultTokenAccount
    );
    let balance = if token.data_is_empty() {
        require_keys_eq!(
            *token.owner,
            System::id(),
            OnreError::InvalidConfigurableVaultTokenAccount
        );
        0
    } else {
        require_keys_eq!(*token.owner, program, OnreError::InvalidTokenProgram);
        let data = token.try_borrow_data()?;
        let value = TokenAccount::try_deserialize(&mut data.as_ref())?;
        require!(
            value.mint == mint && value.owner == reference,
            OnreError::InvalidConfigurableVaultTokenAccount
        );
        value.amount
    };
    let data = vault.try_borrow_data()?;
    let (refill_target_bps, refill_share_bps, curve_target_bps) =
        if data.starts_with(VaultConfig::DISCRIMINATOR) {
            let config = VaultConfig::try_deserialize(&mut data.as_ref())?;
            (
                config.refill_target_bps,
                config.refill_share_bps,
                config.curve_target_bps(),
            )
        } else {
            (0, 0, 0)
        };
    require!(
        refill_target_bps <= crate::constants::MAX_BASIS_POINTS
            && refill_share_bps <= crate::constants::MAX_BASIS_POINTS
            && curve_target_bps <= crate::constants::MAX_BASIS_POINTS,
        OnreError::InvalidAmount
    );
    Ok(VaultContext {
        balance,
        refill_target_bps,
        refill_share_bps,
        curve_target_bps,
    })
}

/// Pay output exclusively from the configured source, using its validated seeds.
pub(super) fn consume<'info>(
    a: &Execution<'_, 'info>,
    amount: u64,
    destination: &InterfaceAccount<'info, TokenAccount>,
) -> Result<()> {
    let vault = a
        .custody
        .source_vault
        .as_ref()
        .ok_or(OnreError::LiquidityVaultRequired)?;
    let token = a
        .custody
        .source_token_out
        .as_ref()
        .ok_or(OnreError::InvalidConfigurableVaultTokenAccount)?;
    // BUFFER can mint into a selected legacy fee vault after quote validation.
    // Read its actual post-accrual inventory rather than a cached pre-accrual balance.
    let balance = if token.data_is_empty() {
        0
    } else {
        TokenAccount::try_deserialize(&mut token.try_borrow_data()?.as_ref())?.amount
    };
    require!(amount <= balance, OnreError::InsufficientBalance);
    let authority = validate_liquidity_vault(&vault.to_account_info(), &ID)?;
    let seeds = authority.signer_seeds();
    token_interface::transfer_checked(
        CpiContext::new_with_signer(
            a.token_out_program.key(),
            TransferChecked {
                mint: a.token_out_mint.to_account_info(),
                from: token.to_account_info(),
                to: destination.to_account_info(),
                authority: vault.to_account_info(),
            },
            &[&seeds],
        ),
        amount,
        a.token_out_mint.decimals,
    )
}

/// Deposit input into the exact configured destination. Buys call with the refill
/// share of the net input, capped by the TVL refill deficit; sells call with the
/// full net managed input instead of burning.
pub(super) fn deposit_destination<'info>(
    a: &Execution<'_, 'info>,
    input: &InterfaceAccount<'info, TokenAccount>,
    input_authority: &AccountInfo<'info>,
    input_seeds: Option<&[&[&[u8]]]>,
    amount: u64,
) -> Result<()> {
    deposit_input(
        a,
        a.custody.destination_vault.as_ref(),
        a.custody.destination_token_in.as_ref(),
        input,
        input_authority,
        input_seeds,
        amount,
    )
}

/// Deposit the retained haircut share of a Prop AMM sell into the offer's Haircut vault.
pub(super) fn deposit_haircut<'info>(
    a: &Execution<'_, 'info>,
    input: &InterfaceAccount<'info, TokenAccount>,
    input_authority: &AccountInfo<'info>,
    input_seeds: Option<&[&[&[u8]]]>,
    amount: u64,
) -> Result<()> {
    deposit_input(
        a,
        a.custody.haircut_vault.as_ref(),
        a.custody.haircut_token_in.as_ref(),
        input,
        input_authority,
        input_seeds,
        amount,
    )
}

/// Transfer input-mint tokens into a validated vault's canonical ATA, creating it at
/// the user's expense on first use.
fn deposit_input<'info>(
    a: &Execution<'_, 'info>,
    vault: Option<&UncheckedAccount<'info>>,
    token: Option<&UncheckedAccount<'info>>,
    input: &InterfaceAccount<'info, TokenAccount>,
    input_authority: &AccountInfo<'info>,
    input_seeds: Option<&[&[&[u8]]]>,
    amount: u64,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    let vault = vault.ok_or(OnreError::LiquidityVaultRequired)?;
    let token = token.ok_or(OnreError::InvalidConfigurableVaultTokenAccount)?;
    if *token.owner == System::id() {
        anchor_spl::associated_token::create_idempotent(CpiContext::new(
            a.associated_token_program.key(),
            anchor_spl::associated_token::Create {
                payer: a.payer.clone(),
                associated_token: token.to_account_info(),
                authority: vault.to_account_info(),
                mint: a.token_in_mint.to_account_info(),
                system_program: a.system_program.to_account_info(),
                token_program: a.token_in_program.to_account_info(),
            },
        ))?;
    }
    token_interface::transfer_checked(
        CpiContext::new_with_signer(
            a.token_in_program.key(),
            TransferChecked {
                mint: a.token_in_mint.to_account_info(),
                from: input.to_account_info(),
                to: token.to_account_info(),
                authority: input_authority.clone(),
            },
            input_seeds.unwrap_or(&[]),
        ),
        amount,
        a.token_in_mint.decimals,
    )
}

/// The configured Haircut vault must be supplied exactly, with its canonical
/// input-mint ATA; offers without one must omit both accounts.
pub(super) fn validate_haircut(program_id: &Pubkey, a: &Execution) -> Result<()> {
    let (vault, token) = (
        a.custody.haircut_vault.as_ref(),
        a.custody.haircut_token_in.as_ref(),
    );
    let Some(reference) = a.config.offer_config.haircut_vault() else {
        require!(
            vault.is_none() && token.is_none(),
            OnreError::UnexpectedHaircutVault
        );
        return Ok(());
    };
    let vault = vault.ok_or(OnreError::HaircutVaultRequired)?;
    require_keys_eq!(vault.key(), reference, OnreError::InvalidConfigurableVault);
    require_keys_eq!(
        *vault.owner,
        *program_id,
        OnreError::InvalidConfigurableVault
    );
    let token = token.ok_or(OnreError::InvalidConfigurableVaultTokenAccount)?;
    require_keys_eq!(
        token.key(),
        get_associated_token_address_with_program_id(
            &reference,
            &a.token_in_mint.key(),
            &a.token_in_program.key()
        ),
        OnreError::InvalidConfigurableVaultTokenAccount
    );
    Ok(())
}

use crate::constants::seeds;
use crate::instructions::buffer::{
    __client_accounts_buffer_accrual_accounts, __cpi_client_accounts_buffer_accrual_accounts,
    accounts::BufferAccrualAccountsBumps,
    accrue_buffer::{accrue_buffer_from_accounts, store_buffer_post_supply},
    modular_accrual::{self, BufferContext},
    BufferAccrualAccounts,
};
use crate::instructions::market_info::{
    load_main_offer, refresh_market_stats_pda, refresh_modular_market_stats,
};
use crate::instructions::offer::offer_utils::should_accrue_onyc_mint;
use crate::instructions::Offer;
use crate::model::{
    seeds::{MANAGED_TOKEN, SUPPLY_EXCLUSIONS},
    ManagedTokenConfig, ManagedTokenSupplyExclusions, Pricer,
};
use crate::state::{CirculatingSupplyExcludedAccounts, CirculatingSupplyExcludedBalance, State};
use crate::utils::token_utils::mint_tokens;
use crate::utils::{load_optional_pda_account, load_or_init_pda_account, store_pda_account};
use crate::OnreError;
use anchor_lang::{prelude::*, solana_program::program_option::COption};
use anchor_spl::associated_token::{get_associated_token_address_with_program_id, AssociatedToken};
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

/// Event emitted when ONyc tokens are successfully minted to the boss account
///
/// Provides transparency for tracking token minting operations performed by the boss.
#[event]
pub struct OnycTokensMintedEvent {
    /// The ONyc mint from which tokens were minted
    pub onyc_mint: Pubkey,
    /// The boss account that received the newly minted tokens
    pub boss: Pubkey,
    /// The amount of tokens minted in base units
    pub amount: u64,
}

/// Account structure for minting ONyc tokens to the boss
///
/// This struct defines the accounts required for the boss to mint new ONyc tokens
/// to their own account. Requires program mint authority and boss authorization.
#[derive(Accounts)]
pub struct MintTo<'info> {
    /// The program state account containing boss and ONyc mint validation
    #[account(
        seeds = [seeds::STATE],
        bump = state.bump,
        has_one = boss,
        has_one = onyc_mint,
        constraint = !state.is_killed @ crate::OnreError::KillSwitchActivated,
        constraint = state.main_offer != Pubkey::default() @ crate::OnreError::InvalidMainOffer
    )]
    pub state: Box<Account<'info, State>>,

    /// The boss authorized to perform minting operations
    ///
    /// Must be the boss stored in the program state and pay for any
    /// account creation if the token account doesn't exist.
    #[account(mut)]
    pub boss: Signer<'info>,

    /// The ONyc token mint account for minting new tokens
    ///
    /// Must match the ONyc mint stored in program state and be mutable
    /// to allow supply updates during minting.
    #[account(mut)]
    pub onyc_mint: Box<InterfaceAccount<'info, Mint>>,

    /// The boss's ONyc token account to receive minted tokens
    ///
    /// If the account doesn't exist, it will be created automatically
    /// as an Associated Token Account with the boss as the authority.
    #[account(
        init_if_needed,
        payer = boss,
        associated_token::mint = onyc_mint,
        associated_token::authority = boss,
        associated_token::token_program = token_program
    )]
    pub boss_onyc_account: Box<InterfaceAccount<'info, TokenAccount>>,

    /// Program-derived account that serves as the mint authority
    ///
    /// This PDA must be the current mint authority for the ONyc token.
    /// Validated to ensure the program has permission to mint tokens.
    /// CHECK: PDA derivation is validated by seeds constraint
    /// CHECK: PDA derivation is validated by seeds constraint and mint authority constraint.
    /// Before the ONyc BUFFER switch it must be the direct mint authority; after it,
    /// the configured program minter (direct or mint multisig) is checked in the handler.
    #[account(
        seeds = [seeds::MINT_AUTHORITY],
        constraint = !state.onyc_legacy_buffer_active()
            || onyc_mint.mint_authority == COption::Some(mint_authority.key())
            @ crate::OnreError::NoMintAuthority,
        bump
    )]
    pub mint_authority: UncheckedAccount<'info>,

    /// SPL Token program for minting operations
    pub token_program: Interface<'info, TokenInterface>,

    /// Associated Token Program for automatic token account creation
    pub associated_token_program: Program<'info, AssociatedToken>,

    /// System program required for account creation and rent payment
    pub system_program: Program<'info, System>,

    /// CHECK: Parsed and validated against `state.main_offer` in instruction logic.
    pub main_offer: UncheckedAccount<'info>,

    pub buffer_accounts: BufferAccrualAccounts<'info>,

    /// CHECK: Validated and optionally initialized in instruction logic.
    #[account(mut)]
    pub market_stats: UncheckedAccount<'info>,

    /// CHECK: Canonical legacy exclusion cache; parsed when adjusted or read.
    #[account(mut, seeds = [seeds::CIRCULATING_SUPPLY_EXCLUDED_BALANCE], bump)]
    pub circulating_supply_excluded_balance: UncheckedAccount<'info>,

    // Per-mint BUFFER and stats accounts are used after the switch.
    /// ONyc's `ManagedTokenConfig`: per-mint caps and the configured mint multisig.
    #[account(
        seeds = [MANAGED_TOKEN, onyc_mint.key().as_ref()],
        bump = managed_token.bump,
    )]
    pub managed_token: Option<Box<Account<'info, ManagedTokenConfig>>>,

    /// CHECK: Required exactly when `ManagedTokenConfig::mint_multisig` is set and must
    /// equal it. See `utils::program_minter`.
    pub mint_multisig: Option<UncheckedAccount<'info>>,

    /// CHECK: Handler validates the canonical `["buffer", onyc_mint]` identity,
    /// owner, discriminator and embedded mint.
    #[account(mut)]
    pub per_mint_buffer_state: Option<UncheckedAccount<'info>>,

    /// Canonical USD instance-zero Pricer driving the per-mint BUFFER.
    pub buffer_pricer: Option<Box<Account<'info, Pricer>>>,

    /// CHECK: Handler validates the per-mint BUFFER's reserve ATA.
    #[account(mut)]
    pub per_mint_reserve_token: Option<UncheckedAccount<'info>>,

    /// CHECK: Handler validates the per-mint BUFFER's management-fee ATA.
    #[account(mut)]
    pub per_mint_management_token: Option<UncheckedAccount<'info>>,

    /// CHECK: Handler validates the per-mint BUFFER's performance-fee ATA.
    #[account(mut)]
    pub per_mint_performance_token: Option<UncheckedAccount<'info>>,

    /// CHECK: ONyc's selected `ManagedTokenConfig::market_stats`, validated by the
    /// refresh; `None` when nothing or the legacy singleton is selected.
    #[account(mut)]
    pub managed_market_stats: Option<UncheckedAccount<'info>>,

    /// CHECK: Canonical per-mint exclusion cache; it may be uninitialized before the switch.
    #[account(mut, seeds = [SUPPLY_EXCLUSIONS, onyc_mint.key().as_ref()], bump)]
    pub supply_exclusions: UncheckedAccount<'info>,

    /// CHECK: Canonical legacy owner list, required before the switch even if uninitialized.
    #[account(seeds = [seeds::CIRCULATING_SUPPLY_EXCLUDED_ACCOUNTS], bump)]
    pub legacy_excluded_accounts: Option<UncheckedAccount<'info>>,
}

impl<'info> MintTo<'info> {
    /// The per-mint ONyc BUFFER accounts; all of them are required after the switch.
    fn per_mint_buffer(&self) -> Result<BufferContext<'_, 'info>> {
        let (
            Some(managed_token),
            Some(buffer_state),
            Some(buffer_pricer),
            Some(reserve_token),
            Some(management_token),
            Some(performance_token),
        ) = (
            self.managed_token.as_deref(),
            self.per_mint_buffer_state.as_ref(),
            self.buffer_pricer.as_deref(),
            self.per_mint_reserve_token.as_ref(),
            self.per_mint_management_token.as_ref(),
            self.per_mint_performance_token.as_ref(),
        )
        else {
            return err!(crate::OnreError::PerMintBufferAccountsRequired);
        };
        Ok(BufferContext {
            state: &self.state,
            managed_mint: &self.onyc_mint,
            managed_program: &self.token_program,
            buffer_state,
            buffer_pricer: Some(buffer_pricer),
            reserve_token,
            management_token,
            performance_token,
            mint_authority: &self.mint_authority,
            configured_mint_multisig: managed_token.mint_multisig(),
            mint_multisig: self.mint_multisig.as_ref(),
        })
    }

    /// Apply known mint deltas. Keep the time and slot of the last full refresh.
    fn update_supply_exclusions(
        &self,
        program_id: &Pubkey,
        boss_amount: u64,
        buffer_amounts: [u64; 3],
        legacy_balance_bump: u8,
    ) -> Result<()> {
        let legacy_active = self.state.onyc_legacy_buffer_active();
        let buffer_accounts = if legacy_active {
            [
                self.buffer_accounts.reserve_vault_onyc_account_info(),
                self.buffer_accounts
                    .management_fee_vault_onyc_account_info(),
                self.buffer_accounts
                    .performance_fee_vault_onyc_account_info(),
            ]
        } else {
            let buffer = self.per_mint_buffer()?;
            [
                buffer.reserve_token.to_account_info(),
                buffer.management_token.to_account_info(),
                buffer.performance_token.to_account_info(),
            ]
        };
        let mints = [
            (self.boss_onyc_account.to_account_info(), boss_amount),
            (buffer_accounts[0].clone(), buffer_amounts[0]),
            (buffer_accounts[1].clone(), buffer_amounts[1]),
            (buffer_accounts[2].clone(), buffer_amounts[2]),
        ];

        let modular_delta = self.update_modular_exclusion_cache(program_id, &mints)?;
        let legacy_account = self.circulating_supply_excluded_balance.to_account_info();
        let uninitialized = legacy_account.data_is_empty();
        let amount = if legacy_active {
            let Some(excluded) = self.load_legacy_excluded_accounts(program_id)? else {
                return Ok(());
            };
            if uninitialized {
                if excluded
                    .owners
                    .iter()
                    .all(|owner| *owner == Pubkey::default())
                {
                    return Ok(());
                }
                // Initialization must establish a complete baseline, including
                // excluded accounts that received nothing in the current mint.
                self.initial_legacy_excluded_balance(&excluded, &mints)?
            } else {
                self.legacy_exclusion_delta(&excluded, &mints)?
            }
        } else {
            // Modular configuration initializes this cache and governs membership
            // after the switch.
            if modular_delta == 0 {
                return Ok(());
            }
            require!(
                !uninitialized,
                OnreError::InvalidCirculatingSupplyExcludedBalanceData
            );
            modular_delta
        };
        if amount == 0 && !uninitialized {
            return Ok(());
        }
        let mut legacy = load_or_init_pda_account::<CirculatingSupplyExcludedBalance>(
            &legacy_account,
            &self.boss.to_account_info(),
            &self.system_program.to_account_info(),
            program_id,
            legacy_balance_bump,
        )?;
        legacy.amount = legacy
            .amount
            .checked_add(amount)
            .ok_or(OnreError::MathOverflow)?;
        store_pda_account(&legacy_account, &legacy)
    }

    fn update_modular_exclusion_cache(
        &self,
        program_id: &Pubkey,
        mints: &[(AccountInfo<'info>, u64)],
    ) -> Result<u64> {
        let modular_account = self.supply_exclusions.to_account_info();
        let Some(mut cache) = load_optional_pda_account::<ManagedTokenSupplyExclusions>(
            &modular_account,
            program_id,
            OnreError::InvalidCirculatingSupplyExcludedBalanceOwner.into(),
            OnreError::InvalidCirculatingSupplyExcludedBalanceData.into(),
        )?
        else {
            require!(
                self.state.onyc_legacy_buffer_active(),
                OnreError::SupplyExclusionsRequired
            );
            return Ok(0);
        };
        let delta = mints
            .iter()
            .filter(|(account, _)| cache.active().contains(account.key))
            .try_fold(0_u64, |total, (_, amount)| {
                total.checked_add(*amount).ok_or(OnreError::MathOverflow)
            })?;
        if delta != 0 {
            cache.excluded_amount = cache
                .excluded_amount
                .checked_add(delta)
                .ok_or(OnreError::MathOverflow)?;
            store_pda_account(&modular_account, &cache)?;
        }
        Ok(delta)
    }

    fn load_legacy_excluded_accounts(
        &self,
        program_id: &Pubkey,
    ) -> Result<Option<CirculatingSupplyExcludedAccounts>> {
        let accounts = self
            .legacy_excluded_accounts
            .as_ref()
            .ok_or(OnreError::InvalidCirculatingSupplyExcludedAccounts)?;
        load_optional_pda_account(
            &accounts.to_account_info(),
            program_id,
            OnreError::InvalidCirculatingSupplyExcludedAccounts.into(),
            OnreError::InvalidCirculatingSupplyExcludedAccounts.into(),
        )
    }

    fn legacy_exclusion_delta(
        &self,
        excluded: &CirculatingSupplyExcludedAccounts,
        mints: &[(AccountInfo<'info>, u64)],
    ) -> Result<u64> {
        let mut delta = 0_u64;
        for (destination, amount) in mints.iter().filter(|(_, amount)| *amount != 0) {
            // The token program has minted only into validated ATAs.
            let token = TokenAccount::try_deserialize(&mut &destination.try_borrow_data()?[..])?;
            if excluded.owners.contains(&token.owner) {
                delta = delta.checked_add(*amount).ok_or(OnreError::MathOverflow)?;
            }
        }
        Ok(delta)
    }

    fn initial_legacy_excluded_balance(
        &self,
        excluded: &CirculatingSupplyExcludedAccounts,
        mints: &[(AccountInfo<'info>, u64)],
    ) -> Result<u64> {
        let mint = self.onyc_mint.key();
        let token_program = self.token_program.key();
        let mut total = 0_u64;
        for (index, owner) in excluded.owners.iter().enumerate() {
            if *owner == Pubkey::default() {
                continue;
            }
            require!(
                !excluded.owners[..index].contains(owner),
                OnreError::DuplicateExcludedAccountOwner
            );
            let expected =
                get_associated_token_address_with_program_id(owner, &mint, &token_program);
            let (account, _) = mints
                .iter()
                .find(|(account, _)| account.key == &expected)
                .ok_or(OnreError::MissingExcludedTokenAccount)?;
            if account.data_is_empty() && *account.owner == System::id() {
                continue;
            }
            require_keys_eq!(
                *account.owner,
                token_program,
                OnreError::InvalidExcludedTokenAccount
            );
            let token = TokenAccount::try_deserialize(&mut &account.try_borrow_data()?[..])?;
            require_keys_eq!(token.mint, mint, OnreError::InvalidExcludedTokenAccount);
            require_keys_eq!(token.owner, *owner, OnreError::InvalidExcludedTokenAccount);
            total = total
                .checked_add(token.amount)
                .ok_or(OnreError::MathOverflow)?;
        }
        Ok(total)
    }
}

/// Mints new ONyc tokens directly to the boss's account
///
/// This instruction allows the boss to create new ONyc tokens and add them to their
/// own token account. The operation requires the program to have mint authority for
/// the ONyc token, which must be transferred via `transfer_mint_authority_to_program`.
///
/// The boss's token account is created automatically if it doesn't exist. The minting
/// operation increases the total supply of ONyc tokens and emits an event for tracking.
/// `state.main_offer` must be configured, and the matching offer account must be supplied.
///
/// The mint first accrues the active ONyc BUFFER. Before
/// `switch_onyc_buffer_to_per_mint` that is the legacy singleton, under the `State`
/// caps, minting directly with the program PDA. After it, `mint_to` mints like the
/// modular paths: it accrues the per-mint `["buffer", onyc_mint]` BUFFER, mints
/// under ONyc's `ManagedTokenConfig` caps with the configured program minter, and
/// refreshes market stats from the canonical Pricer, so it keeps working after the
/// legacy offers' vectors are deleted.
/// Mints into excluded boss and BUFFER ATAs increase the relevant cached excluded
/// balances before market stats are refreshed. The BUFFER baseline uses total supply.
///
/// # Arguments
/// * `ctx` - The instruction context containing validated accounts
/// * `amount` - The amount of ONyc tokens to mint in base units
///
/// # Returns
/// * `Ok(())` - If minting completes successfully
/// * `Err(crate::OnreError::NoMintAuthority)` - If program lacks mint authority
/// * `Err(_)` - If token minting operation fails
///
/// # Access Control
/// - Only the boss can call this instruction
/// - Program must have mint authority for the ONyc token
/// - Boss account must match the one stored in program state
///
/// # Events
/// * `OnycTokensMintedEvent` - Emitted on successful minting with details
pub fn mint_to(mut ctx: Context<MintTo>, amount: u64) -> Result<()> {
    if ctx.accounts.state.onyc_legacy_buffer_active() {
        let offer = load_main_offer(
            ctx.program_id,
            &ctx.accounts.main_offer.to_account_info(),
            &ctx.accounts.state,
        )?;
        let buffer_amounts = mint_with_legacy_buffer(&mut ctx, &offer, amount)?;
        ctx.accounts.onyc_mint.reload()?;
        let a = &ctx.accounts;
        a.update_supply_exclusions(
            ctx.program_id,
            amount,
            buffer_amounts,
            ctx.bumps.circulating_supply_excluded_balance,
        )?;
        refresh_market_stats_pda(
            &offer,
            &a.onyc_mint,
            &a.circulating_supply_excluded_balance.to_account_info(),
            &a.market_stats.to_account_info(),
            &a.boss.to_account_info(),
            &a.system_program.to_account_info(),
            ctx.program_id,
        )?;
    } else {
        let buffer_amounts = mint_with_per_mint_buffer(&mut ctx, amount)?;
        ctx.accounts.update_supply_exclusions(
            ctx.program_id,
            amount,
            buffer_amounts,
            ctx.bumps.circulating_supply_excluded_balance,
        )?;
        refresh_per_mint_market_stats(&ctx)?;
    }

    msg!("Minted {} ONyc tokens to boss account", amount);

    // Emit event for transparency and off-chain tracking
    emit!(OnycTokensMintedEvent {
        onyc_mint: ctx.accounts.onyc_mint.key(),
        boss: ctx.accounts.boss.key(),
        amount,
    });

    Ok(())
}

/// Before the switch: accrue the legacy singleton (when initialized and the program
/// controls the mint), mint, then store the post-mint supply on the singleton.
fn mint_with_legacy_buffer<'a, 'info>(
    ctx: &mut Context<'a, MintTo<'info>>,
    offer: &Offer,
    amount: u64,
) -> Result<[u64; 3]> {
    let buffer_is_initialized = ctx
        .accounts
        .buffer_accounts
        .check_is_initialized(ctx.program_id)?;
    let should_accrue = should_accrue_onyc_mint(
        &ctx.accounts.state,
        &ctx.accounts.onyc_mint,
        buffer_is_initialized,
        &ctx.accounts.mint_authority.to_account_info(),
    );
    let accrual = if should_accrue {
        Some(accrue_buffer_from_accounts(
            ctx.program_id,
            &ctx.accounts.state,
            &ctx.accounts.buffer_accounts,
            offer,
            &ctx.accounts.onyc_mint,
            ctx.accounts.mint_authority.to_account_info(),
            ctx.bumps.mint_authority,
            &ctx.accounts.token_program,
        )?)
    } else {
        None
    };

    if accrual.is_some() {
        ctx.accounts.onyc_mint.reload()?;
    }

    let mint_authority_seeds = &[seeds::MINT_AUTHORITY, &[ctx.bumps.mint_authority]];
    let mint_authority_signer_seeds = &[mint_authority_seeds.as_slice()];
    mint_tokens(
        &ctx.accounts.token_program,
        &ctx.accounts.onyc_mint,
        &ctx.accounts.boss_onyc_account.to_account_info(),
        &ctx.accounts.mint_authority.to_account_info(),
        mint_authority_signer_seeds,
        amount,
        ctx.accounts.state.max_supply,
        ctx.accounts.state.max_mint_amount,
    )?;

    if let Some(accrual) = accrual {
        let post_mint_supply = accrual
            .post_accrual_supply
            .checked_add(amount)
            .ok_or(crate::OnreError::MathOverflow)?;
        store_buffer_post_supply(
            &ctx.accounts.buffer_accounts,
            post_mint_supply,
            accrual.timestamp,
        )?;
        return Ok([
            accrual.reserve_mint_amount,
            accrual.management_fee_mint_amount,
            accrual.performance_fee_mint_amount,
        ]);
    }
    Ok([0; 3])
}

/// After the switch: accrue the per-mint BUFFER up to now, mint with the configured
/// program minter under the per-mint caps, then move the BUFFER's supply baseline to
/// the post-mint supply so the minted amount does not accrue for the past interval.
fn mint_with_per_mint_buffer<'a, 'info>(
    ctx: &mut Context<'a, MintTo<'info>>,
    amount: u64,
) -> Result<[u64; 3]> {
    let now = Clock::get()?.unix_timestamp;
    let bump = ctx.bumps.mint_authority;
    let (max_supply, max_mint) = ctx
        .accounts
        .managed_token
        .as_ref()
        .ok_or(crate::OnreError::PerMintBufferAccountsRequired)?
        .mint_limits();
    let accrued = modular_accrual::accrue_with_mint_amounts(
        ctx.program_id,
        &ctx.accounts.per_mint_buffer()?,
        bump,
        now,
        max_supply,
        max_mint,
    )?;
    ctx.accounts.onyc_mint.reload()?;

    {
        let a = &ctx.accounts;
        a.per_mint_buffer()?.minter(bump)?.mint(
            &a.token_program,
            &a.onyc_mint,
            &a.boss_onyc_account.to_account_info(),
            amount,
            max_supply,
            max_mint,
        )?;
    }
    ctx.accounts.onyc_mint.reload()?;

    if accrued.is_some() {
        modular_accrual::store_post_supply(ctx.program_id, &ctx.accounts.per_mint_buffer()?, now)?;
    }
    Ok(accrued.unwrap_or_default())
}

/// After the switch: report like the modular paths, from the canonical Pricer and
/// ONyc's per-mint supply exclusions, so `mint_to` no longer needs the main offer's
/// vectors (deleted once the legacy offers are retired).
fn refresh_per_mint_market_stats<'a, 'info>(ctx: &Context<'a, MintTo<'info>>) -> Result<()> {
    let a = &ctx.accounts;
    let managed_token = a
        .managed_token
        .as_deref()
        .ok_or(OnreError::PerMintBufferAccountsRequired)?;
    let legacy = a.market_stats.to_account_info();
    // An unselected (or singleton) selection never reads this account.
    let selected = a
        .managed_market_stats
        .as_ref()
        .map_or_else(|| legacy.clone(), |account| account.to_account_info());
    let payer = a.boss.to_account_info();
    let system_program = a.system_program.to_account_info();
    refresh_modular_market_stats(
        ctx.program_id,
        &a.state,
        managed_token,
        &a.onyc_mint,
        &a.supply_exclusions.to_account_info(),
        &selected,
        Some(&legacy),
        Some((&payer, &system_program)),
        || modular_accrual::canonical_market_valuation(ctx.program_id, &a.per_mint_buffer()?),
    )
}

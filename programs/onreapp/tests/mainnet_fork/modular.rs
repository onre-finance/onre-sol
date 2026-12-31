//! The modular system on the mainnet fork: addresses, instructions, and the steps of
//! `docs/MODULAR_TRANSITION_CHECKLIST.md` as functions, so tests can run them in
//! order, out of order, or as somebody who must not be able to.
use super::*;
use anchor_lang::{InstructionData, ToAccountMetas};
pub use onreapp::instructions::BridgeSupplyChange;
use onreapp::instructions::{PropAmmPairState, RedemptionOffer};
use onreapp::state::CirculatingSupplyExcludedAccounts;
use onreapp::{accounts, instruction, model::*, utils::ApprovalMessage};
use solana_program::program_pack::Pack;
use spl_token_2022::{instruction::AuthorityType, state::Multisig};

pub fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &PROGRAM_ID).0
}

pub fn ix(accounts: impl ToAccountMetas, data: impl InstructionData) -> Instruction {
    Instruction {
        program_id: PROGRAM_ID,
        accounts: accounts.to_account_metas(None),
        data: data.data(),
    }
}

// ---------------------------------------------------------------- addresses

pub fn managed(mint: &Pubkey) -> Pubkey {
    pda(&[b"managed_token", mint.as_ref()])
}

/// A USD Pricer of `mint`. Instance 0 is the token-wide one.
pub fn pricer_at(mint: &Pubkey, instance: u64) -> Pubkey {
    pda(&[b"pricer", mint.as_ref(), &[0], &instance.to_le_bytes()])
}

pub fn pricer() -> Pubkey {
    pricer_at(&ONYC, 0)
}

pub fn exclusions(mint: &Pubkey) -> Pubkey {
    pda(&[b"supply_exclusions", mint.as_ref()])
}

pub fn quoter_at(kind: QuoterKind, instance: u64) -> Pubkey {
    pda(&[b"quoter", &[kind as u8], &instance.to_le_bytes()])
}

pub fn quoter(kind: QuoterKind) -> Pubkey {
    quoter_at(kind, 0)
}

pub fn prop_amm_of(quoter: &Pubkey) -> Pubkey {
    pda(&[b"prop_amm", quoter.as_ref()])
}

pub fn prop_amm() -> Pubkey {
    prop_amm_of(&quoter(QuoterKind::PropAmm))
}

pub fn vault(kind: VaultKind, instance: u64) -> Pubkey {
    pda(&[b"vault", &[kind as u8], &instance.to_le_bytes()])
}

pub fn fee_vault() -> Pubkey {
    vault(VaultKind::Fee, 0)
}

pub fn proceeds_vault() -> Pubkey {
    vault(VaultKind::Proceeds, 0)
}

pub fn haircut_vault() -> Pubkey {
    vault(VaultKind::Haircut, 0)
}

/// One Liquidity vault per asset, because the legacy refill targets are per asset.
pub fn liquidity_vault(asset: &Pubkey) -> Pubkey {
    vault(VaultKind::Liquidity, if *asset == USDC { 0 } else { 1 })
}

/// One FeeConfig per input decimals and rate.
pub fn fee_instance(decimals: u8, basis_points: u16) -> u64 {
    decimals as u64 * 100_000 + basis_points as u64
}

// The Prop AMM sell has a different fee floor from NAV redemptions at the same rate.
const PROP_AMM_SELL_FEE_INSTANCE: u64 = u64::MAX;

pub fn fee_config(instance: u64) -> Pubkey {
    pda(&[b"fee_config", &instance.to_le_bytes()])
}

pub fn offer_config(token_in: &Pubkey, token_out: &Pubkey, instance: u64) -> Pubkey {
    pda(&[
        b"offer_config",
        token_in.as_ref(),
        token_out.as_ref(),
        &instance.to_le_bytes(),
    ])
}

pub fn buffer(mint: &Pubkey) -> Pubkey {
    pda(&[b"buffer", mint.as_ref()])
}

/// Reserve, management-fee and performance-fee vault authorities of a per-mint BUFFER.
pub fn buffer_vaults(mint: &Pubkey) -> [Pubkey; 3] {
    [
        pda(&[b"buffer_reserve", mint.as_ref()]),
        pda(&[b"buffer_management", mint.as_ref()]),
        pda(&[b"buffer_performance", mint.as_ref()]),
    ]
}

pub fn buffer_tokens(mint: &Pubkey) -> [Pubkey; 3] {
    buffer_vaults(mint).map(|owner| ata(&owner, mint))
}

/// ONyc accounts of the legacy singleton BUFFER: reserve, management, performance.
pub fn legacy_buffer_tokens() -> [Pubkey; 3] {
    [
        find_reserve_vault_authority_pda().0,
        find_management_fee_vault_pda().0,
        find_performance_fee_vault_pda().0,
    ]
    .map(|owner| ata(&owner, &ONYC))
}

pub fn legacy_stats() -> Pubkey {
    find_market_stats_pda().0
}

pub fn per_mint_stats(mint: &Pubkey) -> Pubkey {
    pda(&[b"market_stats", mint.as_ref()])
}

pub fn whitelist_entry(offer: &Pubkey, user: &Pubkey) -> Pubkey {
    pda(&[b"whitelist", offer.as_ref(), user.as_ref()])
}

pub fn request(offer: &Pubkey, user: &Pubkey, id: u64) -> Pubkey {
    pda(&[
        b"fulfillment_request",
        offer.as_ref(),
        user.as_ref(),
        &id.to_le_bytes(),
    ])
}

/// The modular offers that mirror what runs on mainnet today.
pub mod offers {
    use super::*;

    /// Permissionless buy at NAV: the mirror of `take_offer_permissionless_v2`.
    pub fn buy(asset: &Pubkey) -> Pubkey {
        offer_config(asset, &ONYC, 1)
    }
    /// Approved buy at NAV: the mirror of `take_offer_v2` with an approval.
    pub fn buy_approved(asset: &Pubkey) -> Pubkey {
        offer_config(asset, &ONYC, 0)
    }
    /// Buy at NAV for wallets on the offer's whitelist.
    pub fn buy_whitelisted(asset: &Pubkey) -> Pubkey {
        offer_config(asset, &ONYC, 20)
    }
    /// Worker-filled sell at NAV: the mirror of the legacy redemption requests.
    pub fn redeem(asset: &Pubkey) -> Pubkey {
        offer_config(&ONYC, asset, 3)
    }
    /// Prop AMM buy: the mirror of `open_swap_buy`.
    pub fn amm_buy() -> Pubkey {
        offer_config(&USDG, &ONYC, 10)
    }
    /// Prop AMM sell: the mirror of `open_swap_sell`.
    pub fn amm_sell() -> Pubkey {
        offer_config(&ONYC, &USDG, 11)
    }
}

// ------------------------------------------------------------- instructions

pub fn register(boss: &Pubkey, mint: &Pubkey) -> Instruction {
    ix(
        accounts::RegisterManagedToken {
            managed_mint: *mint,
            managed_token: managed(mint),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::RegisterManagedToken {},
    )
}

pub fn unregister(boss: &Pubkey, mint: &Pubkey) -> Instruction {
    ix(
        accounts::UnregisterManagedToken {
            managed_token: managed(mint),
            buffer_state: buffer(mint),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::UnregisterManagedToken {},
    )
}

pub fn set_mint_limits(boss: &Pubkey, max_supply: u64, max_mint_amount: u64) -> Instruction {
    ix(
        accounts::SetManagedTokenMintLimits {
            managed_token: managed(&ONYC),
            managed_mint: ONYC,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetManagedTokenMintLimits {
            max_supply,
            max_mint_amount,
        },
    )
}

pub fn set_managed_token_enabled(boss: &Pubkey, enabled: bool) -> Instruction {
    set_managed_token_enabled_of(boss, &ONYC, enabled)
}

pub fn set_managed_token_enabled_of(boss: &Pubkey, mint: &Pubkey, enabled: bool) -> Instruction {
    ix(
        accounts::SetManagedTokenEnabled {
            managed_token: managed(mint),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetManagedTokenEnabled { enabled },
    )
}

pub fn create_pricer(boss: &Pubkey, mint: &Pubkey, instance: u64) -> Instruction {
    ix(
        accounts::CreatePricer {
            managed_token: managed(mint),
            pricer: pricer_at(mint, instance),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreatePricer {
            instance_id: instance,
            denomination: PricingDenomination::Usd,
        },
    )
}

pub fn sync_pricer(boss: &Pubkey) -> Instruction {
    sync_pricer_from(boss, &main_offer())
}

pub fn sync_pricer_from(boss: &Pubkey, offer: &Pubkey) -> Instruction {
    ix(
        accounts::SyncOnycPricerFromMainOffer {
            pricer: pricer(),
            main_offer: *offer,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SyncOnycPricerFromMainOffer {},
    )
}

pub fn add_pricer_vector(boss: &Pubkey, pricer: &Pubkey, vector: PricingVector) -> Instruction {
    ix(
        accounts::AddPricerVector {
            pricer: *pricer,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::AddPricerVector { vector },
    )
}

pub fn delete_pricer_vector(boss: &Pubkey, pricer: &Pubkey, start_time: u64) -> Instruction {
    ix(
        accounts::DeletePricerVector {
            pricer: *pricer,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::DeletePricerVector {
            vector_start_time: start_time,
        },
    )
}

pub fn delete_all_pricer_vectors(boss: &Pubkey, pricer: &Pubkey) -> Instruction {
    ix(
        accounts::DeletePricerVector {
            pricer: *pricer,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::DeleteAllPricerVectors {},
    )
}

pub fn set_pricer_enabled(boss: &Pubkey, pricer: &Pubkey, enabled: bool) -> Instruction {
    ix(
        accounts::SetPricerEnabled {
            pricer: *pricer,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetPricerEnabled { enabled },
    )
}

/// Replaces ONyc's excluded token accounts; it writes the legacy cache as well.
pub fn set_exclusions(boss: &Pubkey, token_accounts: &[Pubkey]) -> Instruction {
    let mut instruction = ix(
        accounts::SetManagedTokenSupplyExclusions {
            managed_token: managed(&ONYC),
            managed_mint: ONYC,
            supply_exclusions: exclusions(&ONYC),
            legacy_excluded_balance: Some(find_circulating_supply_excluded_balance_pda().0),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::SetManagedTokenSupplyExclusions {},
    );
    instruction.accounts.extend(
        token_accounts
            .iter()
            .map(|account| AccountMeta::new_readonly(*account, false)),
    );
    instruction
}

pub fn refresh_exclusions(payer: &Pubkey, token_accounts: &[Pubkey]) -> Instruction {
    let mut instruction = ix(
        accounts::RefreshManagedTokenSupplyExclusions {
            state: find_state_pda().0,
            managed_mint: ONYC,
            supply_exclusions: exclusions(&ONYC),
            legacy_excluded_balance: Some(find_circulating_supply_excluded_balance_pda().0),
            payer: *payer,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::RefreshManagedTokenSupplyExclusions {},
    );
    instruction.accounts.extend(
        token_accounts
            .iter()
            .map(|account| AccountMeta::new_readonly(*account, false)),
    );
    instruction
}

pub fn select_stats(boss: &Pubkey, market_stats: &Pubkey) -> Instruction {
    ix(
        accounts::SetManagedTokenMarketStats {
            managed_token: managed(&ONYC),
            market_stats: *market_stats,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetManagedTokenMarketStats {},
    )
}

pub fn initialize_per_mint_stats(boss: &Pubkey) -> Instruction {
    ix(
        accounts::InitializeManagedTokenMarketStats {
            managed_token: managed(&ONYC),
            market_stats: per_mint_stats(&ONYC),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::InitializeManagedTokenMarketStats {},
    )
}

pub fn unset_stats(boss: &Pubkey) -> Instruction {
    ix(
        accounts::UnsetManagedTokenMarketStats {
            managed_token: managed(&ONYC),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::UnsetManagedTokenMarketStats {},
    )
}

/// The MarketStats account ONyc's modular instructions write.
pub fn selected_stats(fork: &Fork) -> Pubkey {
    fork.read::<ManagedTokenConfig>(&managed(&ONYC))
        .market_stats()
        .unwrap_or_else(legacy_stats)
}

pub fn refresh_stats(fork: &Fork, payer: &Pubkey) -> Instruction {
    refresh_stats_with(payer, &pricer(), &selected_stats(fork))
}

pub fn refresh_stats_with(payer: &Pubkey, pricer: &Pubkey, market_stats: &Pubkey) -> Instruction {
    ix(
        accounts::RefreshManagedTokenMarketStats {
            state: find_state_pda().0,
            managed_token: managed(&ONYC),
            managed_mint: ONYC,
            pricer: *pricer,
            market_stats: *market_stats,
            legacy_market_stats: Some(legacy_stats()),
            supply_exclusions: exclusions(&ONYC),
            payer: *payer,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::RefreshManagedTokenMarketStats {},
    )
}

pub fn initialize_buffer(boss: &Pubkey) -> Instruction {
    initialize_buffer_of(boss, &ONYC)
}

pub fn initialize_buffer_of(boss: &Pubkey, mint: &Pubkey) -> Instruction {
    let [reserve, management, performance] = buffer_vaults(mint);
    ix(
        accounts::InitializeManagedTokenBuffer {
            managed_token: managed(mint),
            managed_mint: *mint,
            pricer: pricer_at(mint, 0),
            buffer_state: buffer(mint),
            reserve_vault: reserve,
            management_fee_vault: management,
            performance_fee_vault: performance,
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::InitializeManagedTokenBuffer {},
    )
}

pub fn create_quoter(boss: &Pubkey, kind: QuoterKind) -> Instruction {
    create_quoter_at(boss, kind, 0)
}

pub fn create_quoter_at(boss: &Pubkey, kind: QuoterKind, instance: u64) -> Instruction {
    ix(
        accounts::CreateQuoter {
            quoter: quoter_at(kind, instance),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreateQuoter {
            kind,
            instance_id: instance,
        },
    )
}

pub fn set_quoter_enabled(boss: &Pubkey, kind: QuoterKind, enabled: bool) -> Instruction {
    ix(
        accounts::SetQuoterEnabled {
            quoter: quoter(kind),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetQuoterEnabled { enabled },
    )
}

pub fn create_vault(
    boss: &Pubkey,
    kind: VaultKind,
    instance: u64,
    destination: &Pubkey,
    refill_target_bps: u16,
    refill_share_bps: u16,
    hard_wall_target_bps: u16,
) -> Instruction {
    ix(
        accounts::CreateVaultConfig {
            vault: vault(kind, instance),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreateVaultConfig {
            kind,
            instance_id: instance,
            withdrawal_destination: *destination,
            refill_target_bps,
            refill_share_bps,
            hard_wall_target_bps,
        },
    )
}

pub fn update_vault(
    boss: &Pubkey,
    vault: &Pubkey,
    destination: &Pubkey,
    refill_target_bps: u16,
    refill_share_bps: u16,
    hard_wall_target_bps: u16,
) -> Instruction {
    ix(
        accounts::UpdateVaultConfig {
            vault: *vault,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::UpdateVaultConfig {
            withdrawal_destination: *destination,
            refill_target_bps,
            refill_share_bps,
            hard_wall_target_bps,
        },
    )
}

pub fn deposit_vault(
    depositor: &Pubkey,
    vault: &Pubkey,
    mint: &Pubkey,
    amount: u64,
) -> Instruction {
    ix(
        accounts::DepositVaultConfig {
            vault: *vault,
            mint: *mint,
            depositor_token_account: ata(depositor, mint),
            vault_token_account: ata(vault, mint),
            depositor: *depositor,
            state: find_state_pda().0,
            token_program: token_program(mint),
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::DepositVaultConfig { amount },
    )
}

/// A withdrawal to `destination`; the program accepts only the configured one.
pub fn withdraw_vault(
    caller: &Pubkey,
    vault: &Pubkey,
    mint: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    ix(
        accounts::WithdrawVaultConfig {
            vault: *vault,
            mint: *mint,
            vault_token_account: ata(vault, mint),
            destination: *destination,
            destination_token_account: ata(destination, mint),
            caller: *caller,
            state: find_state_pda().0,
            token_program: token_program(mint),
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::WithdrawVaultConfig { amount },
    )
}

pub fn create_fee_config(
    boss: &Pubkey,
    decimals: u8,
    basis_points: u16,
    minimum_fee_amount: u64,
) -> Instruction {
    create_fee_config_at(
        boss,
        fee_instance(decimals, basis_points),
        decimals,
        basis_points,
        minimum_fee_amount,
    )
}

fn create_fee_config_at(
    boss: &Pubkey,
    instance: u64,
    decimals: u8,
    basis_points: u16,
    minimum_fee_amount: u64,
) -> Instruction {
    ix(
        accounts::CreateFeeConfig {
            fee_vault: fee_vault(),
            fee_config: fee_config(instance),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreateFeeConfig {
            instance_id: instance,
            token_decimals: decimals,
            basis_points,
            minimum_fee_amount,
        },
    )
}

pub fn update_fee_config(
    boss: &Pubkey,
    fee_config: &Pubkey,
    basis_points: u16,
    minimum_fee_amount: u64,
) -> Instruction {
    ix(
        accounts::UpdateFeeConfig {
            fee_config: *fee_config,
            fee_vault: fee_vault(),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::UpdateFeeConfig {
            basis_points,
            minimum_fee_amount,
        },
    )
}

pub fn set_fee_config_enabled(boss: &Pubkey, fee_config: &Pubkey, enabled: bool) -> Instruction {
    ix(
        accounts::SetFeeConfigEnabled {
            fee_config: *fee_config,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetFeeConfigEnabled { enabled },
    )
}

pub fn create_prop_amm_state(boss: &Pubkey, config: PropAmmConfig) -> Instruction {
    create_prop_amm_state_for(boss, &quoter(QuoterKind::PropAmm), config)
}

pub fn create_prop_amm_state_for(
    boss: &Pubkey,
    quoter: &Pubkey,
    config: PropAmmConfig,
) -> Instruction {
    ix(
        accounts::CreatePropAmmState {
            quoter: *quoter,
            managed_token: managed(&ONYC),
            asset_mint: USDG,
            prop_amm_state: prop_amm_of(quoter),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreatePropAmmState { config },
    )
}

pub fn update_prop_amm_config(boss: &Pubkey, config: PropAmmConfig) -> Instruction {
    ix(
        accounts::UpdatePropAmmConfig {
            prop_amm_state: prop_amm(),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::UpdatePropAmmConfig { config },
    )
}

pub fn set_prop_amm_cadence_u0_max(boss: &Pubkey, cadence_u0_max_scaled: u32) -> Instruction {
    ix(
        accounts::SetPropAmmCadenceU0Max {
            prop_amm_state: prop_amm(),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetPropAmmCadenceU0Max {
            cadence_u0_max_scaled,
        },
    )
}

/// What an offer is made of. `create_offer` and `update_offer` take the same parts.
#[derive(Clone, Copy, Debug)]
pub struct OfferParts {
    pub token_in: Pubkey,
    pub token_out: Pubkey,
    pub instance: u64,
    pub access: OfferAccess,
    pub execution: OfferExecution,
    pub pricer: Pubkey,
    pub quoter: QuoterKind,
    pub fee_config: Pubkey,
    pub source: Option<Pubkey>,
    pub destination: Option<Pubkey>,
    pub haircut: Option<Pubkey>,
}

impl OfferParts {
    pub fn address(&self) -> Pubkey {
        offer_config(&self.token_in, &self.token_out, self.instance)
    }
    fn asset(&self) -> Pubkey {
        if self.token_in == ONYC {
            self.token_out
        } else {
            self.token_in
        }
    }
    fn prop_amm_state(&self) -> Option<Pubkey> {
        (self.quoter == QuoterKind::PropAmm).then(prop_amm)
    }
}

pub fn create_offer(boss: &Pubkey, parts: &OfferParts) -> Instruction {
    ix(
        accounts::CreateOfferConfig {
            token_in_mint: parts.token_in,
            token_out_mint: parts.token_out,
            managed_token: managed(&ONYC),
            asset_managed_registration: managed(&parts.asset()),
            pricer: parts.pricer,
            quoter: quoter(parts.quoter),
            prop_amm_state: parts.prop_amm_state(),
            fee_config: parts.fee_config,
            proceeds_vault: proceeds_vault(),
            source_vault: parts.source,
            destination_vault: parts.destination,
            haircut_vault: parts.haircut,
            offer_config: parts.address(),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreateOfferConfig {
            instance_id: parts.instance,
            access: parts.access,
            execution: parts.execution,
        },
    )
}

pub fn update_offer(boss: &Pubkey, parts: &OfferParts) -> Instruction {
    ix(
        accounts::UpdateOfferConfig {
            offer_config: parts.address(),
            pricer: parts.pricer,
            quoter: quoter(parts.quoter),
            prop_amm_state: parts.prop_amm_state(),
            fee_config: parts.fee_config,
            proceeds_vault: proceeds_vault(),
            source_vault: parts.source,
            destination_vault: parts.destination,
            haircut_vault: parts.haircut,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::UpdateOfferConfig {},
    )
}

pub fn set_offer_enabled(boss: &Pubkey, offer: &Pubkey, enabled: bool) -> Instruction {
    ix(
        accounts::SetOfferConfigEnabled {
            offer_config: *offer,
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetOfferConfigEnabled { enabled },
    )
}

/// Attaches the USDG pair tracker to an offer, or detaches it. A NAV offer may do
/// either; a Prop AMM offer must keep its own.
pub fn set_offer_pressure_state(
    boss: &Pubkey,
    offer: &Pubkey,
    kind: QuoterKind,
    attach: bool,
) -> Instruction {
    ix(
        accounts::SetOfferPressureState {
            offer_config: *offer,
            quoter: quoter(kind),
            prop_amm_state: attach.then(prop_amm),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetOfferPressureState {},
    )
}

pub fn add_to_whitelist(boss: &Pubkey, offer: &Pubkey, user: &Pubkey) -> Instruction {
    ix(
        accounts::AddToWhitelist {
            offer_config: *offer,
            whitelist_entry: whitelist_entry(offer, user),
            state: find_state_pda().0,
            boss: *boss,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::AddToWhitelist { user: *user },
    )
}

pub fn remove_from_whitelist(boss: &Pubkey, offer: &Pubkey, user: &Pubkey) -> Instruction {
    ix(
        accounts::RemoveFromWhitelist {
            whitelist_entry: whitelist_entry(offer, user),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::RemoveFromWhitelist {},
    )
}

fn managed_buffer_accounts(fork: &Fork) -> accounts::ManagedBufferAccounts {
    let [reserve, management, performance] = buffer_tokens(&ONYC);
    accounts::ManagedBufferAccounts {
        state: find_state_pda().0,
        managed_token: managed(&ONYC),
        managed_mint: ONYC,
        mint_authority: find_mint_authority_pda().0,
        mint_multisig: enabled_multisig(fork),
        token_program: TOKEN_PROGRAM_ID,
        buffer_state: buffer(&ONYC),
        buffer_pricer: Some(pricer()),
        reserve_token: reserve,
        management_token: management,
        performance_token: performance,
    }
}

pub fn settle_managed(fork: &Fork, worker: &Pubkey) -> Instruction {
    ix(
        accounts::SettleManagedTokenBuffer {
            buffer_accounts: managed_buffer_accounts(fork),
            worker: *worker,
            market_stats: selected_stats(fork),
            legacy_market_stats: Some(legacy_stats()),
            supply_exclusions: exclusions(&ONYC),
        },
        instruction::SettleManagedTokenBuffer {},
    )
}

pub fn settle_managed_for_bridge(
    fork: &Fork,
    settler: &Pubkey,
    supply_change: BridgeSupplyChange,
) -> Instruction {
    ix(
        accounts::SettleManagedTokenBufferForBridge {
            settler: *settler,
            buffer_accounts: managed_buffer_accounts(fork),
            market_stats: selected_stats(fork),
            legacy_market_stats: Some(legacy_stats()),
            supply_exclusions: exclusions(&ONYC),
        },
        instruction::SettleManagedTokenBufferForBridge { supply_change },
    )
}

pub fn set_bridge_settler(boss: &Pubkey, bridge_settler: &Pubkey) -> Instruction {
    ix(
        accounts::SetManagedTokenBridgeSettler {
            managed_token: managed(&ONYC),
            state: find_state_pda().0,
            boss: *boss,
        },
        instruction::SetManagedTokenBridgeSettler {
            bridge_settler: *bridge_settler,
        },
    )
}

pub fn set_buffer_settings(fork: &Fork, boss: &Pubkey, settings: BufferSettings) -> Instruction {
    ix(
        accounts::SetManagedTokenBufferSettings {
            buffer_accounts: managed_buffer_accounts(fork),
            boss: *boss,
            market_stats: selected_stats(fork),
            legacy_market_stats: Some(legacy_stats()),
            supply_exclusions: exclusions(&ONYC),
        },
        instruction::SetManagedTokenBufferSettings { settings },
    )
}

pub fn burn_for_nav(fork: &Fork, boss: &Pubkey, asset_adjustment_amount: u64) -> Instruction {
    ix(
        accounts::BurnManagedTokenForNavIncrease {
            buffer_accounts: managed_buffer_accounts(fork),
            boss: *boss,
            reserve_vault: buffer_vaults(&ONYC)[0],
            market_stats: selected_stats(fork),
            legacy_market_stats: Some(legacy_stats()),
            supply_exclusions: exclusions(&ONYC),
        },
        instruction::BurnManagedTokenForNavIncrease {
            asset_adjustment_amount,
        },
    )
}

/// `switch_onyc_buffer_to_per_mint`, passing `multisig` like a client that already
/// knows the prepared mint multisig.
pub fn switch_buffer(boss: &Pubkey, multisig: Option<Pubkey>) -> Instruction {
    let [legacy_reserve, legacy_management, legacy_performance] = legacy_buffer_tokens();
    let [reserve_vault, management_fee_vault, performance_fee_vault] = buffer_vaults(&ONYC);
    let [reserve_token, management_token, performance_token] = buffer_tokens(&ONYC);
    ix(
        accounts::SwitchOnycBufferToPerMint {
            state: find_state_pda().0,
            boss: *boss,
            managed_token: managed(&ONYC),
            onyc_mint: ONYC,
            mint_authority: find_mint_authority_pda().0,
            mint_multisig: multisig,
            token_program: TOKEN_PROGRAM_ID,
            buffer_pricer: pricer(),
            legacy_buffer_state: find_buffer_state_pda().0,
            legacy_reserve_token: legacy_reserve,
            legacy_management_token: legacy_management,
            legacy_performance_token: legacy_performance,
            buffer_state: buffer(&ONYC),
            reserve_vault,
            management_fee_vault,
            performance_fee_vault,
            reserve_token,
            management_token,
            performance_token,
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::SwitchOnycBufferToPerMint {},
    )
}

pub fn toggle_multisig(boss: &Pubkey, multisig: &Pubkey, enable: bool) -> Instruction {
    let accounts = accounts::SetManagedTokenMintMultisig {
        managed_token: managed(&ONYC),
        managed_mint: ONYC,
        mint_authority: find_mint_authority_pda().0,
        mint_multisig: *multisig,
        state: find_state_pda().0,
        boss: *boss,
        token_program: TOKEN_PROGRAM_ID,
    };
    if enable {
        ix(accounts, instruction::EnableManagedTokenMintMultisig {})
    } else {
        ix(accounts, instruction::DisableManagedTokenMintMultisig {})
    }
}

/// The checklist step 27 transaction: PDA → boss → multisig, then enable.
pub fn multisig_flip(boss: &Pubkey, multisig: &Pubkey) -> Vec<Instruction> {
    vec![
        build_transfer_mint_authority_to_boss_ix(boss, &ONYC, &TOKEN_PROGRAM_ID),
        spl_token_2022::instruction::set_authority(
            &TOKEN_PROGRAM_ID,
            &ONYC,
            Some(multisig),
            AuthorityType::MintTokens,
            boss,
            &[],
        )
        .unwrap(),
        toggle_multisig(boss, multisig, true),
    ]
}

/// The multisig the program mints through, when multisig minting is on.
pub fn enabled_multisig(fork: &Fork) -> Option<Pubkey> {
    fork.exists(&managed(&ONYC))
        .then(|| {
            fork.read::<ManagedTokenConfig>(&managed(&ONYC))
                .mint_multisig()
        })
        .flatten()
}

/// `mint_to` with per-mint BUFFER and stats accounts filled in, as `buildMintToIx`
/// sends it from the upgrade on.
pub fn mint_to_full(
    fork: &Fork,
    boss: &Pubkey,
    amount: u64,
    multisig: Option<Pubkey>,
) -> Instruction {
    let mut instruction =
        build_mint_to_ix_for_offer(boss, &ONYC, amount, &TOKEN_PROGRAM_ID, &main_offer());
    let [reserve, management, performance] = buffer_tokens(&ONYC);
    let trailing = [
        (managed(&ONYC), false),
        (multisig.unwrap_or(PROGRAM_ID), false),
        (buffer(&ONYC), true),
        (pricer(), false),
        (reserve, true),
        (management, true),
        (performance, true),
        (selected_stats(fork), true),
        (exclusions(&ONYC), true),
        (find_circulating_supply_excluded_accounts_pda().0, false),
    ];
    let from = instruction.accounts.len() - trailing.len();
    for (meta, (address, writable)) in instruction.accounts[from..].iter_mut().zip(trailing) {
        *meta = if writable && address != PROGRAM_ID {
            AccountMeta::new(address, false)
        } else {
            AccountMeta::new_readonly(address, false)
        };
    }
    append_mint_exclusion_accounts(fork, &mut instruction);
    instruction
}

// ------------------------------------------------------------------ trading

/// An approval for `user`, valid for ten minutes, and the instruction that carries
/// the approver's signature.
pub fn approval(fork: &Fork, approver: &Keypair, user: &Pubkey) -> (Instruction, ApprovalMessage) {
    let message = ApprovalMessage {
        program_id: PROGRAM_ID,
        user_pubkey: *user,
        expiry_unix: fork.now() as u64 + 600,
    };
    let data = serialize_approval_message(&PROGRAM_ID, user, message.expiry_unix);
    (build_ed25519_verify_ix(approver, &data), message)
}

fn config_accounts(fork: &Fork, offer: &Pubkey) -> accounts::TakeOfferConfigAccounts {
    let config: OfferConfig = fork.read(offer);
    let fee: FeeConfig = fork.read(&config.fee_config);
    accounts::TakeOfferConfigAccounts {
        offer_config: *offer,
        managed_token: managed(&ONYC),
        pricer: config.pricer,
        quoter: config.quoter,
        fee_config: config.fee_config,
        proceeds_vault: config.proceeds_vault,
        fee_vault: fee.fee_vault,
    }
}

/// Both BUFFER account sets, both MarketStats accounts and the multisig: the list a
/// client passes from day one, so neither the switch nor the flip needs a release.
fn buffer_accounts(fork: &Fork, multisig: Option<Pubkey>) -> accounts::TakeOfferBufferAccounts {
    let [reserve, management, performance] = buffer_tokens(&ONYC);
    let [legacy_reserve, legacy_management, legacy_performance] = legacy_buffer_tokens();
    accounts::TakeOfferBufferAccounts {
        buffer_state: buffer(&ONYC),
        buffer_pricer: Some(pricer()),
        market_stats: selected_stats(fork),
        legacy_market_stats: Some(legacy_stats()),
        supply_exclusions: exclusions(&ONYC),
        buffer_reserve_token: reserve,
        buffer_management_token: management,
        buffer_performance_token: performance,
        mint_multisig: multisig,
        legacy_buffer_state: Some(find_buffer_state_pda().0),
        legacy_buffer_reserve_token: Some(legacy_reserve),
        legacy_buffer_management_token: Some(legacy_management),
        legacy_buffer_performance_token: Some(legacy_performance),
    }
}

fn custody_accounts(config: &OfferConfig) -> accounts::TakeOfferCustodyAccounts {
    let set = |key: Pubkey| (key != Pubkey::default()).then_some(key);
    let (token_in, token_out) = (config.token_in_mint, config.token_out_mint);
    accounts::TakeOfferCustodyAccounts {
        prop_amm_state: set(config.pressure_state),
        source_vault: set(config.source_vault),
        source_token_out: set(config.source_vault).map(|vault| ata(&vault, &token_out)),
        destination_vault: set(config.destination_vault),
        destination_token_in: set(config.destination_vault).map(|vault| ata(&vault, &token_in)),
        haircut_vault: set(config.haircut_vault),
        haircut_token_in: set(config.haircut_vault).map(|vault| ata(&vault, &token_in)),
    }
}

/// What a caller chooses for a `take_offer`.
#[derive(Clone)]
pub struct Take {
    pub offer: Pubkey,
    pub user: Pubkey,
    pub amount: u64,
    pub minimum_out: u64,
    pub approval: Option<ApprovalMessage>,
    /// The prepared mint multisig, passed whether or not it is enabled.
    pub multisig: Option<Pubkey>,
}

pub fn take(fork: &Fork, take: Take) -> Instruction {
    let config: OfferConfig = fork.read(&take.offer);
    let (token_in, token_out) = (config.token_in_mint, config.token_out_mint);
    let fee: FeeConfig = fork.read(&config.fee_config);
    let permissionless = config.access == OfferAccess::Permissionless;
    let intermediary = find_permissionless_authority_pda().0;
    let mut instruction = ix(
        accounts::TakeOffer {
            config: config_accounts(fork, &take.offer),
            token_in_mint: token_in,
            token_out_mint: token_out,
            user_token_in: ata(&take.user, &token_in),
            user_token_out: ata(&take.user, &token_out),
            proceeds_token_in: (config.direction == OfferDirection::AssetToManaged)
                .then(|| ata(&config.proceeds_vault, &token_in)),
            fee_token_in: ata(&fee.fee_vault, &token_in),
            mint_authority: find_mint_authority_pda().0,
            state: find_state_pda().0,
            buffer: buffer_accounts(fork, take.multisig),
            instructions_sysvar: SYSVAR_INSTRUCTIONS_ID,
            user: take.user,
            token_in_program: token_program(&token_in),
            token_out_program: token_program(&token_out),
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
            custody: custody_accounts(&config),
            permissionless_authority: permissionless.then_some(intermediary),
            permissionless_token_in: permissionless.then(|| ata(&intermediary, &token_in)),
            permissionless_token_out: permissionless.then(|| ata(&intermediary, &token_out)),
        },
        instruction::TakeOffer {
            gross_input_amount: take.amount,
            minimum_amount_out: take.minimum_out,
            deadline: fork.now() as u64 + 120,
            approval_message: take.approval,
        },
    );
    if config.access == OfferAccess::Whitelisted {
        instruction.accounts.push(AccountMeta::new_readonly(
            whitelist_entry(&take.offer, &take.user),
            false,
        ));
    }
    instruction
}

pub fn create_request(
    fork: &Fork,
    offer: &Pubkey,
    user: &Pubkey,
    id: u64,
    amount: u64,
    approval: Option<ApprovalMessage>,
) -> Instruction {
    let config: OfferConfig = fork.read(offer);
    let (token_in, token_out) = (config.token_in_mint, config.token_out_mint);
    let request = request(offer, user, id);
    let account_config = config_accounts(fork, offer);
    let fee_token_in = ata(&account_config.fee_vault, &token_in);
    ix(
        accounts::CreateFulfillmentRequest {
            config: account_config,
            token_in_mint: token_in,
            user_token_in: ata(user, &token_in),
            fulfillment_request: request,
            escrow_token_in: ata(&request, &token_in),
            token_out_mint: token_out,
            user_token_out: ata(user, &token_out),
            state: find_state_pda().0,
            instructions_sysvar: SYSVAR_INSTRUCTIONS_ID,
            user: *user,
            token_in_program: token_program(&token_in),
            token_out_program: token_program(&token_out),
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
            fee_token_in,
        },
        instruction::CreateFulfillmentRequest {
            request_id: id,
            input_amount: amount,
            approval_message: approval,
        },
    )
}

pub fn remaining_request_input(fork: &Fork, offer: &Pubkey, user: &Pubkey, id: u64) -> u64 {
    fork.read::<FulfillmentRequest>(&request(offer, user, id))
        .remaining_input_amount()
}

pub fn fill_request(
    fork: &Fork,
    worker: &Pubkey,
    offer: &Pubkey,
    user: &Pubkey,
    id: u64,
    amount: u64,
    multisig: Option<Pubkey>,
) -> Instruction {
    let config: OfferConfig = fork.read(offer);
    let (token_in, token_out) = (config.token_in_mint, config.token_out_mint);
    let fee: FeeConfig = fork.read(&config.fee_config);
    let request = request(offer, user, id);
    ix(
        accounts::FulfillFulfillmentRequest {
            config: config_accounts(fork, offer),
            fulfillment_request: request,
            user: *user,
            escrow_token_in: ata(&request, &token_in),
            token_in_mint: token_in,
            token_out_mint: token_out,
            user_token_out: ata(user, &token_out),
            proceeds_token_in: (config.direction == OfferDirection::AssetToManaged)
                .then(|| ata(&config.proceeds_vault, &token_in)),
            fee_token_in: ata(&fee.fee_vault, &token_in),
            mint_authority: find_mint_authority_pda().0,
            state: find_state_pda().0,
            buffer: buffer_accounts(fork, multisig),
            worker: *worker,
            token_in_program: token_program(&token_in),
            token_out_program: token_program(&token_out),
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
            custody: custody_accounts(&config),
        },
        instruction::FulfillFulfillmentRequest {
            input_amount: amount,
        },
    )
}

pub fn cancel_request(
    fork: &Fork,
    signer: &Pubkey,
    offer: &Pubkey,
    user: &Pubkey,
    id: u64,
) -> Instruction {
    let config: OfferConfig = fork.read(offer);
    let token_in = config.token_in_mint;
    let request = request(offer, user, id);
    ix(
        accounts::CancelFulfillmentRequest {
            fulfillment_request: request,
            offer_config: *offer,
            user: *user,
            signer: *signer,
            state: find_state_pda().0,
            token_in_mint: token_in,
            escrow_token_in: ata(&request, &token_in),
            user_token_in: ata(user, &token_in),
            token_in_program: token_program(&token_in),
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CancelFulfillmentRequest {},
    )
}

// ---------------------------------------------------------- checklist steps

/// Key tags of the fixed test actors besides the boss (1) and the worker (2).
pub const APPROVER: u8 = 3;
pub const CCIP: u8 = 4;

/// The legacy offers that exist on mainnet, by asset.
pub fn legacy_assets(fork: &Fork) -> Vec<Pubkey> {
    [USDC, USDG, USDT]
        .into_iter()
        .filter(|asset| fork.exists(&find_offer_pda(asset, &ONYC).0))
        .collect()
}

/// The token accounts the legacy exclusion list stands for.
pub fn legacy_excluded_token_accounts(fork: &Fork) -> Vec<Pubkey> {
    let list: CirculatingSupplyExcludedAccounts =
        fork.read(&find_circulating_supply_excluded_accounts_pda().0);
    list.owners
        .iter()
        .filter(|owner| **owner != Pubkey::default())
        .map(|owner| ata(owner, &ONYC))
        .collect()
}

pub(super) fn append_mint_exclusion_accounts(fork: &Fork, instruction: &mut Instruction) {
    let per_mint = exclusions(&ONYC);
    let excluded = if fork.exists(&per_mint) {
        // The last fixed meta is the optional legacy owner list.
        *instruction.accounts.last_mut().unwrap() = AccountMeta::new_readonly(PROGRAM_ID, false);
        fork.read::<ManagedTokenSupplyExclusions>(&per_mint)
            .active()
            .to_vec()
    } else if fork.exists(&find_circulating_supply_excluded_accounts_pda().0) {
        legacy_excluded_token_accounts(fork)
    } else {
        Vec::new()
    };
    instruction.accounts.extend(
        excluded
            .into_iter()
            .map(|address| AccountMeta::new_readonly(address, false)),
    );
}

/// Step 2: the upgrade.
pub fn upgrade(fork: &mut Fork) {
    fork.load_program(Binary::Current);
}

/// Steps 3 and 4: register ONyc and copy the `State` caps. Registration starts
/// with no caps, and setting the values already stored fails with `NoChange`, so
/// step 4 is skipped when `State` has no caps either (the case on mainnet today).
pub fn step_register(fork: &Fork) -> Vec<Instruction> {
    let boss = fork.boss.pubkey();
    let state = fork.state();
    let mut instructions = vec![register(&boss, &ONYC)];
    if (state.max_supply, state.max_mint_amount) != (0, 0) {
        instructions.push(set_mint_limits(
            &boss,
            state.max_supply,
            state.max_mint_amount,
        ));
    }
    instructions
}

/// Step 5: the token-wide Pricer as a copy of the main offer.
pub fn step_pricer(fork: &Fork) -> Vec<Instruction> {
    let boss = fork.boss.pubkey();
    vec![create_pricer(&boss, &ONYC, 0), sync_pricer(&boss)]
}

/// Step 6: the same exclusions as the legacy list.
pub fn step_exclusions(fork: &Fork) -> Vec<Instruction> {
    vec![set_exclusions(
        &fork.boss.pubkey(),
        &legacy_excluded_token_accounts(fork),
    )]
}

/// Step 7: keep reporting to the legacy MarketStats singleton.
pub fn step_stats(fork: &Fork) -> Vec<Instruction> {
    vec![select_stats(&fork.boss.pubkey(), &legacy_stats())]
}

/// Step 8: the per-mint BUFFER, inactive until the switch.
pub fn step_buffer(fork: &Fork) -> Vec<Instruction> {
    vec![initialize_buffer(&fork.boss.pubkey())]
}

/// Step 9: a 1-of-N SPL multisig over ONyc's token program with `members`.
pub fn create_multisig(fork: &mut Fork, members: &[Pubkey]) -> Pubkey {
    let address = Pubkey::new_unique();
    let lamports = fork.svm.minimum_balance_for_rent_exemption(Multisig::LEN);
    fork.svm
        .set_account(
            address,
            Account {
                lamports,
                data: vec![0; Multisig::LEN],
                owner: TOKEN_PROGRAM_ID,
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();
    let members: Vec<&Pubkey> = members.iter().collect();
    let initialize =
        spl_token_2022::instruction::initialize_multisig2(&TOKEN_PROGRAM_ID, &address, &members, 1)
            .unwrap();
    let boss = fork.boss.insecure_clone();
    fork.must(&[initialize], &[&boss]);
    address
}

/// The mirror of the legacy Prop AMM settings for USDG.
pub fn legacy_prop_amm_config(fork: &Fork) -> PropAmmConfig {
    let legacy = legacy_prop_amm_pair(fork);
    PropAmmConfig {
        epoch_duration_seconds: legacy.epoch_duration_seconds as u64,
        curve_exponent_scaled: legacy.curve_exponent_scaled,
        cadence_threshold: legacy.cadence_threshold,
        cadence_wave_scaled: legacy.cadence_wave_scaled,
        wall_sensitivity_scaled: legacy.wall_sensitivity_scaled,
        curve_peg_haircut_bps: legacy.curve_peg_haircut_bps,
    }
}

fn legacy_prop_amm_pair(fork: &Fork) -> PropAmmPairState {
    fork.read(&find_prop_amm_pair_state_pda(&find_offer_pda(&USDG, &ONYC).0).0)
}

fn legacy_redemption_offer(fork: &Fork, asset: &Pubkey) -> Option<RedemptionOffer> {
    let address = find_redemption_offer_pda(&ONYC, asset).0;
    fork.exists(&address).then(|| fork.read(&address))
}

/// Every modular offer of the mirror, with the legacy fees.
pub fn mirror_offers(fork: &Fork) -> Vec<OfferParts> {
    let nav =
        |token_in, token_out, instance, access, execution, fee_config, source, destination| {
            OfferParts {
                token_in,
                token_out,
                instance,
                access,
                execution,
                pricer: pricer(),
                quoter: QuoterKind::Nav,
                fee_config,
                source,
                destination,
                haircut: None,
            }
        };
    let mut parts = Vec::new();
    for asset in [USDC, USDG] {
        let legacy = read_offer(&fork.svm, &asset, &ONYC);
        let direct = fee_config(fee_instance(6, legacy.fee_basis_points));
        let open = fee_config(fee_instance(6, legacy.fee_basis_points_permissionless));
        let liquidity = Some(liquidity_vault(&asset));
        for (instance, access, fee) in [
            (0, OfferAccess::Permissioned, direct),
            (1, OfferAccess::Permissionless, open),
            (20, OfferAccess::Whitelisted, direct),
        ] {
            parts.push(nav(
                asset,
                ONYC,
                instance,
                access,
                OfferExecution::Instant,
                fee,
                None,
                liquidity,
            ));
        }
        if let Some(redemption) = legacy_redemption_offer(fork, &asset) {
            parts.push(nav(
                ONYC,
                asset,
                3,
                OfferAccess::Permissionless,
                OfferExecution::Worker,
                fee_config(fee_instance(9, redemption.fee_basis_points)),
                liquidity,
                None,
            ));
        }
    }
    let amm =
        |token_in, token_out, instance, fee_config, source, destination, haircut| OfferParts {
            token_in,
            token_out,
            instance,
            access: OfferAccess::Permissionless,
            execution: OfferExecution::Instant,
            pricer: pricer(),
            quoter: QuoterKind::PropAmm,
            fee_config,
            source,
            destination,
            haircut,
        };
    let liquidity = Some(liquidity_vault(&USDG));
    parts.push(amm(
        USDG,
        ONYC,
        10,
        fee_config(fee_instance(6, 0)),
        None,
        liquidity,
        None,
    ));
    parts.push(amm(
        ONYC,
        USDG,
        11,
        fee_config(PROP_AMM_SELL_FEE_INSTANCE),
        liquidity,
        None,
        Some(haircut_vault()),
    ));
    parts
}

/// Step 10: quoters, vaults, fee configs, the Prop AMM state and the offers, as
/// mirrors of the legacy settings. One instruction per transaction.
pub fn step_components(fork: &Fork) -> Vec<Instruction> {
    let boss = fork.boss.pubkey();
    let mut instructions = vec![
        create_quoter(&boss, QuoterKind::Nav),
        create_quoter(&boss, QuoterKind::PropAmm),
        create_vault(&boss, VaultKind::Fee, 0, &boss, 0, 0, 0),
        create_vault(&boss, VaultKind::Proceeds, 0, &boss, 0, 0, 0),
        create_vault(&boss, VaultKind::Haircut, 0, &boss, 0, 0, 0),
    ];
    for (instance, asset) in [(0, USDC), (1, USDG)] {
        // The legacy buys refill the redemption vault up to its target with all of
        // the net input; the Liquidity vault does the same.
        let target =
            legacy_redemption_offer(fork, &asset).map_or(0, |offer| offer.vault_target_bps);
        instructions.push(create_vault(
            &boss,
            VaultKind::Liquidity,
            instance,
            &boss,
            target,
            10_000,
            0,
        ));
    }
    let offers = mirror_offers(fork);
    let mut fees: Vec<(u8, u16)> = Vec::new();
    for asset in [USDC, USDG] {
        let legacy = read_offer(&fork.svm, &asset, &ONYC);
        fees.push((6, legacy.fee_basis_points));
        fees.push((6, legacy.fee_basis_points_permissionless));
        if let Some(redemption) = legacy_redemption_offer(fork, &asset) {
            fees.push((9, redemption.fee_basis_points));
        }
    }
    fees.push((6, 0));
    fees.sort_unstable();
    fees.dedup();
    for (decimals, basis_points) in fees {
        instructions.push(create_fee_config(&boss, decimals, basis_points, 0));
    }
    let redemption = legacy_redemption_offer(fork, &USDG).unwrap();
    instructions.push(create_fee_config_at(
        &boss,
        PROP_AMM_SELL_FEE_INSTANCE,
        9,
        redemption.fee_basis_points_prop_amm_sell,
        legacy_prop_amm_pair(fork).minimum_sell_haircut_onyc,
    ));
    instructions.push(create_prop_amm_state(&boss, legacy_prop_amm_config(fork)));
    instructions.extend(offers.iter().map(|parts| create_offer(&boss, parts)));
    instructions
}

/// Step 18: the switch, the vector deletion and the disables, as one transaction.
pub fn step_switch(fork: &Fork, multisig: Option<Pubkey>) -> Vec<Instruction> {
    let boss = fork.boss.pubkey();
    let mut instructions = vec![switch_buffer(&boss, multisig)];
    for asset in legacy_assets(fork) {
        instructions.push(build_delete_all_offer_vectors_ix(&boss, &asset, &ONYC));
        instructions.push(build_set_offer_disabled_ix(&boss, &asset, &ONYC, true));
        if legacy_redemption_offer(fork, &asset).is_some() {
            instructions.push(build_set_redemption_offer_disabled_ix(
                &boss, &ONYC, &asset, true,
            ));
        }
    }
    instructions
}

/// How far along the checklist a fork is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The deployed binary, nothing else.
    Mainnet,
    /// Section A: the new binary, nothing configured.
    Upgraded,
    /// Section B: ONyc registered, Pricer, exclusions, stats, BUFFER, multisig.
    Registered,
    /// Section C: the modular offers run next to the legacy ones.
    SideBySide,
    /// Section D: the BUFFER switch transaction has executed.
    Switched,
    /// Section F: minting goes through the multisig.
    Multisig,
}

/// A fork taken to a stage by the checklist, with the actors the tests use.
pub struct World {
    pub fork: Fork,
    pub stage: Stage,
    /// The prepared mint multisig, from `Stage::Registered` on.
    pub multisig: Option<Pubkey>,
    pub approver: Keypair,
    pub ccip: Keypair,
}

/// Liquidity the boss deposits into each modular Liquidity vault in step 11.
pub const MODULAR_LIQUIDITY: u64 = 10_000_000_000_000;

impl World {
    pub fn at(stage: Stage) -> Self {
        let mut fork = Fork::new(Binary::Mainnet);
        let approver = fork.actor(APPROVER);
        let ccip = fork.actor(CCIP);
        let mut world = Self {
            fork,
            stage: Stage::Mainnet,
            multisig: None,
            approver,
            ccip,
        };
        world.advance_to(stage);
        world
    }

    pub fn copy(&self) -> Self {
        Self {
            fork: self.fork.copy(),
            stage: self.stage,
            multisig: self.multisig,
            approver: self.approver.insecure_clone(),
            ccip: self.ccip.insecure_clone(),
        }
    }

    pub fn boss(&self) -> Keypair {
        self.fork.boss.insecure_clone()
    }

    pub fn worker(&self) -> Keypair {
        self.fork.worker.insecure_clone()
    }

    /// Sends each instruction as its own boss transaction.
    pub fn boss_each(&mut self, instructions: Vec<Instruction>) {
        let boss = self.boss();
        for instruction in instructions {
            self.fork.must_v0(&[instruction], &[&boss]);
        }
    }

    /// Sends all instructions as one boss transaction.
    pub fn boss_tx(&mut self, instructions: Vec<Instruction>) -> Outcome {
        let boss = self.boss();
        self.fork.must_v0(&instructions, &[&boss])
    }

    /// Runs the checklist from the current stage up to `stage`.
    pub fn advance_to(&mut self, stage: Stage) {
        while self.stage < stage {
            match self.stage {
                Stage::Mainnet => upgrade(&mut self.fork),
                Stage::Upgraded => {
                    let boss = self.fork.boss.pubkey();
                    self.boss_each(vec![build_add_approver_ix(&boss, &self.approver.pubkey())]);
                    for step in [
                        step_register,
                        step_pricer,
                        step_exclusions,
                        step_stats,
                        step_buffer,
                    ] {
                        let instructions = step(&self.fork);
                        self.boss_each(instructions);
                    }
                    let members = [find_mint_authority_pda().0, self.ccip.pubkey()];
                    self.multisig = Some(create_multisig(&mut self.fork, &members));
                }
                Stage::Registered => {
                    let instructions = step_components(&self.fork);
                    self.boss_each(instructions);
                    let boss = self.fork.boss.pubkey();
                    for asset in [USDC, USDG] {
                        self.fork.fund(&boss, &asset, MODULAR_LIQUIDITY);
                        self.boss_each(vec![deposit_vault(
                            &boss,
                            &liquidity_vault(&asset),
                            &asset,
                            MODULAR_LIQUIDITY,
                        )]);
                    }
                }
                Stage::SideBySide => {
                    let instructions = step_switch(&self.fork, self.multisig);
                    self.boss_tx(instructions);
                }
                Stage::Switched => {
                    let instructions =
                        multisig_flip(&self.fork.boss.pubkey(), &self.multisig.unwrap());
                    self.boss_tx(instructions);
                }
                Stage::Multisig => unreachable!(),
            }
            self.stage = match self.stage {
                Stage::Mainnet => Stage::Upgraded,
                Stage::Upgraded => Stage::Registered,
                Stage::Registered => Stage::SideBySide,
                Stage::SideBySide => Stage::Switched,
                Stage::Switched | Stage::Multisig => Stage::Multisig,
            };
        }
    }

    /// A funded wallet holding `amount` of each stablecoin and of ONyc.
    pub fn trader(&mut self, tag: u8, amount: u64) -> Keypair {
        let trader = self.fork.actor(tag);
        for mint in [USDC, USDG, ONYC] {
            self.fork.fund(&trader.pubkey(), &mint, amount);
        }
        trader
    }

    /// A `take_offer` by `user` with every account a client passes.
    pub fn take(&self, offer: &Pubkey, user: &Pubkey, amount: u64) -> Take {
        Take {
            offer: *offer,
            user: *user,
            amount,
            minimum_out: 0,
            approval: None,
            multisig: self.multisig,
        }
    }

    /// Sends a `take_offer`, adding the approval when the offer needs one.
    pub fn send_take(&mut self, user: &Keypair, mut take_offer: Take) -> Outcome {
        let config: OfferConfig = self.fork.read(&take_offer.offer);
        let mut instructions = Vec::new();
        if config.access == OfferAccess::Permissioned && take_offer.approval.is_none() {
            let (verify, message) = approval(&self.fork, &self.approver, &user.pubkey());
            instructions.push(verify);
            take_offer.approval = Some(message);
        }
        instructions.push(take(&self.fork, take_offer));
        self.fork.send_v0(&instructions, &[user])
    }

    /// Like `send_take`, and panics with the logs on failure.
    pub fn must_take(&mut self, user: &Keypair, take_offer: Take) -> Outcome {
        let outcome = self.send_take(user, take_offer);
        assert!(
            outcome.ok(),
            "take_offer failed: {:?}\n{}",
            outcome.error,
            self.fork.last_logs.join("\n")
        );
        outcome
    }
}

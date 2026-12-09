#![allow(unexpected_cfgs)]
#![allow(clippy::diverging_sub_expression)]

use anchor_lang::prelude::*;
use instructions::*;
use model::{
    BufferSettings, OfferAccess, OfferExecution, PricingDenomination, PricingVector, PropAmmConfig,
    QuoterKind, VaultKind,
};
use state::ConfigurableVaultKind;
use utils::ApprovalMessage;

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod model;
pub mod state;
pub mod utils;

pub use errors::OnreError;

#[cfg(not(feature = "no-entrypoint"))]
solana_security_txt::security_txt! {
    name: "OnRe",
    project_url: "https://www.onre.finance/",
    contacts: "link:https://immunefi.com/bug-bounty/onre/information/",
    policy: "https://immunefi.com/bug-bounty/onre/information/",
    preferred_languages: "en",
    source_code: "https://github.com/onre-finance/onre-sol"
}

const _ENV_FEATURE_COUNT: usize = cfg!(feature = "mainnet-test") as usize
    + cfg!(feature = "devnet-test") as usize
    + cfg!(feature = "devnet-dev") as usize;

const _: () = assert!(
    _ENV_FEATURE_COUNT < 2,
    "Environment features are mutually exclusive: enable at most one of 'mainnet-test', 'devnet-test', or 'devnet-dev'. Mainnet is the default when no environment feature is set."
);

// Program ID declaration
cfg_if::cfg_if! {
    if #[cfg(feature = "mainnet-test")] {
        mod program_id {
            anchor_lang::declare_id!("J24jWEosQc5jgkdPm3YzNgzQ54CqNKkhzKy56XXJsLo2");
        }
    } else if #[cfg(feature = "devnet-test")] {
        mod program_id {
            anchor_lang::declare_id!("J24jWEosQc5jgkdPm3YzNgzQ54CqNKkhzKy56XXJsLo2");
        }
    } else if #[cfg(feature = "devnet-dev")] {
        mod program_id {
            anchor_lang::declare_id!("devHfQHgiFNifkLW49RCXpyTUZMyKuBNnFSbrQ8XsbX");
        }
    } else {
        mod program_id {
            anchor_lang::declare_id!("onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe");
        }
    }
}

pub use program_id::*;

pub use instructions::mint_authority::mint_to::MintTo;

/// The main program module for the Onre App.
///
/// This module defines the entry points for all program instructions. It facilitates
/// creation and management of offers where users provide `token_in` and receive
/// `token_out`. A key feature is the dynamic pricing model for offers, where the
/// `token_out` amount for a given `token_in` amount changes over time based on
/// configured pricing vectors.
///
/// Core functionalities include:
/// - Making offers with dynamic pricing (`make_offer`).
/// - Taking modular permissioned NAV offers (`take_offer`) and existing offers
///   (`take_offer_v2`, `take_offer_permissionless_v2`).
/// - Managing offer vectors for price control (`add_offer_vector`, `delete_offer_vector`).
/// - Program state initialization and management (`initialize`, `propose_boss`, `accept_boss`, `add_admin`, `remove_admin`).
/// - Vault operations for token deposits and withdrawals (`offer_vault_deposit`, `offer_vault_withdraw`).
/// - Market-stat snapshots (`refresh_market_stats`), read directly from the `MarketStats` PDA.
/// - Mint authority management (`transfer_mint_authority_to_program`, `transfer_mint_authority_to_boss`).
/// - Emergency controls (`set_kill_switch`) and approval mechanisms (`add_approver`, `remove_approver`).
///
/// # Dynamic Pricing Model
/// The price for offers is determined by time-based vectors with APR (Annual Percentage Rate) growth:
/// - `start_time`: The timestamp when the vector becomes active.
/// - `base_time`: The timestamp used as the elapsed-time baseline for price growth.
/// - `base_price`: The price at `base_time` with 9 decimal precision.
/// - `apr`: Annual percentage rate with scale=6 (e.g., 10_000 = 1%, 1_000_000 = 100%).
/// - `price_fix_duration`: Duration in seconds for each discrete pricing step.
/// The price increases over time based on the APR, calculated in discrete intervals.
///
/// # Security
/// - Access controls are enforced, for example, ensuring only the `boss` can create offers or update critical state.
/// - PDA (Program Derived Address) accounts are used for offer and token authorities, ensuring ownership.
/// - Events are emitted for significant actions (e.g., `OfferMadeEvent`, `OfferTakenEvent`) for off-chain traceability.
#[program]
pub mod onreapp {
    use super::*;

    /// Execute an offer using reusable model accounts.
    /// Supports permissioned and permissionless NAV in both directions, with shared BUFFER accounting
    /// and independent source/output and destination/input vaults.
    /// Permissionless execution routes through the canonical intermediary PDA.
    /// Permissionless Prop AMM uses symmetric curve pricing; NAV offers may link pair pressure.
    /// Buys use inventory or mint; sells retain input in a destination or burn it.
    /// Buy destinations can refill configured TVL targets. Instant offers only; Worker
    /// offers execute through fulfillment requests.
    /// V2 entrypoints and their account lists remain unchanged.
    pub fn take_offer(
        ctx: Context<TakeOffer>,
        gross_input_amount: u64,
        minimum_amount_out: u64,
        deadline: u64,
        approval_message: Option<ApprovalMessage>,
    ) -> Result<()> {
        execution::take_offer(
            ctx,
            gross_input_amount,
            minimum_amount_out,
            deadline,
            approval_message,
        )
    }

    /// Pays the upfront fee and escrows net input for a Worker-execution offer
    /// under a user-chosen `request_id`. Permissioned offers require an approval.
    /// Blocked by the kill switch.
    pub fn create_fulfillment_request(
        ctx: Context<CreateFulfillmentRequest>,
        request_id: u64,
        input_amount: u64,
        approval_message: Option<ApprovalMessage>,
    ) -> Result<()> {
        fulfillment::create_fulfillment_request(ctx, request_id, input_amount, approval_message)
    }

    /// Worker fill of part or all of the unfilled escrow at the current price.
    /// The fee is paid at request creation. A full fill closes the request.
    /// Blocked by the kill switch.
    pub fn fulfill_fulfillment_request(
        ctx: Context<FulfillFulfillmentRequest>,
        input_amount: u64,
    ) -> Result<()> {
        fulfillment::fulfill_fulfillment_request(ctx, input_amount)
    }

    /// Returns a request's unfilled escrow to its user and closes it. The upfront
    /// fee stays in the fee vault. The user or worker can cancel while killed.
    pub fn cancel_fulfillment_request(ctx: Context<CancelFulfillmentRequest>) -> Result<()> {
        fulfillment::cancel_fulfillment_request(ctx)
    }

    /// Appends a Pricer vector after evicting vectors older than the previously
    /// active one (shared rule with legacy offers and EVM); boss only.
    pub fn add_pricer_vector(ctx: Context<AddPricerVector>, vector: PricingVector) -> Result<()> {
        configuration::add_pricer_vector(ctx, vector)
    }

    /// Copies the legacy main offer's vectors into ONyc's canonical Pricer, unchanged;
    /// boss only, before the one-way BUFFER switch.
    pub fn sync_onyc_pricer_from_main_offer(
        ctx: Context<SyncOnycPricerFromMainOffer>,
    ) -> Result<()> {
        configuration::sync_onyc_pricer_from_main_offer(ctx)
    }

    /// Deletes one Pricer vector that has not started yet; boss only.
    pub fn delete_pricer_vector(
        ctx: Context<DeletePricerVector>,
        vector_start_time: u64,
    ) -> Result<()> {
        configuration::delete_pricer_vector(ctx, vector_start_time)
    }

    /// Deletes every Pricer vector, including the active one; boss only.
    pub fn delete_all_pricer_vectors(ctx: Context<DeletePricerVector>) -> Result<()> {
        configuration::delete_all_pricer_vectors(ctx)
    }

    /// Registers an existing mint in the reusable configuration model; boss only.
    pub fn register_managed_token(ctx: Context<RegisterManagedToken>) -> Result<()> {
        configuration::register_managed_token(ctx)
    }

    /// Removes a disabled managed-token registration that has no per-mint BUFFER and
    /// no market stats selected, refunding its rent; ONyc cannot be removed. Boss only.
    pub fn unregister_managed_token(ctx: Context<UnregisterManagedToken>) -> Result<()> {
        configuration::unregister_managed_token(ctx)
    }

    /// Creates an independent Pricer with no pricing vectors; boss only.
    pub fn create_pricer(
        ctx: Context<CreatePricer>,
        instance_id: u64,
        denomination: PricingDenomination,
    ) -> Result<()> {
        configuration::create_pricer(ctx, instance_id, denomination)
    }

    /// Creates a reusable NAV or Prop AMM quoter instance; boss only.
    pub fn create_quoter(
        ctx: Context<CreateQuoter>,
        kind: QuoterKind,
        instance_id: u64,
    ) -> Result<()> {
        configuration::create_quoter(ctx, kind, instance_id)
    }

    /// Creates a vault configuration without creating ATAs or moving tokens; boss only.
    pub fn create_vault_config(
        ctx: Context<CreateVaultConfig>,
        kind: VaultKind,
        instance_id: u64,
        withdrawal_destination: Pubkey,
        refill_target_bps: u16,
        refill_share_bps: u16,
        hard_wall_target_bps: u16,
    ) -> Result<()> {
        configuration::create_vault_config(
            ctx,
            kind,
            instance_id,
            withdrawal_destination,
            refill_target_bps,
            refill_share_bps,
            hard_wall_target_bps,
        )
    }

    /// Deposit into a canonical VaultConfig ATA; any depositor, subject to the kill switch.
    pub fn deposit_vault_config(ctx: Context<DepositVaultConfig>, amount: u64) -> Result<()> {
        vault_operations::deposit_vault_config(ctx, amount)
    }

    /// Withdraw to the configured destination; Liquidity/BufferReserve require the boss.
    /// Fee/Proceeds permit any caller. Zero amount withdraws the full balance.
    pub fn withdraw_vault_config(ctx: Context<WithdrawVaultConfig>, amount: u64) -> Result<()> {
        vault_operations::withdraw_vault_config(ctx, amount)
    }

    /// Creates a reusable fee policy for input tokens with `token_decimals`
    /// decimals, with a Fee vault; boss only.
    pub fn create_fee_config(
        ctx: Context<CreateFeeConfig>,
        instance_id: u64,
        token_decimals: u8,
        basis_points: u16,
        minimum_fee_amount: u64,
    ) -> Result<()> {
        configuration::create_fee_config(
            ctx,
            instance_id,
            token_decimals,
            basis_points,
            minimum_fee_amount,
        )
    }

    /// Creates immutable pair binding and initial pressure state for a Prop AMM quoter; boss only.
    pub fn create_prop_amm_state(
        ctx: Context<CreatePropAmmState>,
        config: PropAmmConfig,
    ) -> Result<()> {
        configuration::create_prop_amm_state(ctx, config)
    }

    /// Creates a directed offer referencing compatible existing components; boss only.
    /// Identified by the mint pair and a boss-chosen `instance_id`, not by its modes.
    pub fn create_offer_config(
        ctx: Context<CreateOfferConfig>,
        instance_id: u64,
        access: OfferAccess,
        execution: OfferExecution,
    ) -> Result<()> {
        configuration::create_offer_config(ctx, instance_id, access, execution)
    }

    /// Whitelists `user` on a Whitelisted offer by creating its `WhitelistEntry`; boss only.
    pub fn add_to_whitelist(ctx: Context<AddToWhitelist>, user: Pubkey) -> Result<()> {
        configuration::add_to_whitelist(ctx, user)
    }

    /// Removes a user from an offer's whitelist by closing its `WhitelistEntry`; boss only.
    pub fn remove_from_whitelist(ctx: Context<RemoveFromWhitelist>) -> Result<()> {
        configuration::remove_from_whitelist(ctx)
    }

    /// Replaces an offer's Pricer, quoter, pressure link, fee config and vaults with
    /// the creation rules; mints, instance ID, access and execution stay immutable. Boss only.
    pub fn update_offer_config(ctx: Context<UpdateOfferConfig>) -> Result<()> {
        configuration::update_offer_config(ctx)
    }

    /// Boss-configured pair pressure tracking, independent of NAV/PropAmm quote selection.
    pub fn set_offer_pressure_state(ctx: Context<SetOfferPressureState>) -> Result<()> {
        configuration::set_offer_pressure_state(ctx)
    }

    /// Worker-only per-mint BUFFER settlement for any registered mint, ONyc included.
    /// Independent of the legacy singleton BUFFER.
    pub fn settle_managed_token_buffer(ctx: Context<SettleManagedTokenBuffer>) -> Result<()> {
        managed_buffer::settle_managed_token_buffer(ctx)
    }

    /// Per-mint BUFFER settlement signed by the mint's configured bridge settler (a
    /// bridge pool's signer PDA, by CPI) before every bridge mint or burn.
    /// `supply_change` is the mint or burn the pool makes right after; the next
    /// accrual starts from the supply after it.
    pub fn settle_managed_token_buffer_for_bridge(
        ctx: Context<SettleManagedTokenBufferForBridge>,
        supply_change: BridgeSupplyChange,
    ) -> Result<()> {
        managed_buffer::settle_managed_token_buffer_for_bridge(ctx, supply_change)
    }

    /// Sets the bridge pool signer allowed to call `settle_managed_token_buffer_for_bridge`
    /// for this mint; `Pubkey::default()` disables it. Boss only.
    pub fn set_managed_token_bridge_settler(
        ctx: Context<SetManagedTokenBridgeSettler>,
        bridge_settler: Pubkey,
    ) -> Result<()> {
        configuration::set_managed_token_bridge_settler(ctx, bridge_settler)
    }

    /// Boss-only per-mint BUFFER policy update after settling the previous settings.
    pub fn set_managed_token_buffer_settings(
        ctx: Context<SetManagedTokenBufferSettings>,
        settings: BufferSettings,
    ) -> Result<()> {
        managed_buffer::set_managed_token_buffer_settings(ctx, settings)
    }

    /// Boss-only, one-way switch of ONyc's active BUFFER from the legacy singleton to
    /// its per-mint BUFFER; afterwards only the per-mint BUFFER accrues ONyc.
    pub fn switch_onyc_buffer_to_per_mint(ctx: Context<SwitchOnycBufferToPerMint>) -> Result<()> {
        managed_buffer::switch_onyc_buffer_to_per_mint(ctx)
    }

    /// Boss-only burn of per-mint BUFFER reserve tokens that keeps the canonical
    /// NAV after removing `asset_adjustment_amount` from the asset base.
    pub fn burn_managed_token_for_nav_increase(
        ctx: Context<BurnManagedTokenForNavIncrease>,
        asset_adjustment_amount: u64,
    ) -> Result<()> {
        managed_buffer::burn_managed_token_for_nav_increase(ctx, asset_adjustment_amount)
    }

    /// Creates per-managed-mint BUFFER state and dedicated vault configurations; boss only.
    /// Existing singleton BUFFER settlement remains unchanged.
    pub fn initialize_managed_token_buffer(
        ctx: Context<InitializeManagedTokenBuffer>,
    ) -> Result<()> {
        configuration::initialize_managed_token_buffer(ctx)
    }

    /// Creates a `["market_stats", mint]` MarketStats account and selects it for the
    /// managed token's modular reporting; boss only.
    pub fn initialize_managed_token_market_stats(
        ctx: Context<InitializeManagedTokenMarketStats>,
    ) -> Result<()> {
        configuration::initialize_managed_token_market_stats(ctx)
    }

    /// Selects any existing program-owned MarketStats account, including the legacy
    /// `["market_stats"]` singleton, for the managed token's modular reporting; boss only.
    pub fn set_managed_token_market_stats(ctx: Context<SetManagedTokenMarketStats>) -> Result<()> {
        configuration::set_managed_token_market_stats(ctx)
    }

    /// Replaces the managed token's circulating-supply exclusions with the remaining
    /// token accounts (≤ 20, unique, of the managed mint) and caches their summed
    /// balance; for ONyc also writes the legacy cache. Boss only.
    pub fn set_managed_token_supply_exclusions(
        ctx: Context<SetManagedTokenSupplyExclusions>,
    ) -> Result<()> {
        configuration::set_managed_token_supply_exclusions(ctx)
    }

    /// Sets the managed token's issuance limits for program mints (zero disables a
    /// limit; a nonzero max supply must cover current supply); boss only.
    pub fn set_managed_token_mint_limits(
        ctx: Context<SetManagedTokenMintLimits>,
        max_supply: u64,
        max_mint_amount: u64,
    ) -> Result<()> {
        configuration::set_managed_token_mint_limits(ctx, max_supply, max_mint_amount)
    }

    /// Enables or disables a managed token for modular use; boss only.
    pub fn set_managed_token_enabled(
        ctx: Context<SetManagedTokenEnabled>,
        enabled: bool,
    ) -> Result<()> {
        configuration::set_managed_token_enabled(ctx, enabled)
    }

    /// Enables or disables a Pricer; boss only.
    pub fn set_pricer_enabled(ctx: Context<SetPricerEnabled>, enabled: bool) -> Result<()> {
        configuration::set_pricer_enabled(ctx, enabled)
    }

    /// Enables or disables a Quoter; boss only.
    pub fn set_quoter_enabled(ctx: Context<SetQuoterEnabled>, enabled: bool) -> Result<()> {
        configuration::set_quoter_enabled(ctx, enabled)
    }

    /// Enables or disables a FeeConfig; boss only.
    pub fn set_fee_config_enabled(ctx: Context<SetFeeConfigEnabled>, enabled: bool) -> Result<()> {
        configuration::set_fee_config_enabled(ctx, enabled)
    }

    /// Enables or disables an OfferConfig; boss only.
    pub fn set_offer_config_enabled(
        ctx: Context<SetOfferConfigEnabled>,
        enabled: bool,
    ) -> Result<()> {
        configuration::set_offer_config_enabled(ctx, enabled)
    }

    /// Updates a FeeConfig's rate, minimum fee and Fee-kind vault; boss only.
    pub fn update_fee_config(
        ctx: Context<UpdateFeeConfig>,
        basis_points: u16,
        minimum_fee_amount: u64,
    ) -> Result<()> {
        configuration::update_fee_config(ctx, basis_points, minimum_fee_amount)
    }

    /// Updates a VaultConfig's withdrawal destination, refill target and refill share;
    /// boss only.
    pub fn update_vault_config(
        ctx: Context<UpdateVaultConfig>,
        withdrawal_destination: Pubkey,
        refill_target_bps: u16,
        refill_share_bps: u16,
        hard_wall_target_bps: u16,
    ) -> Result<()> {
        configuration::update_vault_config(
            ctx,
            withdrawal_destination,
            refill_target_bps,
            refill_share_bps,
            hard_wall_target_bps,
        )
    }

    /// Replaces a modular Prop AMM state's configuration, keeping its pair and
    /// accumulated pressure; boss only.
    pub fn update_prop_amm_config(
        ctx: Context<UpdatePropAmmConfig>,
        config: PropAmmConfig,
    ) -> Result<()> {
        configuration::update_prop_amm_config(ctx, config)
    }

    /// Sets a modular Prop AMM state's cadence start shift for both directions (`u0 max`,
    /// scale 10_000, at most 10_000, starting haircut below 100%; 0 disables it),
    /// keeping its config and pressure; boss only.
    pub fn set_prop_amm_cadence_u0_max(
        ctx: Context<SetPropAmmCadenceU0Max>,
        cadence_u0_max_scaled: u32,
    ) -> Result<()> {
        configuration::set_prop_amm_cadence_u0_max(ctx, cadence_u0_max_scaled)
    }

    /// Clears the managed token's MarketStats selection; boss only.
    pub fn unset_managed_token_market_stats(
        ctx: Context<UnsetManagedTokenMarketStats>,
    ) -> Result<()> {
        configuration::unset_managed_token_market_stats(ctx)
    }

    /// Permissionlessly re-caches a managed token's excluded supply from its stored
    /// token accounts, supplied in order as remaining accounts; for ONyc also writes
    /// the legacy cache.
    pub fn refresh_managed_token_supply_exclusions(
        ctx: Context<RefreshManagedTokenSupplyExclusions>,
    ) -> Result<()> {
        market_info::refresh_managed_token_supply_exclusions(ctx)
    }

    /// Permissionlessly recomputes a managed token's selected MarketStats (and the
    /// legacy singleton for ONyc) from current supply and its canonical Pricer.
    pub fn refresh_managed_token_market_stats(
        ctx: Context<RefreshManagedTokenMarketStats>,
    ) -> Result<()> {
        market_info::refresh_managed_token_market_stats(ctx)
    }

    /// Switches the managed token's modular minting to a 1-of-N SPL multisig that already
    /// holds mint authority and includes the program mint-authority PDA; boss only.
    /// Legacy instructions keep minting directly.
    pub fn enable_managed_token_mint_multisig(
        ctx: Context<SetManagedTokenMintMultisig>,
    ) -> Result<()> {
        configuration::enable_managed_token_mint_multisig(ctx)
    }

    /// Restores direct PDA minting, reclaiming mint authority from the configured
    /// multisig if it still holds it; boss only.
    pub fn disable_managed_token_mint_multisig(
        ctx: Context<SetManagedTokenMintMultisig>,
    ) -> Result<()> {
        configuration::disable_managed_token_mint_multisig(ctx)
    }

    /// Initializes the program state and authority accounts.
    ///
    /// Delegates to `initialize::initialize` to set the initial boss in the state account.
    pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
        initialize::initialize(ctx)
    }

    /// Initializes a permissionless account.
    ///
    /// Delegates to `initialize::initialize_permissionless_authority` to create a new permissionless account.
    /// The account is created as a PDA with the seed "permissionless-1".
    /// Only the boss can initialize permissionless accounts.
    pub fn initialize_permissionless_authority(
        ctx: Context<InitializePermissionlessAuthority>,
        name: String,
    ) -> Result<()> {
        initialize_permissionless_authority::initialize_permissionless_authority(ctx, name)
    }

    /// Deposits tokens into the offer vault.
    ///
    /// Delegates to `vault_operations::offer_vault_deposit`.
    /// Transfers tokens from the depositor's token account to the offer vault token account for the specified mint.
    /// Creates vault token account if it doesn't exist using init_if_needed.
    ///
    /// # Arguments
    /// - `ctx`: Context for `OfferVaultDeposit`.
    /// - `amount`: Amount of tokens to deposit.
    pub fn offer_vault_deposit(ctx: Context<OfferVaultDeposit>, amount: u64) -> Result<()> {
        vault_operations::offer_vault_deposit(ctx, amount)
    }

    /// Withdraws tokens from the offer vault.
    ///
    /// Delegates to `vault_operations::offer_vault_withdraw`.
    /// Transfers tokens from offer vault's token account to boss's account for the specified mint.
    /// Creates boss token account if it doesn't exist using init_if_needed.
    /// Only the boss can call this instruction.
    ///
    /// # Arguments
    /// - `ctx`: Context for `OfferVaultWithdraw`.
    /// - `amount`: Amount of tokens to withdraw.
    pub fn offer_vault_withdraw(ctx: Context<OfferVaultWithdraw>, amount: u64) -> Result<()> {
        vault_operations::offer_vault_withdraw(ctx, amount)
    }

    /// Deposits tokens into the redemption vault.
    ///
    /// Delegates to `vault_operations::redemption_vault_deposit`.
    /// Transfers tokens from the depositor's token account to the redemption vault token account for the specified mint.
    /// Creates vault token account if it doesn't exist using init_if_needed.
    ///
    /// # Arguments
    /// - `ctx`: Context for `RedemptionVaultDeposit`.
    /// - `amount`: Amount of tokens to deposit.
    pub fn redemption_vault_deposit(
        ctx: Context<RedemptionVaultDeposit>,
        amount: u64,
    ) -> Result<()> {
        vault_operations::redemption_vault_deposit(ctx, amount)
    }

    /// Withdraws tokens from the redemption vault.
    ///
    /// Delegates to `vault_operations::redemption_vault_withdraw`.
    /// Transfers tokens from redemption vault's token account to boss's account for the specified mint.
    /// Creates boss token account if it doesn't exist using init_if_needed.
    /// Only the boss can call this instruction.
    ///
    /// # Arguments
    /// - `ctx`: Context for `RedemptionVaultWithdraw`.
    /// - `amount`: Amount of tokens to withdraw.
    pub fn redemption_vault_withdraw(
        ctx: Context<RedemptionVaultWithdraw>,
        amount: u64,
    ) -> Result<()> {
        vault_operations::redemption_vault_withdraw(ctx, amount)
    }

    pub fn set_configurable_vault_destination(
        ctx: Context<SetConfigurableVaultDestination>,
        kind: ConfigurableVaultKind,
        withdrawal_destination: Pubkey,
    ) -> Result<()> {
        configurable_vault::set_configurable_vault_destination(ctx, kind, withdrawal_destination)
    }

    pub fn withdraw_configurable_vault(
        ctx: Context<WithdrawConfigurableVault>,
        kind: ConfigurableVaultKind,
        amount: u64,
    ) -> Result<()> {
        configurable_vault::withdraw_configurable_vault(ctx, kind, amount)
    }

    /// Creates an offer.
    ///
    /// Delegates to `offer::make_offer`.
    /// Initializes the offer account for a token pair; pricing vectors are added separately.
    /// Emits an `OfferMadeEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `MakeOffer`.
    /// - `fee_basis_points`: Fee in basis points (e.g., 500 = 5%) charged when taking the offer.
    pub fn make_offer(
        ctx: Context<MakeOffer>,
        fee_basis_points: u16,
        needs_approval: bool,
        allow_permissionless: bool,
    ) -> Result<()> {
        offer::make_offer(ctx, fee_basis_points, needs_approval, allow_permissionless)
    }

    /// Adds a time vector to an existing offer.
    ///
    /// Delegates to `offer::add_offer_vector`.
    /// Creates a pricing vector for the specified offer. If `start_time` is not supplied,
    /// the vector starts at `max(base_time, current_time)`.
    /// Emits an `OfferVectorAddedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `AddOfferVector`.
    /// - `start_time`: Unix timestamp when the vector becomes active.
    /// - `base_time`: Unix timestamp used as the elapsed-time baseline for price growth.
    /// - `base_price`: Price at the beginning of the vector.
    /// - `apr`: Annual Percentage Rate (APR) (see OfferVector::apr for details).
    /// - `price_fix_duration`: Duration in seconds for each price interval.
    pub fn add_offer_vector(
        ctx: Context<AddOfferVector>,
        start_time: Option<u64>,
        base_time: u64,
        base_price: u64,
        apr: u64,
        price_fix_duration: u64,
    ) -> Result<()> {
        offer::add_offer_vector(
            ctx,
            start_time,
            base_time,
            base_price,
            apr,
            price_fix_duration,
        )
    }

    /// Deletes a time vector from an offer.
    ///
    /// Delegates to `offer::delete_offer_vector`.
    /// Removes the specified time vector from the offer by setting it to default values.
    /// Only the boss can delete time vectors from offers.
    /// Emits an `OfferVectorDeletedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `DeleteOfferVector`.
    /// - `vector_start_time`: Start time of the vector to delete.
    pub fn delete_offer_vector(
        ctx: Context<DeleteOfferVector>,
        vector_start_time: u64,
    ) -> Result<()> {
        offer::delete_offer_vector(ctx, vector_start_time)
    }

    /// Deletes all time vectors from an offer.
    ///
    /// Delegates to `offer::delete_all_offer_vectors`.
    /// Removes all time vectors from the offer regardless of their timing (past, active, or future).
    /// Only the boss can delete time vectors from offers.
    /// Emits a `AllOfferVectorsDeletedEvent` event upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `DeleteAllOfferVectors`.
    pub fn delete_all_offer_vectors(ctx: Context<DeleteAllOfferVectors>) -> Result<()> {
        offer::delete_all_offer_vectors(ctx)
    }

    /// Updates the fee basis points for an offer.
    ///
    /// Delegates to `offer::update_offer_fee`.
    /// Allows the boss to modify the fee charged when users take the offer.
    /// Emits a `OfferFeeUpdatedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `UpdateOfferFee`.
    /// - `new_fee_basis_points`: New fee in basis points, capped at 1000 bps (10%).
    pub fn update_offer_fee(ctx: Context<UpdateOfferFee>, new_fee_basis_points: u16) -> Result<()> {
        offer::update_offer_fee(ctx, new_fee_basis_points)
    }

    /// Updates the fee basis points used only by permissionless offer execution.
    ///
    /// Delegates to `offer::update_offer_permissionless_fee`.
    pub fn update_offer_permissionless_fee(
        ctx: Context<UpdateOfferPermissionlessFee>,
        new_fee_basis_points_permissionless: u16,
    ) -> Result<()> {
        offer::update_offer_permissionless_fee(ctx, new_fee_basis_points_permissionless)
    }

    /// Updates the fee basis points used only by Prop AMM sell-side redemptions.
    pub fn update_redemption_offer_prop_amm_sell_fee(
        ctx: Context<UpdateRedemptionOfferFee>,
        new_fee_basis_points_prop_amm_sell: u16,
    ) -> Result<()> {
        redemption::update_redemption_offer_prop_amm_sell_fee(
            ctx,
            new_fee_basis_points_prop_amm_sell,
        )
    }

    /// Enables or disables one offer.
    ///
    /// Boss or admins can disable an offer. Only boss can re-enable it.
    pub fn set_offer_disabled(ctx: Context<SetOfferDisabled>, disabled: bool) -> Result<()> {
        offer::set_offer_disabled(ctx, disabled)
    }

    pub fn take_offer_v2<'info>(
        ctx: Context<'info, TakeOfferV2<'info>>,
        token_in_amount: u64,
        approval_message: Option<ApprovalMessage>,
    ) -> Result<()> {
        offer::take_offer_v2(ctx, token_in_amount, approval_message)
    }

    pub fn quote_swap_buy(ctx: Context<QuoteSwapBuy>, token_in_amount: u64) -> Result<()> {
        prop_amm::quote_swap_buy(ctx, token_in_amount)
    }

    pub fn quote_swap_sell(ctx: Context<QuoteSwapSell>, token_in_amount: u64) -> Result<()> {
        prop_amm::quote_swap_sell(ctx, token_in_amount)
    }

    pub fn open_swap_buy<'info>(
        ctx: Context<'info, OpenSwapBuy<'info>>,
        token_in_amount: u64,
        minimum_out: u64,
    ) -> Result<()> {
        prop_amm::open_swap_buy(ctx, token_in_amount, minimum_out)
    }

    pub fn open_swap_sell<'info>(
        ctx: Context<'info, OpenSwapSell<'info>>,
        token_in_amount: u64,
        minimum_out: u64,
    ) -> Result<()> {
        prop_amm::open_swap_sell(ctx, token_in_amount, minimum_out)
    }

    /// Takes an offer through the V2 permissionless route without approval verification.
    ///
    /// This instruction has no approval-message argument or instructions-sysvar account.
    pub fn take_offer_permissionless_v2<'info>(
        ctx: Context<'info, TakeOfferPermissionlessV2<'info>>,
        token_in_amount: u64,
    ) -> Result<()> {
        offer::take_offer_permissionless_v2(ctx, token_in_amount)
    }

    /// Proposes a new boss for ownership transfer.
    ///
    /// Delegates to `propose_boss::propose_boss` to propose a new boss authority.
    /// This is the first step in a two-step ownership transfer process.
    /// The proposed boss must then call accept_boss to complete the transfer.
    /// Emits a `BossProposedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `ProposeBoss`.
    /// - `new_boss`: Public key of the proposed new boss.
    pub fn propose_boss(ctx: Context<ProposeBoss>, new_boss: Pubkey) -> Result<()> {
        state_operations::propose_boss(ctx, new_boss)
    }

    /// Accepts the proposed boss transfer.
    ///
    /// Delegates to `accept_boss::accept_boss` to complete the ownership transfer.
    /// This is the second step in a two-step ownership transfer process.
    /// Only the proposed boss can call this instruction to accept and become the new boss.
    /// Emits a `BossAcceptedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `AcceptBoss`.
    pub fn accept_boss(ctx: Context<AcceptBoss>) -> Result<()> {
        state_operations::accept_boss(ctx)
    }

    /// Adds a new admin to the state.
    ///
    /// Delegates to `state_operations::add_admin` to add a new admin to the admin list.
    /// Only the boss can call this instruction to add new admins.
    /// # Arguments
    /// - `ctx`: Context for `AddAdmin`.
    /// - `new_admin`: Public key of the new admin to be added.
    pub fn add_admin(ctx: Context<AddAdmin>, new_admin: Pubkey) -> Result<()> {
        state_operations::add_admin(ctx, new_admin)
    }

    /// Removes an admin from the state.
    ///
    /// Delegates to `state_operations::remove_admin` to remove an admin from the admin list.
    /// Only the boss can call this instruction to remove admins.
    /// # Arguments
    /// - `ctx`: Context for `RemoveAdmin`.
    /// - `admin_to_remove`: Public key of the admin to be removed.
    pub fn remove_admin(ctx: Context<RemoveAdmin>, admin_to_remove: Pubkey) -> Result<()> {
        state_operations::remove_admin(ctx, admin_to_remove)
    }

    /// Clears all admins from the state.
    ///
    /// Delegates to `state_operations::clear_admins` to remove all admins from the admin list.
    /// Only the boss can call this instruction to clear all admins.
    pub fn clear_admins(ctx: Context<ClearAdmins>) -> Result<()> {
        state_operations::clear_admins(ctx)
    }

    /// Transfers mint authority from the boss to a program-derived PDA.
    ///
    /// Delegates to `mint_authority::transfer_mint_authority_to_program`.
    /// Only the boss can call this instruction to transfer mint authority for a specific token.
    /// The PDA is derived from the MINT_AUTHORITY seed and can later be used to mint tokens.
    /// Emits a `MintAuthorityTransferredToProgramEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `TransferMintAuthorityToProgram`.
    pub fn transfer_mint_authority_to_program(
        ctx: Context<TransferMintAuthorityToProgram>,
    ) -> Result<()> {
        mint_authority::transfer_mint_authority_to_program(ctx)
    }

    /// Transfers mint authority from a program-derived PDA back to the boss.
    ///
    /// Delegates to `mint_authority::transfer_mint_authority_to_boss`.
    /// Only the boss can call this instruction to recover mint authority for a specific token.
    /// This serves as an emergency recovery mechanism.
    /// Emits a `MintAuthorityTransferredToBossEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `TransferMintAuthorityToBoss`.
    pub fn transfer_mint_authority_to_boss(
        ctx: Context<TransferMintAuthorityToBoss>,
    ) -> Result<()> {
        mint_authority::transfer_mint_authority_to_boss(ctx)
    }

    /// Enables or disables the kill switch.
    ///
    /// Delegates to `state_operations::set_kill_switch` to change the kill switch state.
    /// When enabled (true), the kill switch halts guarded value-moving paths.
    /// When disabled (false), those guarded paths can proceed normally.
    ///
    /// Access control:
    /// - Both boss and admins can enable the kill switch
    /// - Only the boss can disable the kill switch
    ///
    /// # Arguments
    /// - `ctx`: Context for `SetKillSwitch`.
    /// - `enable`: True to enable the kill switch, false to disable it.
    pub fn set_kill_switch(ctx: Context<SetKillSwitch>, enable: bool) -> Result<()> {
        state_operations::set_kill_switch(ctx, enable)
    }

    /// Sets the Onyc mint in the state.
    ///
    /// Delegates to `state_operations::set_onyc_mint` to change the Onyc mint.
    /// Only the boss can call this instruction to set the Onyc mint.
    /// Emits an `ONycMintUpdatedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `SetOnycMint`.
    pub fn set_onyc_mint(ctx: Context<SetOnycMint>) -> Result<()> {
        state_operations::set_onyc_mint(ctx)
    }

    /// Sets the worker authorized for redemption processing and BUFFER settlement.
    ///
    /// # Arguments
    /// - `ctx`: Context for `SetWorker`.
    /// - `new_worker`: Public key of the new worker.
    pub fn set_worker(ctx: Context<SetWorker>, new_worker: Pubkey) -> Result<()> {
        state_operations::set_worker(ctx, new_worker)
    }

    /// Initializes the standalone BUFFER pool state and vault accounts.
    ///
    /// Creates BUFFER state as a separate PDA so existing offer/redemption state
    /// remains unchanged. Only the boss can initialize BUFFER.
    pub fn initialize_buffer(ctx: Context<InitializeBuffer>) -> Result<()> {
        buffer::initialize_buffer(ctx)
    }

    /// Settles BUFFER accrual and refreshes market stats without a trade.
    /// Only the configured worker may call this instruction.
    pub fn settle_buffer(ctx: Context<SettleBuffer>) -> Result<()> {
        buffer::settle_buffer(ctx)
    }

    /// Sets the main offer stored in program state.
    ///
    /// Only the boss can update this value.
    pub fn set_main_offer(ctx: Context<SetMainOffer>) -> Result<()> {
        state_operations::set_main_offer(ctx)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure_prop_amm(
        ctx: Context<ConfigurePropAmm>,
        enabled: bool,
        curve_peg_haircut_bps: u16,
        curve_exponent_scaled: u32,
        cadence_threshold: u32,
        cadence_wave_scaled: u32,
        epoch_duration_seconds: i64,
        wall_sensitivity_scaled: u32,
        minimum_sell_haircut_onyc: u64,
    ) -> Result<()> {
        prop_amm::configure_prop_amm(
            ctx,
            enabled,
            curve_peg_haircut_bps,
            curve_exponent_scaled,
            cadence_threshold,
            cadence_wave_scaled,
            epoch_duration_seconds,
            wall_sensitivity_scaled,
            minimum_sell_haircut_onyc,
        )
    }

    /// Sets BUFFER gross yield.
    ///
    /// Accepts gross APR from 0% through 100% (scale = 1_000_000). Settles pending
    /// BUFFER accrual using the main offer, refreshes market stats, then updates gross APR.
    pub fn set_buffer_gross_apr(ctx: Context<SetBufferGrossYield>, gross_yield: u64) -> Result<()> {
        buffer::set_buffer_gross_apr(ctx, gross_yield)
    }

    /// Sets BUFFER fee split parameters.
    ///
    /// Both fee values are expressed in basis points and applied during accrual. When the
    /// performance-fee high-water mark is disabled, every nonzero accrual pays the configured
    /// performance fee regardless of current NAV.
    pub fn set_buffer_fee_config(
        ctx: Context<SetBufferFeeConfig>,
        management_fee_basis_points: u16,
        performance_fee_basis_points: u16,
        performance_fee_high_watermark_enabled: bool,
    ) -> Result<()> {
        buffer::set_buffer_fee_config(
            ctx,
            management_fee_basis_points,
            performance_fee_basis_points,
            performance_fee_high_watermark_enabled,
        )
    }

    /// Burns ONyc from the BUFFER reserve vault to preserve NAV after an asset-base adjustment.
    ///
    /// Callable by boss only.
    pub fn burn_for_nav_increase(
        ctx: Context<BurnForNavIncrease>,
        asset_adjustment_amount: u64,
    ) -> Result<()> {
        buffer::burn_for_nav_increase(ctx, asset_adjustment_amount)
    }

    /// Deposits ONyc into the BUFFER reserve vault.
    ///
    /// Callable by any signer.
    pub fn deposit_reserve_vault(ctx: Context<DepositReserveVault>, amount: u64) -> Result<()> {
        buffer::deposit_reserve_vault(ctx, amount)
    }

    /// Withdraws ONyc from the BUFFER reserve vault.
    ///
    /// Callable by boss only.
    pub fn withdraw_reserve_vault(ctx: Context<WithdrawReserveVault>, amount: u64) -> Result<()> {
        buffer::withdraw_reserve_vault(ctx, amount)
    }

    /// Mints ONyc tokens to the boss's account.
    ///
    /// Delegates to `mint_authority::mint_to` to mint ONyc tokens.
    /// Only the boss can call this instruction to mint ONyc tokens to their account.
    /// The program must have mint authority for the ONyc token.
    /// Pass every configured excluded token account in order as read-only remaining
    /// accounts. The exclusion cache is refreshed after minting, before market stats.
    /// Emits an `OnycTokensMintedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `MintTo`.
    /// - `amount`: Amount of ONyc tokens to mint.
    pub fn mint_to(ctx: Context<MintTo>, amount: u64) -> Result<()> {
        mint_authority::mint_to(ctx, amount)
    }

    /// Refreshes the canonical market-stats PDA using current on-chain state.
    ///
    /// Delegates to `market_info::refresh_market_stats`.
    /// Any signer can call this instruction and pay for PDA creation if needed, which
    /// allows backend automation to refresh market stats even on days without purchases.
    ///
    /// # Arguments
    /// - `ctx`: Context for `RefreshMarketStats`.
    pub fn refresh_market_stats(ctx: Context<RefreshMarketStats>) -> Result<()> {
        market_info::refresh_market_stats(ctx)
    }

    /// Replaces the owner list whose ONyc ATAs are excluded from circulating supply.
    /// Accepts at most 20 owners; an empty vector clears the list and unused stored slots are zeroed.
    pub fn set_circulating_supply_excluded_accounts(
        ctx: Context<SetCirculatingSupplyExcludedAccounts>,
        owners: Vec<Pubkey>,
    ) -> Result<()> {
        market_info::set_circulating_supply_excluded_accounts(ctx, owners)
    }

    /// Refreshes the cached excluded ONyc balance from the configured owner ATAs
    /// until per-mint exclusions are configured. Afterward, use
    /// `refresh_managed_token_supply_exclusions`.
    pub fn update_circulating_supply_excluded_balance(
        ctx: Context<UpdateCirculatingSupplyExcludedBalance>,
    ) -> Result<()> {
        market_info::update_circulating_supply_excluded_balance(ctx)
    }

    /// Adds a trusted authority for approval verification.
    ///
    /// This instruction allows the boss to add an approver to one of the two available
    /// approver slots. If both slots are already filled, the instruction will fail.
    ///
    /// # Arguments
    /// - `ctx`: Context for `AddApprover`.
    /// - `approver`: Public key of the approver to add.
    pub fn add_approver(ctx: Context<AddApprover>, approver: Pubkey) -> Result<()> {
        state_operations::add_approver(ctx, approver)
    }

    /// Removes a trusted authority from approval verification.
    ///
    /// This instruction allows the boss to remove an approver by their public key.
    /// The approver must exist in either approver1 or approver2 slot, otherwise
    /// the instruction will fail.
    ///
    /// # Arguments
    /// - `ctx`: Context for `RemoveApprover`.
    /// - `approver`: Public key of the approver to remove.
    pub fn remove_approver(ctx: Context<RemoveApprover>, approver: Pubkey) -> Result<()> {
        state_operations::remove_approver(ctx, approver)
    }

    /// Configures the maximum supply cap for program-controlled minting paths.
    ///
    /// Delegates to `state_operations::configure_max_supply`.
    /// This instruction allows the boss to set or update the maximum supply cap
    /// that restricts program-controlled token minting. Setting to 0 removes the cap.
    /// Emits a `MaxSupplyConfiguredEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `ConfigureMaxSupply`.
    /// - `max_supply`: The maximum supply cap in base units (0 = no cap).
    pub fn configure_max_supply(ctx: Context<ConfigureMaxSupply>, max_supply: u64) -> Result<()> {
        state_operations::configure_max_supply(ctx, max_supply)
    }

    /// Configures the maximum amount allowed in one logical program mint operation.
    ///
    /// Setting to 0 removes the cap. BUFFER accrual checks the cap against the
    /// total gross accrual before splitting it across reserve and fee vaults.
    pub fn configure_max_mint_amount(
        ctx: Context<ConfigureMaxMintAmount>,
        max_mint_amount: u64,
    ) -> Result<()> {
        state_operations::configure_max_mint_amount(ctx, max_mint_amount)
    }

    /// Closes the program state account and returns the rent to the boss.
    ///
    /// Delegates to `state_operations::close_state`.
    /// This instruction closes the current main state account, clears its data,
    /// and transfers its rent balance back to the boss. The closed state data
    /// cannot be recovered; the state PDA can be initialized again later.
    /// Only the boss can call this instruction.
    /// Emits a `StateClosedEvent` upon success.
    ///
    /// # Warning
    /// This is a destructive operation for the current state configuration.
    /// Use with extreme caution.
    ///
    /// # Arguments
    /// - `ctx`: Context for `CloseState`.
    pub fn close_state(ctx: Context<CloseState>) -> Result<()> {
        state_operations::close_state(ctx)
    }

    /// Creates a redemption offer for converting output tokens from standard offers back
    /// to input tokens.
    ///
    /// Delegates to `redemption::make_redemption_offer`.
    /// This instruction initializes a new redemption offer that allows users to redeem
    /// token_out tokens from standard Offer (e.g. ONyc) for token_in tokens (e.g., USDC) at
    /// the current NAV price. The redemption offer is the inverse of the standard Offer.
    ///
    /// The redemption offer PDA is derived with reversed token order compared to the
    /// original offer, reflecting the inverse nature of the redemption operation.
    /// Emits a `RedemptionOfferCreatedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `MakeRedemptionOffer`.
    /// - `fee_basis_points`: Fee in basis points, capped at 1000 bps (10%).
    /// - `fee_basis_points_prop_amm_sell`: Prop AMM sell fee in basis points, capped at 1000 bps (10%).
    ///
    /// # Access Control
    /// - Only the boss can call this instruction
    pub fn make_redemption_offer(
        ctx: Context<MakeRedemptionOffer>,
        fee_basis_points: u16,
        fee_basis_points_prop_amm_sell: u16,
    ) -> Result<()> {
        redemption::make_redemption_offer(ctx, fee_basis_points, fee_basis_points_prop_amm_sell)
    }

    pub fn set_redemption_offer_disabled(
        ctx: Context<SetRedemptionOfferDisabled>,
        disabled: bool,
    ) -> Result<()> {
        redemption::set_redemption_offer_disabled(ctx, disabled)
    }

    /// Creates a redemption request.
    ///
    /// Delegates to `redemption::create_redemption_request`.
    /// This instruction creates a new redemption request that allows users to request
    /// redemption of token_in tokens for token_out tokens at a future time. Anyone can
    /// create a redemption request by paying for the PDA rent.
    /// Emits a `RedemptionRequestCreatedEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `CreateRedemptionRequest`.
    /// - `amount`: Amount of token_in tokens to redeem.
    /// - `request_id`: Frontend-generated ID used with the offer and redeemer to derive the PDA.
    pub fn create_redemption_request(
        ctx: Context<CreateRedemptionRequest>,
        amount: u64,
        request_id: String,
    ) -> Result<()> {
        redemption::create_redemption_request(ctx, amount, request_id)
    }

    /// Fulfills a redemption request with ONyc buffer accrual support.
    ///
    /// Delegates to `redemption::fulfill_redemption_request`.
    pub fn fulfill_redemption_request<'info>(
        ctx: Context<'info, FulfillRedemptionRequest<'info>>,
        amount: u64,
    ) -> Result<()> {
        redemption::fulfill_redemption_request(ctx, amount)
    }

    /// Cancels a redemption request.
    ///
    /// Delegates to `redemption::cancel_redemption_request`.
    /// This instruction cancels an unfulfilled or partially fulfilled redemption request.
    /// The request can be cancelled by the redeemer, worker, or boss. Upon
    /// cancellation, the unfulfilled token_in amount is returned to the redeemer, that
    /// returned amount is subtracted from the redemption offer's requested_redemptions,
    /// and the redemption request account is closed.
    /// Emits a `RedemptionRequestCancelledEvent` upon success.
    ///
    /// # Arguments
    /// - `ctx`: Context for `CancelRedemptionRequest`.
    ///
    /// # Access Control
    /// - Signer must be one of: redeemer, worker, or boss
    /// - Request must have an unfulfilled amount remaining.
    pub fn cancel_redemption_request<'info>(
        ctx: Context<'info, CancelRedemptionRequest<'info>>,
    ) -> Result<()> {
        redemption::cancel_redemption_request(ctx)
    }

    /// Updates the fee configuration for a specific redemption offer.
    ///
    /// This instruction allows the boss to modify the fee charged when fulfilling
    /// redemption requests for a specific redemption offer. Only the boss can call this instruction.
    ///
    /// # Arguments
    /// * `ctx` - The instruction context
    /// * `new_fee_basis_points` - New fee in basis points, capped at 1000 bps (10%).
    ///
    /// # Access Control
    /// - Boss only
    pub fn update_redemption_offer_fee(
        ctx: Context<UpdateRedemptionOfferFee>,
        new_fee_basis_points: u16,
    ) -> Result<()> {
        redemption::update_redemption_offer_fee(ctx, new_fee_basis_points)
    }

    pub fn update_redemption_offer_vault_target(
        ctx: Context<UpdateRedemptionOfferFee>,
        new_vault_target_bps: u16,
    ) -> Result<()> {
        redemption::update_redemption_offer_vault_target(ctx, new_vault_target_bps)
    }
}

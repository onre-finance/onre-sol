use anchor_lang::prelude::*;

/// Who may trade: approver-signed users only, or anyone.
#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferAccess {
    /// Requires an approver-signed approval for the trading user: on `take_offer`,
    /// or on `create_fulfillment_request` for Worker execution.
    Permissioned,
    /// No approval. Instant execution settles through the permissionless intermediary.
    Permissionless,
    /// Requires the trading user's boss-created `WhitelistEntry` for this offer;
    /// approvals do not open the offer. Instant execution only: creating a
    /// whitelisted Worker offer fails.
    Whitelisted,
}

/// One user's standing access to one Whitelisted offer. PDA
/// `["whitelist", offer_config, user]`: the boss creates it to add the user
/// and closes it to remove them. `user` is whoever signs `take_offer`, wallet or PDA.
#[account]
#[derive(InitSpace)]
pub struct WhitelistEntry {
    pub offer_config: Pubkey,
    pub user: Pubkey,
    pub bump: u8,
    /// Zeroed space for fields added by later versions, so existing accounts need
    /// no reallocation.
    pub reserved: [u8; 32],
}

/// How a trade settles: atomically in `take_offer`, or as an escrowed request that
/// the worker fills, possibly partially. Each fill uses the offer's quoter, fee and
/// custody exactly as `take_offer` would, at the price current at that fill.
#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferExecution {
    Instant,
    Worker,
}

#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferDirection {
    AssetToManaged,
    ManagedToAsset,
}

/// One immutable directed mint pair, access and execution mode, with replaceable
/// component references.
///
/// The boss selects the external asset. A Pricer, at creation or replacement, must
/// be enabled and price the offer's managed mint. Its denomination is not checked:
/// `PricingDenomination::Usd` is the only one; adding another needs that check.
#[account]
#[derive(InitSpace, PartialEq)]
pub struct OfferConfig {
    pub token_in_mint: Pubkey,
    pub token_out_mint: Pubkey,
    /// Boss-chosen identity within the directed pair: the PDA is
    /// `["offer_config", token_in_mint, token_out_mint, instance_id_le]`, so any number
    /// of offers, with any access and execution modes, can exist per pair.
    pub instance_id: u64,
    pub access: OfferAccess,
    pub execution: OfferExecution,
    pub direction: OfferDirection,
    /// Explicit price source, validated against this offer's mint pair on assignment.
    pub pricer: Pubkey,
    pub quoter: Pubkey,
    /// Explicit pair pressure-accounting link, independent of quote selection.
    /// Default means untracked NAV; PropAmm requires its own canonical state.
    pub pressure_state: Pubkey,
    pub fee_config: Pubkey,
    pub proceeds_vault: Pubkey,
    /// Output-mint custody: pay from inventory when set, otherwise mint managed output.
    /// Mandatory for ManagedToAsset. Supports modular Liquidity, legacy configurable,
    /// or redemption custody; default means absent.
    pub source_vault: Pubkey,
    /// Input-mint custody: buy assets refill its target; managed sell input is
    /// transferred here instead of burned. Default means absent. PropAmm buys
    /// require it as their funded asset-side curve liquidity.
    pub destination_vault: Pubkey,
    /// Haircut custody for Prop AMM sells without a destination: the haircut share of
    /// the net managed input is transferred here and only the paid share is burned.
    /// Required for those offers and default (absent) for every other offer.
    pub haircut_vault: Pubkey,
    pub token_in_decimals: u8,
    pub token_out_decimals: u8,
    pub enabled: bool,
    pub bump: u8,
    /// Zeroed space for fields added by later versions, so existing accounts need
    /// no reallocation.
    pub reserved: [u8; 128],
}

/// Optional references, `None` when stored as `Pubkey::default()`.
impl OfferConfig {
    pub fn pressure_state(&self) -> Option<Pubkey> {
        super::optional(self.pressure_state)
    }
    pub fn source_vault(&self) -> Option<Pubkey> {
        super::optional(self.source_vault)
    }
    pub fn destination_vault(&self) -> Option<Pubkey> {
        super::optional(self.destination_vault)
    }
    pub fn haircut_vault(&self) -> Option<Pubkey> {
        super::optional(self.haircut_vault)
    }
}

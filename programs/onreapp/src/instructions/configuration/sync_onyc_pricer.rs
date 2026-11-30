//! Boss-only copy of the legacy main offer's vectors into ONyc's canonical Pricer,
//! so legacy and modular ONyc offers price identically while both are live.
use crate::{
    constants::{seeds::STATE, MAX_PRICER_APR, MAX_PRICE_FIX_DURATION, MAX_VECTORS},
    instructions::Offer,
    model::{seeds::PRICER, Pricer, PricingDenomination, PricingVector},
    state::State,
    OnreError,
};
use anchor_lang::prelude::*;

/// Records the Pricer's complete vector set after the copy.
#[event]
pub struct OnycPricerSyncedEvent {
    pub boss: Pubkey,
    pub pricer: Pubkey,
    pub main_offer: Pubkey,
    pub vectors: [PricingVector; MAX_VECTORS],
    pub timestamp: i64,
}

/// ONyc's canonical Pricer (USD, instance zero) and the legacy main offer. Only
/// before the one-way BUFFER switch: afterwards the legacy vectors are deleted and
/// the Pricer is the only price source.
#[derive(Accounts)]
pub struct SyncOnycPricerFromMainOffer<'info> {
    #[account(
        mut,
        seeds = [
            PRICER,
            state.onyc_mint.as_ref(),
            &[PricingDenomination::Usd as u8],
            &0_u64.to_le_bytes()
        ],
        bump = pricer.bump
    )]
    pub pricer: Box<Account<'info, Pricer>>,

    #[account(address = state.main_offer @ OnreError::InvalidMainOffer)]
    pub main_offer: AccountLoader<'info, Offer>,

    #[account(
        seeds = [STATE],
        bump = state.bump,
        has_one = boss @ OnreError::InvalidBoss,
        constraint = state.onyc_legacy_buffer_active() @ OnreError::LegacyBufferRetired
    )]
    pub state: Box<Account<'info, State>>,

    pub boss: Signer<'info>,
}

/// Replaces every Pricer vector with the main offer's vectors, slot by slot and
/// unchanged, including past `start_time`s that `add_pricer_vector` cannot take.
/// The Pricer then gives the main offer's price and NAV adjustment. Fails without
/// changes if a legacy vector breaks a Pricer limit that legacy offers do not have.
pub fn sync_onyc_pricer_from_main_offer(ctx: Context<SyncOnycPricerFromMainOffer>) -> Result<()> {
    let a = ctx.accounts;
    let mut vectors = [PricingVector::default(); MAX_VECTORS];
    {
        let offer = a.main_offer.load()?;
        for (slot, legacy) in vectors.iter_mut().zip(offer.vectors.iter()) {
            if legacy.start_time == 0 {
                continue;
            }
            require!(
                legacy.base_time > 0 && legacy.base_price > 0,
                OnreError::ZeroValue
            );
            require!(
                legacy.base_time <= legacy.start_time,
                OnreError::InvalidTimeRange
            );
            require!(
                legacy.price_fix_duration > 0
                    && legacy.price_fix_duration <= MAX_PRICE_FIX_DURATION,
                OnreError::InvalidPriceFixDuration
            );
            require!(legacy.apr <= MAX_PRICER_APR, OnreError::PricerAprTooHigh);
            *slot = PricingVector {
                start_time: legacy.start_time,
                base_time: legacy.base_time,
                base_price: legacy.base_price,
                apr: legacy.apr,
                price_fix_duration: legacy.price_fix_duration,
            };
        }
    }
    a.pricer.vectors = vectors;
    emit!(OnycPricerSyncedEvent {
        boss: a.boss.key(),
        pricer: a.pricer.key(),
        main_offer: a.main_offer.key(),
        vectors,
        timestamp: Clock::get()?.unix_timestamp,
    });
    Ok(())
}

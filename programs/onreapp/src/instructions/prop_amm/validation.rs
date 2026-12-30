use crate::constants::seeds;
use crate::state::State;
use anchor_lang::prelude::*;

use super::config::PropAmmPairState;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SwapSide {
    Buy,
    Sell,
}

fn resolve_swap_side(
    state: &State,
    token_in_mint: Pubkey,
    token_out_mint: Pubkey,
) -> Result<(SwapSide, Pubkey)> {
    require!(
        token_in_mint != token_out_mint,
        crate::OnreError::InvalidSwapPair
    );

    if token_out_mint == state.onyc_mint && token_in_mint != state.onyc_mint {
        return Ok((SwapSide::Buy, token_in_mint));
    }

    if token_in_mint == state.onyc_mint && token_out_mint != state.onyc_mint {
        return Ok((SwapSide::Sell, token_out_mint));
    }

    Err(error!(crate::OnreError::InvalidSwapPair))
}

/// The pair is the `expected_side` of the canonical offer for its asset, and the
/// pair state belongs to that offer and is enabled.
pub(crate) fn validate_prop_amm_pair_for_side(
    program_id: &Pubkey,
    state: &State,
    prop_amm_pair_state: &PropAmmPairState,
    offer_key: Pubkey,
    token_in_mint: Pubkey,
    token_out_mint: Pubkey,
    expected_side: SwapSide,
) -> Result<()> {
    let (side, asset_mint) = resolve_swap_side(state, token_in_mint, token_out_mint)?;
    let (expected_offer, _) = Pubkey::find_program_address(
        &[seeds::OFFER, asset_mint.as_ref(), state.onyc_mint.as_ref()],
        program_id,
    );
    require_keys_eq!(offer_key, expected_offer, crate::OnreError::OfferMismatch);
    require!(side == expected_side, crate::OnreError::InvalidSwapPair);
    require_keys_eq!(
        prop_amm_pair_state.offer,
        offer_key,
        crate::OnreError::InvalidPropAmmPairState
    );
    require_keys_eq!(
        prop_amm_pair_state.asset_mint,
        asset_mint,
        crate::OnreError::InvalidPropAmmPairState
    );
    require_keys_eq!(
        prop_amm_pair_state.onyc_mint,
        state.onyc_mint,
        crate::OnreError::InvalidPropAmmPairState
    );
    require!(
        prop_amm_pair_state.enabled,
        crate::OnreError::PropAmmPairDisabled
    );
    Ok(())
}

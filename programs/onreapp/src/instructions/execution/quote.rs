use crate::{
    constants::MAX_BASIS_POINTS,
    model::{FeeConfig, OfferDirection, Pricer},
    utils::{
        calculate_fees, calculate_token_out_amount,
        pricing::{get_active_vector_and_current_price, pricing_error},
    },
    OnreError,
};
use anchor_lang::prelude::*;

pub struct OfferQuote {
    pub price: u64,
    pub fee_amount: u64,
    pub net_input_amount: u64,
    pub amount_out: u64,
    pub raw_amount_out: u64,
    pub liquidity_refill_amount: u64,
}

pub(crate) fn configured_input_fee(fee: &FeeConfig, gross_input: u64) -> Result<u64> {
    require!(gross_input > 0, OnreError::InvalidAmount);
    require!(fee.basis_points <= MAX_BASIS_POINTS, OnreError::InvalidFee);
    let fee_amount = calculate_fees(gross_input, fee.basis_points)?
        .token_in_fee_amount
        .max(fee.minimum_fee_amount);
    require!(fee_amount < gross_input, OnreError::InvalidAmount);
    Ok(fee_amount)
}

pub(super) fn quote_offer(
    pricer: &Pricer,
    gross_input: u64,
    fee_amount: u64,
    direction: OfferDirection,
    input_decimals: u8,
    output_decimals: u8,
    now: u64,
) -> Result<OfferQuote> {
    require!(fee_amount < gross_input, OnreError::InvalidAmount);
    let net_input_amount = gross_input - fee_amount;
    let (_, price) = get_active_vector_and_current_price(pricer.vectors.iter().copied(), now)?;
    let amount_out = match direction {
        OfferDirection::AssetToManaged => {
            calculate_token_out_amount(net_input_amount, price, input_decimals, output_decimals)?
        }
        OfferDirection::ManagedToAsset => {
            managed_to_asset_amount(net_input_amount, price, input_decimals, output_decimals)?
        }
    };
    Ok(OfferQuote {
        price,
        fee_amount,
        net_input_amount,
        amount_out,
        raw_amount_out: amount_out,
        liquidity_refill_amount: 0,
    })
}

/// Direct NAV multiplication in `onre-pricing`, rounded down as in legacy
/// redemption pricing. The fee was already deducted, so none is applied here.
fn managed_to_asset_amount(
    amount: u64,
    price: u64,
    input_decimals: u8,
    output_decimals: u8,
) -> Result<u64> {
    let result = onre_pricing::sell::calculate_amount_out_raw(
        amount,
        price,
        0,
        0,
        input_decimals,
        output_decimals,
    )
    .map_err(|error| pricing_error(error, OnreError::MathOverflow))?;
    require!(result > 0, OnreError::InvalidAmount);
    Ok(result)
}

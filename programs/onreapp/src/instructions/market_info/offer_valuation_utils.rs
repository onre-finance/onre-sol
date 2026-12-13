use crate::instructions::{Offer, OfferVector};
use crate::{model::PricingVector, utils::pricing};
use anchor_lang::prelude::*;

pub fn get_active_vector_and_current_price(
    offer: &Offer,
    current_time: u64,
) -> Result<(OfferVector, u64)> {
    let (active_vector, current_price) = pricing::get_active_vector_and_current_price(
        offer.vectors.iter().map(PricingVector::from),
        current_time,
    )?;

    Ok((active_vector.into(), current_price))
}

pub fn compute_offer_current_price(offer: &Offer, current_time: u64) -> Result<u64> {
    let (_, current_price) = get_active_vector_and_current_price(offer, current_time)?;
    Ok(current_price)
}

//! Execution against reusable configuration, alongside the unchanged V2 adapters.

mod accounts;
mod buffer;
mod liquidity;
mod liquidity_target;
mod permissions;
mod prop_amm;
mod quote;
mod settlement;
mod take_offer;
mod validation;

pub use accounts::*;
pub use buffer::ManagedTokenBufferAccruedEvent;
pub(crate) use permissions::authorize;
pub(crate) use quote::configured_input_fee;
pub use take_offer::*;

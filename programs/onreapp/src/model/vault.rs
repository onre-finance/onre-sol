use anchor_lang::prelude::*;

/// Reusable business purpose; instance identity is independent of its consumers.
#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultKind {
    Fee,
    Proceeds,
    Liquidity,
    BufferReserve,
    /// Managed tokens retained from Prop AMM sell haircuts instead of being burned.
    Haircut,
}

/// EVM ConfigurableVault equivalent; distinct name preserves the legacy discriminator.
///
/// The target SPL custody representation is one ATA per (vault PDA, mint).
/// Existing physical vaults are not moved or rebound by this model definition.
#[account]
#[derive(InitSpace, PartialEq)]
pub struct VaultConfig {
    pub kind: VaultKind,
    pub instance_id: u64,
    /// Fixed destination owner; withdrawals pay its ATA for the selected mint.
    /// Fee/Proceeds allow any caller; Liquidity/BufferReserve require State::boss.
    pub withdrawal_destination: Pubkey,
    /// Liquidity target as a fraction of managed-token TVL; zero disables refill.
    pub refill_target_bps: u16,
    /// Share of a buy's net input routed to this vault as its destination, capped
    /// by the remaining refill deficit; the rest goes to proceeds. Zero disables
    /// buy refills, 10,000 fills the whole deficit first.
    pub refill_share_bps: u16,
    pub bump: u8,
    /// Prop AMM hard-wall target as a fraction of managed-token TVL, separate from
    /// the refill target so a vault can be refilled to more than the curve prices
    /// against. Zero means no separate target. See [`VaultConfig::curve_target_bps`].
    pub hard_wall_target_bps: u16,
    /// Zeroed space for fields added by later versions, so existing accounts need
    /// no reallocation.
    pub reserved: [u8; 62],
}

/// TVL fraction the Prop AMM curve treats as its hard wall: the lower of the refill
/// target and the hard-wall target, ignoring one that is zero (not set). Zero when
/// neither is set; the curve then prices against the vault's whole balance.
pub fn curve_target_bps(refill_target_bps: u16, hard_wall_target_bps: u16) -> u16 {
    match (refill_target_bps, hard_wall_target_bps) {
        (0, target) | (target, 0) => target,
        (refill, hard_wall) => refill.min(hard_wall),
    }
}

impl VaultConfig {
    /// See [`curve_target_bps`].
    pub fn curve_target_bps(&self) -> u16 {
        curve_target_bps(self.refill_target_bps, self.hard_wall_target_bps)
    }

    /// Whether `key` is this vault's generic `["vault", kind, instance_id]` address,
    /// as opposed to a token-specific BUFFER vault, which can only hold its own mint.
    pub fn is_generic(&self, key: &Pubkey, program_id: &Pubkey) -> bool {
        Pubkey::create_program_address(
            &[
                super::seeds::VAULT,
                &[self.kind as u8],
                &self.instance_id.to_le_bytes(),
                &[self.bump],
            ],
            program_id,
        )
        .is_ok_and(|address| address == *key)
    }
}

#[cfg(test)]
mod tests {
    use super::curve_target_bps;

    #[test]
    fn curve_target_is_the_lower_set_target() {
        // Refill to 10% of TVL, price the curve against 1%.
        assert_eq!(curve_target_bps(1_000, 100), 100);
        // A hard-wall target above the refill target cannot raise the wall.
        assert_eq!(curve_target_bps(2_000, 3_000), 2_000);
        assert_eq!(curve_target_bps(500, 500), 500);
        // Zero means not set: the other one applies.
        assert_eq!(curve_target_bps(1_000, 0), 1_000);
        assert_eq!(curve_target_bps(0, 100), 100);
        // Neither set: no TVL target, the curve uses the whole balance.
        assert_eq!(curve_target_bps(0, 0), 0);
    }
}

use anchor_lang::prelude::*;

/// EVM BufferState equivalent; distinct name preserves the legacy discriminator.
#[account]
#[derive(InitSpace)]
pub struct ManagedTokenBufferState {
    pub managed_mint: Pubkey,
    pub reserve_vault: Pubkey,
    pub management_fee_vault: Pubkey,
    pub performance_fee_vault: Pubkey,
    pub previous_supply: u64,
    pub performance_fee_high_watermark: u64,
    pub last_accrual_timestamp: i64,
    /// Annual gross rate, scale 6.
    pub gross_apr: u64,
    pub management_fee_basis_points: u16,
    pub performance_fee_basis_points: u16,
    pub performance_fee_high_watermark_enabled: bool,
    pub bump: u8,
    /// Zeroed space for fields added by later versions, so existing accounts need
    /// no reallocation.
    pub reserved: [u8; 128],
}

/// BUFFER policy shared by legacy ONyc and native per-mint modular operations.
#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferSettings {
    /// Annual gross rate, scale 6; maximum 1_000_000.
    pub gross_apr: u64,
    pub management_fee_basis_points: u16,
    pub performance_fee_basis_points: u16,
    pub performance_fee_high_watermark_enabled: bool,
}

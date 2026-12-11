use anchor_lang::{AccountDeserialize, AccountSerialize, AnchorSerialize, Discriminator, Space};
use onreapp::{instructions, model, state};

/// Pin the proposed Borsh wire sizes, including a complete serialize/deserialize pass.
fn check_layout<T: AccountDeserialize + AccountSerialize + Discriminator + Space>(
    body_size: usize,
) {
    assert_eq!(T::DISCRIMINATOR.len(), 8);
    assert_eq!(T::INIT_SPACE, body_size);
    let mut bytes = T::DISCRIMINATOR.to_vec();
    bytes.resize(8 + body_size, 0);
    let account = T::try_deserialize(&mut bytes.as_slice()).unwrap();
    let mut encoded = Vec::new();
    account.try_serialize(&mut encoded).unwrap();
    assert_eq!(encoded, bytes);
}

#[test]
fn model_account_wire_sizes_are_fixed() {
    // Body sizes include the reserved tail of each account (second number).
    check_layout::<model::ManagedTokenConfig>(115 + 128);
    check_layout::<model::Pricer>(443 + 64);
    check_layout::<model::Quoter>(11 + 64);
    // The cadence start shift (u32) took four bytes of PropAmmState's reserve.
    check_layout::<model::PropAmmState>(207 + 124);
    check_layout::<model::FeeConfig>(53 + 64);
    // The hard-wall target took two bytes of VaultConfig's reserve.
    check_layout::<model::VaultConfig>(48 + 62);
    check_layout::<model::ManagedTokenBufferState>(166 + 128);
    check_layout::<model::OfferConfig>(335 + 128);
    check_layout::<model::FulfillmentRequest>(89 + 32);
    check_layout::<model::ManagedTokenSupplyExclusions>(698 + 64);
    check_layout::<model::WhitelistEntry>(65 + 32);
}

#[test]
fn prop_amm_cadence_u0_max_takes_the_front_of_the_reserve() {
    use anchor_lang::prelude::Pubkey;
    // An account as written before the field existed, every field distinct and
    // nonzero, in the earlier layout: ... bump, then 128 zero reserved bytes.
    let mut old = model::PropAmmState::DISCRIMINATOR.to_vec();
    for byte in [1_u8, 2, 3] {
        old.extend([byte; 32]); // quoter, asset_mint, managed_mint
    }
    old.extend(86_400_u64.to_le_bytes()); // config.epoch_duration_seconds
    old.extend(25_000_u32.to_le_bytes()); // config.curve_exponent_scaled
    old.extend(500_u32.to_le_bytes()); // config.cadence_threshold
    old.extend(1_000_u32.to_le_bytes()); // config.cadence_wave_scaled
    old.extend(20_000_u32.to_le_bytes()); // config.wall_sensitivity_scaled
    old.extend(700_u16.to_le_bytes()); // config.curve_peg_haircut_bps
    for value in [11_u128, 12, 13, 14] {
        old.extend(value.to_le_bytes()); // volumes
    }
    old.extend(1_700_000_000_i64.to_le_bytes()); // epoch_start
    old.extend(21_u32.to_le_bytes()); // current_sell_trade_count
    old.extend(22_u32.to_le_bytes()); // current_buy_trade_count
    assert_eq!(old.len(), 210);
    old.push(254); // bump
    old.resize(8 + 203 + 128, 0); // reserved
    assert_eq!(old.len(), 339);

    let state = model::PropAmmState::try_deserialize(&mut old.as_slice()).unwrap();
    assert_eq!(state.cadence_u0_max_scaled, 0);
    assert_eq!(state.reserved, [0; 124]);
    assert_eq!(
        (state.quoter, state.asset_mint, state.managed_mint),
        (
            Pubkey::new_from_array([1; 32]),
            Pubkey::new_from_array([2; 32]),
            Pubkey::new_from_array([3; 32])
        )
    );
    assert_eq!(
        state.config,
        model::PropAmmConfig {
            epoch_duration_seconds: 86_400,
            curve_exponent_scaled: 25_000,
            cadence_threshold: 500,
            cadence_wave_scaled: 1_000,
            wall_sensitivity_scaled: 20_000,
            curve_peg_haircut_bps: 700,
        }
    );
    assert_eq!(
        (
            state.current_sell_value_stable,
            state.current_buy_value_stable,
            state.previous_net_sell_value_stable,
            state.previous_net_buy_value_stable,
            state.epoch_start,
            state.current_sell_trade_count,
            state.current_buy_trade_count,
            state.bump,
        ),
        (11, 12, 13, 14, 1_700_000_000, 21, 22, 254)
    );

    // Setting the field writes bytes 211..215 (with discriminator) and nothing else.
    let mut set = state;
    set.cadence_u0_max_scaled = 0x0102_0304;
    let mut encoded = Vec::new();
    set.try_serialize(&mut encoded).unwrap();
    assert_eq!(encoded.len(), old.len());
    assert_eq!(encoded[..211], old[..211]);
    assert_eq!(encoded[211..215], 0x0102_0304_u32.to_le_bytes());
    assert_eq!(encoded[215..], old[215..]);
}

#[test]
fn model_accounts_cannot_be_mistaken_for_legacy_accounts() {
    let legacy = [
        state::State::DISCRIMINATOR,
        state::PermissionlessAuthority::DISCRIMINATOR,
        state::MarketStats::DISCRIMINATOR,
        state::CirculatingSupplyExcludedAccounts::DISCRIMINATOR,
        state::CirculatingSupplyExcludedBalance::DISCRIMINATOR,
        state::ConfigurableVault::DISCRIMINATOR,
        instructions::Offer::DISCRIMINATOR,
        instructions::RedemptionOffer::DISCRIMINATOR,
        instructions::RedemptionRequest::DISCRIMINATOR,
        instructions::PropAmmPairState::DISCRIMINATOR,
        instructions::BufferState::DISCRIMINATOR,
    ];
    let target = [
        model::ManagedTokenConfig::DISCRIMINATOR,
        model::Pricer::DISCRIMINATOR,
        model::Quoter::DISCRIMINATOR,
        model::PropAmmState::DISCRIMINATOR,
        model::FeeConfig::DISCRIMINATOR,
        model::VaultConfig::DISCRIMINATOR,
        model::ManagedTokenBufferState::DISCRIMINATOR,
        model::OfferConfig::DISCRIMINATOR,
        model::FulfillmentRequest::DISCRIMINATOR,
        model::ManagedTokenSupplyExclusions::DISCRIMINATOR,
        model::WhitelistEntry::DISCRIMINATOR,
    ];
    for (index, discriminator) in target.iter().enumerate() {
        assert!(!legacy.contains(discriminator));
        assert!(!target[..index].contains(discriminator));
    }
}

fn encode(value: impl AnchorSerialize) -> Vec<u8> {
    let mut bytes = Vec::new();
    value.serialize(&mut bytes).unwrap();
    bytes
}

#[test]
fn enum_ordinals_remain_stable_for_pda_seeds_and_clients() {
    let cases = [
        (encode(model::PricingDenomination::Usd), 0),
        (encode(model::OfferAccess::Permissioned), 0),
        (encode(model::OfferAccess::Permissionless), 1),
        (encode(model::OfferAccess::Whitelisted), 2),
        (encode(model::OfferExecution::Instant), 0),
        (encode(model::OfferExecution::Worker), 1),
        (encode(model::OfferDirection::AssetToManaged), 0),
        (encode(model::OfferDirection::ManagedToAsset), 1),
        (encode(model::QuoterKind::Nav), 0),
        (encode(model::QuoterKind::PropAmm), 1),
        (encode(model::VaultKind::Fee), 0),
        (encode(model::VaultKind::Proceeds), 1),
        (encode(model::VaultKind::Liquidity), 2),
        (encode(model::VaultKind::BufferReserve), 3),
    ];
    for (encoded, ordinal) in cases {
        assert_eq!(encoded, vec![ordinal]);
    }
}

#[test]
fn configuration_seed_layouts_are_disjoint() {
    use model::seeds as new;
    use onreapp::constants::seeds as legacy;

    // PDA hashing concatenates seed bytes without delimiters. Model every dynamic
    // byte as a wildcard, including enum tags: this checks all possible values,
    // rather than sampling pubkeys or assuming different seed boundaries suffice.
    fn layout(prefix: &[u8], dynamic_bytes: usize) -> Vec<Option<u8>> {
        prefix
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::repeat_n(None, dynamic_bytes))
            .collect()
    }

    fn can_alias(a: &[Option<u8>], b: &[Option<u8>]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(a, b)| a.is_none() || b.is_none() || a == b)
    }

    let current = [
        layout(new::MANAGED_TOKEN, 32),
        layout(new::PRICER, 32 + 1 + 8),
        layout(new::QUOTER, 1 + 8),
        layout(new::PROP_AMM, 32),
        layout(new::FEE_CONFIG, 8),
        layout(new::VAULT, 1 + 8),
        layout(new::OFFER_CONFIG, 32 + 32 + 8),
        layout(new::FULFILLMENT_REQUEST, 32 + 32 + 8),
        layout(new::BUFFER, 32),
        layout(new::BUFFER_RESERVE, 32),
        layout(new::BUFFER_MANAGEMENT, 32),
        layout(new::BUFFER_PERFORMANCE, 32),
        layout(new::WHITELIST, 32 + 32),
    ];
    let mut previous: Vec<_> = [
        legacy::STATE,
        legacy::OFFER_VAULT_AUTHORITY,
        legacy::PERMISSIONLESS_AUTHORITY,
        legacy::MINT_AUTHORITY,
        legacy::MARKET_STATS,
        legacy::CIRCULATING_SUPPLY_EXCLUDED_ACCOUNTS,
        legacy::CIRCULATING_SUPPLY_EXCLUDED_BALANCE,
        legacy::REDEMPTION_OFFER_VAULT_AUTHORITY,
        legacy::NONCE_ACCOUNT,
        legacy::BUFFER_STATE,
        legacy::RESERVE_VAULT_AUTHORITY,
    ]
    .into_iter()
    .map(|seed| layout(seed, 0))
    .collect();
    previous.extend([
        layout(legacy::OFFER, 32 + 32),
        layout(legacy::REDEMPTION_OFFER, 32 + 32),
        layout(legacy::REDEMPTION_REQUEST, 32 + 32 + 32),
        layout(legacy::PROP_AMM_PAIR_STATE, 32),
    ]);
    use state::ConfigurableVaultKind::*;
    for kind in [
        OfferFee,
        ManagementFee,
        PerformanceFee,
        PropAmmBuyFee,
        OfferProceeds,
        PropAmmProceeds,
        PermissionlessOfferFee,
        RedemptionFee,
        PropAmmSellFee,
    ] {
        previous.push(layout(
            &[legacy::CONFIGURABLE_VAULT, kind.seed()].concat(),
            0,
        ));
    }

    for (index, candidate) in current.iter().enumerate() {
        for other in &current[..index] {
            assert!(!can_alias(candidate, other), "new seed layouts overlap");
        }
        for old in &previous {
            assert!(!can_alias(candidate, old), "new and legacy layouts overlap");
        }
    }
}

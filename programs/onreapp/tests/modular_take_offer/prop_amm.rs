use super::*;

fn pair(f: &Fixture) -> Pubkey {
    let offer: OfferConfig = read(&f.svm, f.offer);
    offer.pressure_state
}

fn routes(f: &mut Fixture, source: usize) -> (Pubkey, Pubkey, Pubkey) {
    let selected = match source {
        0 => {
            f.create_route(
                OfferDirection::ManagedToAsset,
                OfferMode::Permissionless,
                QuoterKind::PropAmm,
                true,
            );
            vault(VaultKind::Liquidity)
        }
        1 => {
            let selected = find_prop_amm_proceeds_vault_pda().0;
            let setup = build_set_configurable_vault_destination_ix(
                &f.boss.pubkey(),
                &selected,
                5,
                &f.boss.pubkey(),
            );
            send_tx(&mut f.svm, &[setup], &[&f.boss]).unwrap();
            f.create_route_with_vault(
                OfferDirection::ManagedToAsset,
                OfferMode::Permissionless,
                QuoterKind::PropAmm,
                Some(selected),
            );
            selected
        }
        _ => {
            let selected = find_redemption_vault_authority_pda().0;
            f.create_route_with_vault(
                OfferDirection::ManagedToAsset,
                OfferMode::Permissionless,
                QuoterKind::PropAmm,
                Some(selected),
            );
            selected
        }
    };
    let sell = f.offer;
    f.create_route_with_vault(
        OfferDirection::AssetToManaged,
        OfferMode::Permissionless,
        QuoterKind::PropAmm,
        Some(selected),
    );
    (f.offer, sell, selected)
}

pub(super) fn init_buffer(f: &mut Fixture) {
    f.initialize_managed_buffer();
}

#[test]
fn one_prop_quoter_prices_both_directions_on_curve_from_every_custody_type() {
    for token_2022 in [false, true] {
        for source in 0..3 {
            for onyc in [false, true] {
                // ONyc's existing mint is SPL Token; external assets can be Token-2022.
                let mut f = Fixture::new(onyc, token_2022);
                f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
                init_buffer(&mut f);
                let (buy, sell, selected) = routes(&mut f, source);
                f.seed_tokens(f.asset, selected, 20_000_000);
                let tracker = pair(&f);
                let instruction = f.take(2_000_000, 1);
                let buy_event = executed_event(&f.send_without_approval(instruction).unwrap());
                assert!(buy_event.amount_out > 495_000_000 && buy_event.amount_out < 990_000_000);
                assert_eq!(buy_event.price, 2_000_000_000);
                assert_eq!(buy_event.proceeds_amount, 1_980_000);
                assert_eq!(buy_event.liquidity_refill_amount, 0);
                let state: PropAmmState = read(&f.svm, tracker);
                assert_eq!(state.current_buy_value_stable, 1_980_000);
                assert_eq!(state.current_sell_trade_count, 0);

                f.offer = sell;
                let instruction = f.take(495_000_000, 1);
                let sell_event = executed_event(&f.send_without_approval(instruction).unwrap());
                assert!(sell_event.amount_out > 0 && sell_event.amount_out < 980_100);
                let state: PropAmmState = read(&f.svm, tracker);
                assert_eq!(state.current_sell_value_stable, 980_100);
                assert_eq!(state.current_buy_value_stable, 1_980_000);
                assert_eq!(state.current_sell_trade_count, 1);
                assert_eq!(
                    f.balance(f.asset, selected, f.asset_program),
                    20_000_000 - sell_event.amount_out
                );
                assert_eq!(sell_event.source_amount, sell_event.amount_out);
                assert_eq!(sell_event.proceeds_amount, 0);
                assert_eq!(
                    f.balance(f.mint, f.user.pubkey(), f.token_program),
                    buy_event.amount_out - 495_000_000
                );
                // ONyc uses the same per-mint BUFFER layout as every other managed mint.
                assert_eq!(
                    read::<ManagedTokenBufferState>(&f.svm, f.buffer()).previous_supply,
                    get_mint_supply(&f.svm, &f.mint)
                );
                assert_eq!(
                    read::<OfferConfig>(&f.svm, buy).quoter,
                    read::<OfferConfig>(&f.svm, sell).quoter
                );
            }
        }
    }
}

#[test]
fn buys_refill_only_the_selected_vault_before_mint_and_route_excess_to_proceeds() {
    for token_2022 in [false, true] {
        for (flow, kind) in [
            (OfferMode::Permissioned, QuoterKind::Nav),
            (OfferMode::Permissionless, QuoterKind::Nav),
        ] {
            for (existing, expected) in [(0, 1_980_000), (500_000, 1_500_000), (3_000_000, 0)] {
                let mut f = Fixture::new(false, token_2022);
                f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
                f.create_route(OfferDirection::AssetToManaged, flow, kind, true);
                edit::<VaultConfig>(&mut f.svm, vault(VaultKind::Liquidity), |v| {
                    v.refill_target_bps = 1000
                });
                if existing > 0 {
                    f.seed_tokens(f.asset, vault(VaultKind::Liquidity), existing);
                }
                let instruction = f.take(2_000_000, 990_000_000);
                let result = if flow == OfferMode::Permissioned {
                    f.send(instruction)
                } else {
                    f.send_without_approval(instruction)
                }
                .unwrap();
                let event = executed_event(&result);
                assert_eq!(event.liquidity_refill_amount, expected);
                assert_eq!(event.proceeds_amount, 1_980_000 - expected);
                assert_eq!(
                    f.balance(f.asset, vault(VaultKind::Liquidity), f.asset_program),
                    existing + expected
                );
                assert_eq!(
                    f.balance(f.asset, vault(VaultKind::Proceeds), f.asset_program),
                    1_980_000 - expected
                );
                assert_eq!(
                    f.balance(f.mint, f.user.pubkey(), f.token_program),
                    990_000_000
                );
            }
        }
    }
}

#[test]
/// As on EVM, the refill target uses the supply before this execution's BUFFER
/// accrual (10 ONyc at NAV 2: 10% of 20 USDC), not after it (11 ONyc: 2.2 USDC),
/// and never the user's pending mint. The accrual itself still runs first.
fn refill_uses_pre_buffer_supply_and_does_not_count_the_pending_user_mint() {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
    init_buffer(&mut f);
    let buffer = f.buffer();
    edit::<ManagedTokenBufferState>(&mut f.svm, buffer, |b| b.gross_apr = 100_000);
    f.create_route(
        OfferDirection::AssetToManaged,
        OfferMode::Permissionless,
        QuoterKind::Nav,
        true,
    );
    edit::<VaultConfig>(&mut f.svm, vault(VaultKind::Liquidity), |v| {
        v.refill_target_bps = 1000
    });
    advance_clock_by(&mut f.svm, 31_536_000);
    let instruction = f.take(5_000_000, 1);
    let event = executed_event(&f.send_without_approval(instruction).unwrap());
    assert_eq!(event.liquidity_refill_amount, 2_000_000);
    assert_eq!(event.proceeds_amount, 2_950_000);
    assert_eq!(
        f.balance(f.mint, f.buffer_vaults()[0], f.token_program),
        1_000_000_000
    );
    assert_eq!(
        read::<ManagedTokenBufferState>(&f.svm, buffer).previous_supply,
        13_475_000_000
    );
}

#[test]
fn failed_prop_execution_rolls_back_pressure_buffer_and_refill() {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
    init_buffer(&mut f);
    let buffer = f.buffer();
    edit::<ManagedTokenBufferState>(&mut f.svm, buffer, |b| b.gross_apr = 100_000);
    f.create_route(
        OfferDirection::AssetToManaged,
        OfferMode::Permissionless,
        QuoterKind::PropAmm,
        true,
    );
    edit::<VaultConfig>(&mut f.svm, vault(VaultKind::Liquidity), |v| {
        v.refill_target_bps = 5000
    });
    f.seed_tokens(f.asset, vault(VaultKind::Liquidity), 6_000_000);
    advance_clock_by(&mut f.svm, 31_536_000);
    let tracker = pair(&f);
    let state_before = f.svm.get_account(&tracker).unwrap().data;
    let buffer_before = f.svm.get_account(&buffer).unwrap().data;
    // BUFFER accrual fits, but user mint exceeds the cap after asset transfers/refill.
    edit::<ManagedTokenConfig>(&mut f.svm, managed(f.mint), |m| {
        m.max_supply = 11_100_000_000
    });
    let instruction = f.take(5_000_000, 1);
    let error = f.send_without_approval(instruction).unwrap_err();
    assert_eq!(
        error.err,
        TransactionError::InstructionError(
            1,
            InstructionError::Custom(6000 + OnreError::MaxSupplyExceeded as u32)
        )
    );
    assert_eq!(f.svm.get_account(&tracker).unwrap().data, state_before);
    assert_eq!(f.svm.get_account(&buffer).unwrap().data, buffer_before);
    assert_eq!(get_mint_supply(&f.svm, &f.mint), 10_000_000_000);
    assert_eq!(
        f.balance(f.asset, f.user.pubkey(), f.asset_program),
        10_000_000
    );
    assert_eq!(
        f.balance(f.asset, vault(VaultKind::Liquidity), f.asset_program),
        6_000_000
    );
}

#[test]
fn sell_solvent_at_discount_still_rejects_insufficient_raw_liquidity_and_slippage() {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.user.pubkey(), 1_000_000_000);
    let (_, sell, selected) = routes(&mut f, 0);
    f.offer = sell;
    f.seed_tokens(f.asset, selected, 1_000_000);
    let tracker = pair(&f);
    let before = f.svm.get_account(&tracker).unwrap().data;
    let instruction = f.take(1_000_000_000, 0);
    assert!(f.send_without_approval(instruction).is_err());
    f.seed_tokens(f.asset, selected, 10_000_000);
    let instruction = f.take(1_000_000_000, 1_980_000);
    let error = f.send_without_approval(instruction).unwrap_err();
    assert_eq!(
        error.err,
        TransactionError::InstructionError(
            1,
            InstructionError::Custom(6000 + OnreError::MinimumOutNotMet as u32)
        )
    );
    assert_eq!(f.svm.get_account(&tracker).unwrap().data, before);
    assert_eq!(
        f.balance(f.mint, f.user.pubkey(), f.token_program),
        1_000_000_000
    );
}

#[test]
fn independent_quoters_do_not_share_pressure_even_when_they_share_custody() {
    let mut f = Fixture::new(false, false);
    let (buy, _, selected) = routes(&mut f, 0);
    let original = pair(&f);
    // A second real quoter instance for the same pair has independent state.
    let quoter = pda(&[
        b"quoter",
        &[QuoterKind::PropAmm as u8],
        &1_u64.to_le_bytes(),
    ]);
    let second = pda(&[b"prop_amm", quoter.as_ref()]);
    let config: PropAmmState = read(&f.svm, original);
    for instruction in [
        ix(
            accounts::CreateQuoter {
                quoter,
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
                system_program: SYSTEM_PROGRAM_ID,
            },
            instruction::CreateQuoter {
                kind: QuoterKind::PropAmm,
                instance_id: 1,
            },
        ),
        ix(
            accounts::CreatePropAmmState {
                quoter,
                managed_token: managed(f.mint),
                asset_mint: f.asset,
                prop_amm_state: second,
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
                system_program: SYSTEM_PROGRAM_ID,
            },
            instruction::CreatePropAmmState {
                config: config.config,
            },
        ),
    ] {
        send_tx(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
    }
    f.offer = buy;
    f.seed_tokens(f.asset, selected, 20_000_000);
    let instruction = f.take(2_000_000, 1);
    f.send_without_approval(instruction).unwrap();
    assert_eq!(
        read::<PropAmmState>(&f.svm, second).current_buy_value_stable,
        0
    );
    assert_eq!(
        read::<PropAmmState>(&f.svm, original).current_buy_value_stable,
        1_980_000
    );
    assert_eq!(f.balance(f.asset, selected, f.asset_program), 20_000_000);
}

pub(super) fn alternate_pricer(f: &mut Fixture) -> Pubkey {
    let selected = price(f.mint, 1);
    let now = get_clock_time(&f.svm);
    for instruction in [
        ix(
            accounts::CreatePricer {
                managed_token: managed(f.mint),
                pricer: selected,
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
                system_program: SYSTEM_PROGRAM_ID,
            },
            instruction::CreatePricer {
                instance_id: 1,
                denomination: PricingDenomination::Usd,
            },
        ),
        ix(
            accounts::AddPricerVector {
                pricer: selected,
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
            },
            instruction::AddPricerVector {
                vector: PricingVector {
                    start_time: now,
                    base_time: now,
                    base_price: 4_000_000_000,
                    apr: 0,
                    price_fix_duration: 86400,
                },
            },
        ),
    ] {
        send_tx(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
    }
    selected
}

#[test]
fn canonical_nav_controls_refill_and_sell_cap_independently_of_offer_nav() {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
    let (_, sell, selected) = routes(&mut f, 0);
    let tracker = pair(&f);
    f.offer = pda(&[
        b"offer_config",
        f.asset.as_ref(),
        f.mint.as_ref(),
        &(OfferMode::Permissioned as u64).to_le_bytes(),
    ]);
    f.create_route(
        OfferDirection::AssetToManaged,
        OfferMode::Permissioned,
        QuoterKind::Nav,
        true,
    );
    let buy = f.offer;
    let link = link_instruction(&f, Some(tracker));
    send_tx(&mut f.svm, &[link], &[&f.boss]).unwrap();
    edit::<VaultConfig>(&mut f.svm, selected, |v| v.refill_target_bps = 1000);
    edit::<PropAmmState>(&mut f.svm, tracker, |p| {
        p.config.curve_exponent_scaled = 20_000;
        p.config.cadence_wave_scaled = 0;
    });
    let alternate = alternate_pricer(&mut f);
    edit::<OfferConfig>(&mut f.svm, buy, |o| o.pricer = alternate);
    let mut instruction = f.take(5_000_000, 1);
    instruction.accounts[2].pubkey = alternate;
    omit_account(&mut instruction, price(f.mint, 0));
    let failed = f.send(instruction).unwrap_err();
    assert_eq!(
        failed.err,
        TransactionError::InstructionError(
            2,
            InstructionError::Custom(6000 + OnreError::IncompatiblePricer as u32)
        )
    );
    let mut instruction = f.take(5_000_000, 1);
    instruction.accounts[2].pubkey = alternate;
    let event = executed_event(&f.send(instruction).unwrap());
    assert_eq!(event.amount_out, 1_237_500_000);
    assert_eq!(event.liquidity_refill_amount, 2_000_000); // canonical NAV 2, not offer NAV 4
    f.seed_tokens(f.asset, selected, 20_000_000);
    f.offer = sell;
    edit::<OfferConfig>(&mut f.svm, sell, |o| o.pricer = alternate);
    let mut instruction = f.take(250_000_000, 1);
    instruction.accounts[2].pubkey = alternate;
    let event = executed_event(&f.send_without_approval(instruction).unwrap());
    // Raw NAV output 990,000; canonical pre-burn target 2,247,500; squared
    // utilization and a 7% peg haircut give this independently calculated vector.
    assert_eq!(event.amount_out, 976_553);
    assert_eq!(
        read::<PropAmmState>(&f.svm, tracker).current_sell_value_stable,
        990_000
    );
}

#[test]
fn onyc_refill_uses_canonical_pricer_nav_and_its_per_mint_excluded_supply() {
    let mut f = Fixture::new(true, false);
    f.initialize_legacy_main_offer(); // legacy main NAV 1 is ignored; canonical Pricer NAV 2
    let excluded = Pubkey::new_unique();
    f.seed_tokens(f.mint, f.boss.pubkey(), 8_000_000_000);
    f.seed_tokens(f.mint, excluded, 2_000_000_000);
    let token_account = derive_ata(&excluded, &f.mint, &f.token_program);
    let instruction = set_exclusions_ix(&f.svm, f.boss.pubkey(), f.mint, &[token_account]);
    send_tx(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
    f.create_route(
        OfferDirection::AssetToManaged,
        OfferMode::Permissionless,
        QuoterKind::Nav,
        true,
    );
    edit::<VaultConfig>(&mut f.svm, vault(VaultKind::Liquidity), |v| {
        v.refill_target_bps = 1000
    });
    let instruction = f.take(2_000_000, 1);
    let event = executed_event(&f.send_without_approval(instruction).unwrap());
    // 10% of 8 circulating ONyc at canonical NAV 2 = 1.6 USDC; the 1% fee
    // leaves 1.98 USDC, so 0.38 USDC goes to proceeds.
    assert_eq!(event.liquidity_refill_amount, 1_600_000);
    assert_eq!(event.proceeds_amount, 380_000);
}

fn link_instruction(f: &Fixture, tracker: Option<Pubkey>) -> Instruction {
    let offer: OfferConfig = read(&f.svm, f.offer);
    ix(
        accounts::SetOfferPressureState {
            offer_config: f.offer,
            quoter: offer.quoter,
            prop_amm_state: tracker,
            state: find_state_pda().0,
            boss: f.boss.pubkey(),
        },
        instruction::SetOfferPressureState {},
    )
}

#[test]
fn nav_link_is_explicit_mandatory_and_relieves_the_configured_curve() {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.user.pubkey(), 2_000_000_000);
    let (_, sell, selected) = routes(&mut f, 0);
    f.seed_tokens(f.asset, selected, 20_000_000);
    let tracker = pair(&f);
    edit::<PropAmmState>(&mut f.svm, tracker, |s| {
        s.current_sell_value_stable = 10_000_000;
        s.config.cadence_wave_scaled = 0;
    });
    // Align the seeded pressure with the runtime epoch.
    let now = get_clock_time(&f.svm) as i64;
    edit::<PropAmmState>(&mut f.svm, tracker, |s| s.epoch_start = now);
    f.offer = sell;
    let before = f.svm.clone();
    let instruction = f.take(250_000_000, 1);
    let pressured = executed_event(&f.send_without_approval(instruction).unwrap()).amount_out;
    f.svm = before;
    // The initial NAV offer uses no liquidity and is unlinked by default.
    f.offer = pda(&[
        b"offer_config",
        f.asset.as_ref(),
        f.mint.as_ref(),
        &(OfferMode::Permissioned as u64).to_le_bytes(),
    ]);
    let instruction = f.take(2_000_000, 990_000_000);
    let snapshot = f.svm.get_account(&tracker).unwrap().data;
    f.send(instruction).unwrap();
    assert_eq!(f.svm.get_account(&tracker).unwrap().data, snapshot);
    let link = link_instruction(&f, Some(tracker));
    send_tx(&mut f.svm, &[link], &[&f.boss]).unwrap();
    let mut instruction = f.take(2_000_000, 990_000_000);
    omit_account(&mut instruction, tracker);
    assert_error(f.send(instruction), OnreError::IncompatibleQuoter);
    let instruction = f.take(2_000_000, 990_000_000);
    let event = executed_event(&f.send(instruction).unwrap());
    assert_eq!(event.amount_out, 990_000_000);
    let state: PropAmmState = read(&f.svm, tracker);
    assert_eq!(state.current_buy_value_stable, 1_980_000);
    assert_eq!(state.current_buy_trade_count, 1);
    f.offer = sell;
    let instruction = f.take(250_000_000, 1);
    let relieved = executed_event(&f.send_without_approval(instruction).unwrap()).amount_out;
    assert!(relieved > pressured);
}

#[test]
fn buy_curve_requires_existing_liquidity_and_honors_slippage() {
    let mut f = Fixture::new(false, false);
    let (_, _, selected) = routes(&mut f, 0);
    let instruction = f.take(2_000_000, 0);
    assert!(f.send_without_approval(instruction).is_err());
    f.seed_tokens(f.asset, selected, 20_000_000);
    let tracker = pair(&f);
    let before = f.svm.get_account(&tracker).unwrap().data;
    let instruction = f.take(2_000_000, 990_000_000);
    assert!(f.send_without_approval(instruction).is_err());
    assert_eq!(f.svm.get_account(&tracker).unwrap().data, before);
    let initial = f.svm.clone();
    let instruction = f.take(2_000_000, 1);
    let normal = executed_event(&f.send_without_approval(instruction).unwrap()).amount_out;
    f.svm = initial;
    let now = get_clock_time(&f.svm) as i64;
    edit::<PropAmmState>(&mut f.svm, tracker, |s| {
        s.epoch_start = now;
        s.current_buy_value_stable = 10_000_000;
    });
    let instruction = f.take(2_000_000, 1);
    let pressured = executed_event(&f.send_without_approval(instruction).unwrap()).amount_out;
    assert!(pressured < normal && normal < 990_000_000);
}

#[test]
fn execution_rejects_cross_pair_and_unconfigured_pressure_accounts() {
    let mut f = Fixture::new(false, false);
    let nav_buy = f.offer;
    let (_, _, selected) = routes(&mut f, 0);
    let correct = pair(&f);
    let config = read::<PropAmmState>(&f.svm, correct).config;
    f.seed_tokens(f.asset, selected, 20_000_000);
    let other_asset = create_mint(&mut f.svm, &f.boss, 6, &f.boss.pubkey());
    let other_managed = create_mint(&mut f.svm, &f.boss, 9, &find_mint_authority_pda().0);
    let register = ix(
        accounts::RegisterManagedToken {
            managed_mint: other_managed,
            managed_token: managed(other_managed),
            state: find_state_pda().0,
            boss: f.boss.pubkey(),
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::RegisterManagedToken {},
    );
    send_tx(&mut f.svm, &[register], &[&f.boss]).unwrap();
    let mut trackers = Vec::new();
    // Include another state with the correct pair: even that cannot substitute
    // for the boss-selected tracker at execution time.
    for (id, asset, mint) in [
        (1_u64, other_asset, f.mint),
        (2, f.asset, other_managed),
        (3, f.asset, f.mint),
    ] {
        let quoter = pda(&[b"quoter", &[QuoterKind::PropAmm as u8], &id.to_le_bytes()]);
        let tracker = pda(&[b"prop_amm", quoter.as_ref()]);
        for instruction in [
            ix(
                accounts::CreateQuoter {
                    quoter,
                    state: find_state_pda().0,
                    boss: f.boss.pubkey(),
                    system_program: SYSTEM_PROGRAM_ID,
                },
                instruction::CreateQuoter {
                    kind: QuoterKind::PropAmm,
                    instance_id: id,
                },
            ),
            ix(
                accounts::CreatePropAmmState {
                    quoter,
                    managed_token: managed(mint),
                    asset_mint: asset,
                    prop_amm_state: tracker,
                    state: find_state_pda().0,
                    boss: f.boss.pubkey(),
                    system_program: SYSTEM_PROGRAM_ID,
                },
                instruction::CreatePropAmmState { config },
            ),
        ] {
            send_tx(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
        }
        trackers.push(tracker);
    }
    f.offer = nav_buy;
    let link = link_instruction(&f, Some(correct));
    send_tx(&mut f.svm, &[link], &[&f.boss]).unwrap();
    let before = f.svm.get_account(&correct).unwrap().data;
    for substitute in trackers {
        let mut instruction = f.take(2_000_000, 1);
        for account in &mut instruction.accounts {
            if account.pubkey == correct {
                account.pubkey = substitute;
            }
        }
        assert_error(f.send(instruction), OnreError::IncompatibleQuoter);
    }
    assert_eq!(f.svm.get_account(&correct).unwrap().data, before);
    let unsolicited = f.take(2_000_000, 1);
    let unlink = link_instruction(&f, None);
    send_tx(&mut f.svm, &[unlink], &[&f.boss]).unwrap();
    assert_error(f.send(unsolicited), OnreError::IncompatibleQuoter);
}

#[test]
fn curve_buy_prices_before_refill_and_records_full_net_input() {
    for token_2022 in [false, true] {
        let mut f = Fixture::new(false, token_2022);
        f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
        let (_, _, selected) = routes(&mut f, 0);
        f.seed_tokens(f.asset, selected, 9_000_000);
        edit::<VaultConfig>(&mut f.svm, selected, |v| v.refill_target_bps = 5000);
        let tracker = pair(&f);
        let instruction = f.take(2_000_000, 1);
        let event = executed_event(&f.send_without_approval(instruction).unwrap());
        assert!(event.amount_out > 0 && event.amount_out < 990_000_000);
        assert_eq!(event.liquidity_refill_amount, 1_000_000);
        assert_eq!(event.proceeds_amount, 980_000);
        assert_eq!(f.balance(f.asset, selected, f.asset_program), 10_000_000);
        let state: PropAmmState = read(&f.svm, tracker);
        assert_eq!(state.current_buy_value_stable, 1_980_000);
        assert_eq!(state.current_buy_trade_count, 1);
    }
}

#[test]
fn standalone_prop_offer_executes_and_pressure_expires_without_reverse_offer() {
    for direction in [
        OfferDirection::ManagedToAsset,
        OfferDirection::AssetToManaged,
    ] {
        let mut f = Fixture::new(false, false);
        // A fresh asset ensures the fixture's initial NAV offer is unrelated.
        f.asset = create_mint(&mut f.svm, &f.boss, 6, &f.boss.pubkey());
        f.seed_tokens(f.mint, f.user.pubkey(), 5_000_000_000);
        f.seed_tokens(f.asset, f.user.pubkey(), 10_000_000);
        f.create_route(
            direction,
            OfferMode::Permissionless,
            QuoterKind::PropAmm,
            true,
        );
        f.seed_tokens(f.asset, vault(VaultKind::Liquidity), 20_000_000);
        let tracker = pair(&f);
        let original: PropAmmState = read(&f.svm, tracker);
        let (gross, value, raw_output, reverse_in, reverse_out) = match direction {
            OfferDirection::ManagedToAsset => (250_000_000, 495_000_u128, 495_000, f.asset, f.mint),
            OfferDirection::AssetToManaged => {
                (1_000_000, 990_000_u128, 495_000_000, f.mint, f.asset)
            }
        };
        for flow in [
            OfferMode::Permissioned,
            OfferMode::Permissionless,
            OfferMode::Worker,
        ] {
            let reverse = pda(&[
                b"offer_config",
                reverse_in.as_ref(),
                reverse_out.as_ref(),
                &(flow as u64).to_le_bytes(),
            ]);
            assert!(f.svm.get_account(&reverse).is_none());
        }
        for delay in [0, original.config.epoch_duration_seconds * 2] {
            if delay > 0 {
                advance_clock_by(&mut f.svm, delay);
            }
            let instruction = f.take(gross, 1);
            let event = executed_event(&f.send_without_approval(instruction).unwrap());
            assert!(event.amount_out > 0 && event.amount_out < raw_output);
            let state: PropAmmState = read(&f.svm, tracker);
            assert_eq!(state.previous_net_buy_value_stable, 0);
            assert_eq!(state.previous_net_sell_value_stable, 0);
            let (same_volume, opposite_volume, same_count, opposite_count) = match direction {
                OfferDirection::ManagedToAsset => (
                    state.current_sell_value_stable,
                    state.current_buy_value_stable,
                    state.current_sell_trade_count,
                    state.current_buy_trade_count,
                ),
                OfferDirection::AssetToManaged => (
                    state.current_buy_value_stable,
                    state.current_sell_value_stable,
                    state.current_buy_trade_count,
                    state.current_sell_trade_count,
                ),
            };
            assert_eq!(
                (same_volume, opposite_volume, same_count, opposite_count),
                (value, 0, 1, 0)
            );
        }
    }
}

#[test]
fn production_usdg_profile_matches_mainnet_simulation_vectors() {
    // Finalized production snapshot 467467063, 2026-11-09 21:23 UTC.
    // Three quote_swap_sell simulations at timestamp 1794259397. Keep the
    // observed production profile, without requiring live RPC in CI.
    let mut f = Fixture::new(true, true);
    init_buffer(&mut f);
    f.seed_tokens(f.mint, f.user.pubkey(), 200_000_000_000_000);
    let (_, sell, selected) = routes(&mut f, 2);
    f.seed_tokens(f.asset, selected, 27_661_097_835_196);
    f.offer = sell;
    let tracker = pair(&f);
    let now = get_clock_time(&f.svm) as i64;
    edit::<Pricer>(&mut f.svm, price(f.mint, 0), |p| {
        p.vectors[0].base_price = 1_164_144_940
    });
    let sell_fee = read::<OfferConfig>(&f.svm, sell).fee_config;
    edit::<FeeConfig>(&mut f.svm, sell_fee, |fee| {
        fee.basis_points = 25;
        fee.minimum_fee_amount = 1_500_000_000;
    });
    edit::<PropAmmState>(&mut f.svm, tracker, |s| {
        s.config = PropAmmConfig {
            epoch_duration_seconds: 86_400,
            curve_exponent_scaled: 21_000,
            cadence_threshold: 150,
            cadence_wave_scaled: 2_000,
            wall_sensitivity_scaled: 20_000,
            curve_peg_haircut_bps: 3_000,
        };
        s.current_sell_value_stable = 161_057_168_028;
        s.previous_net_sell_value_stable = 293_328_564_770;
        s.current_sell_trade_count = 87;
        s.epoch_start = now - 80_454;
    });
    let initial = f.svm.clone();
    for (gross, expected) in [
        (1_813_443_530_854, 2_105_783_113),
        (12_598_660_319_631, 14_627_581_755),
        (100_000_000_000_000, 115_973_906_313),
    ] {
        f.svm = initial.clone();
        let instruction = f.take(gross, expected);
        let event = executed_event(&f.send_without_approval(instruction).unwrap());
        assert_eq!(event.amount_out, expected);
        assert_eq!(event.price, 1_164_144_940);
        assert_eq!(
            f.balance(f.asset, selected, f.asset_program),
            27_661_097_835_196 - expected
        );
        let state: PropAmmState = read(&f.svm, tracker);
        assert_eq!(state.current_sell_trade_count, 88);
        assert_eq!(state.current_buy_value_stable, 0);
    }
}

/// The output `quote` should give for a sell with raw NAV output `raw` against
/// `actual` liquidity and no stored pressure, from the `onre-pricing` primitives.
fn expected_sell(state: &PropAmmState, raw: u64, actual: u64, shift: u128) -> u64 {
    use onre_pricing::hard_wall;
    const SCALE: u128 = 1_000_000_000_000;
    let config = state.config;
    let wall = hard_wall::wall_position(actual, raw as u128, config.wall_sensitivity_scaled)
        .unwrap()
        .min(actual);
    let utilization = raw as u128 * SCALE / wall as u128;
    let base = hard_wall::curve_haircut_scaled(
        utilization,
        config.curve_peg_haircut_bps,
        config.curve_exponent_scaled,
    )
    .unwrap();
    let ramp = (state.current_sell_trade_count as u128 * 10_000 / config.cadence_threshold as u128)
        .min(10_000);
    let wave = config.cadence_wave_scaled as u128 * ramp / 10_000;
    let cadence = hard_wall::cadence_haircut_shifted_scaled(utilization, wave, shift).unwrap();
    (raw as u128 * (SCALE - base.max(cadence)) / SCALE) as u64
}

#[test]
fn cadence_u0_max_lowers_a_sell_in_a_busy_epoch_by_the_shifted_quote() {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.user.pubkey(), 1_000_000_000);
    let (_, sell, selected) = routes(&mut f, 0);
    f.offer = sell;
    f.seed_tokens(f.asset, selected, 20_000_000);
    let tracker = pair(&f);
    let now = get_clock_time(&f.svm) as i64;
    // The issue's model: 500 prior sells this epoch at threshold 500, wave y 0.1.
    edit::<PropAmmState>(&mut f.svm, tracker, |s| {
        s.config.cadence_threshold = 500;
        s.config.cadence_wave_scaled = 1_000;
        s.current_sell_trade_count = 500;
        s.epoch_start = now;
    });
    let busy = f.svm.clone();
    let sell_with = |f: &mut Fixture, u0_max: u32| {
        f.svm = busy.clone();
        if u0_max > 0 {
            let instruction =
                super::admin_updates::set_cadence_u0_max_ix(tracker, f.boss.pubkey(), u0_max);
            send_tx(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
        }
        let state: PropAmmState = read(&f.svm, tracker);
        assert_eq!(state.cadence_u0_max_scaled, u0_max);
        // 0.1 ONyc at NAV 2: about 0.2 USDC against 20 USDC of liquidity.
        let instruction = f.take(100_000_000, 1);
        let event = executed_event(&f.send_without_approval(instruction).unwrap());
        let raw = event.net_input_amount * 2 / 1_000;
        let shift = onre_pricing::hard_wall::cadence_start_shift_scaled(u0_max, 500, 500).unwrap();
        assert_eq!(
            event.amount_out,
            expected_sell(&state, raw, 20_000_000, shift)
        );
        assert_eq!(
            read::<PropAmmState>(&f.svm, tracker).current_sell_trade_count,
            501
        );
        (raw, event.amount_out)
    };
    let (raw, off) = sell_with(&mut f, 0);
    let (_, on) = sell_with(&mut f, 1_000);
    // Golden values, computed independently of `onre-pricing`.
    assert_eq!((raw, off, on), (198_000, 197_502, 194_734));
    // The start shift (1.5686% at u = 0) dominates this ~1% utilization sell.
    assert!(on < off);
    assert!(on as u128 * 1_000_000_000_000 <= raw as u128 * (1_000_000_000_000 - 15_686_274_509));
}

/// Cadence haircut `E(x) × y / 3` at scale 1e12, `E(x) = 8x / (7x + 1)`, with
/// `x = u0 + (1 - u0) × u`: integer arithmetic written here from the formula, not
/// with `onre-pricing`. `y` has scale 10_000. A floor differs from the library's by at
/// most a few 1e-12 units, far below one output unit in this test.
fn reference_cadence(utilization: u128, y: u128, u0: u128) -> u128 {
    const S: u128 = 1_000_000_000_000;
    let x = u0 + (S - u0) * utilization.min(S) / S;
    let eased = 8 * x * S / (7 * x + S);
    eased * y / (3 * 10_000)
}

#[test]
fn cadence_u0_max_lowers_a_buy_in_a_busy_buy_epoch() {
    const S: u128 = 1_000_000_000_000;
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
    let (buy, _, selected) = routes(&mut f, 0);
    f.offer = buy;
    f.seed_tokens(f.asset, selected, 20_000_000);
    let tracker = pair(&f);
    let now = get_clock_time(&f.svm) as i64;
    // 500 prior buys this epoch at threshold 500, wave y 0.1; no sells.
    edit::<PropAmmState>(&mut f.svm, tracker, |s| {
        s.config.cadence_threshold = 500;
        s.config.cadence_wave_scaled = 1_000;
        s.current_buy_trade_count = 500;
        s.current_sell_trade_count = 0;
        s.epoch_start = now;
    });
    let busy = f.svm.clone();
    let buy_with = |f: &mut Fixture, u0_max: u32| {
        f.svm = busy.clone();
        if u0_max > 0 {
            let instruction =
                super::admin_updates::set_cadence_u0_max_ix(tracker, f.boss.pubkey(), u0_max);
            send_tx(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
        }
        // 0.2 USDC, 1% fee: 0.198 USDC net against 20 USDC of liquidity, at NAV 2.
        let instruction = f.take(200_000, 1);
        let event = executed_event(&f.send_without_approval(instruction).unwrap());
        let state: PropAmmState = read(&f.svm, tracker);
        assert_eq!(
            (
                state.current_buy_trade_count,
                state.current_sell_trade_count
            ),
            (501, 0)
        );
        (event.net_input_amount, event.amount_out)
    };
    let (net, off) = buy_with(&mut f, 0);
    let (_, on) = buy_with(&mut f, 1_000);
    // By hand: raw output 198_000 × 10^3 / 2 = 99_000_000 managed units. Wall
    // 20_000_000 × 10_000 / (10_000 + 20_000 × 198_000 / 20_000_000) = 19_611_688,
    // u = 198_000 × 1e12 / 19_611_688 = 10_096_020_291 (about 1%). The base curve,
    // 7% × u^2.5 ≈ 7e-7, is far below the cadence wave, so the cadence decides:
    // u0 = 0.10 × 1e12 at full ramp; y = 1_000.
    let raw = net as u128 * 1_000 / 2;
    let u = 10_096_020_291;
    let expected = |u0| (raw * (S - reference_cadence(u, 1_000, u0)) / S) as u64;
    assert_eq!(
        (net, raw, expected(0), expected(S / 10)),
        (198_000, 99_000_000, 98_751_058, 97_367_048)
    );
    assert_eq!((off, on), (98_751_058, 97_367_048));
    assert!(on < off);
}

#[test]
fn prop_amm_sell_burns_only_the_paid_share_and_retains_the_haircut() {
    use super::mint_multisig::{expect_error, send};
    for token_2022 in [false, true] {
        let mut f = Fixture::new(false, token_2022);
        f.seed_tokens(f.mint, f.user.pubkey(), 1_000_000_000);
        let (buy, sell, selected) = routes(&mut f, 0);
        f.offer = sell;
        let haircut = vault(VaultKind::Haircut);
        let config: OfferConfig = read(&f.svm, sell);
        assert_eq!(config.haircut_vault, haircut);
        f.seed_tokens(f.asset, selected, 10_000_000);
        let supply_before = get_mint_supply(&f.svm, &f.mint);

        let instruction = f.take(1_000_000_000, 1);
        let event = executed_event(&f.send_without_approval(instruction).unwrap());
        // Raw NAV output at NAV 2: net × 2 / 1_000 asset units; the curve pays less.
        let net = event.net_input_amount as u128;
        let raw = net * 2 / 1_000;
        let paid = event.amount_out as u128;
        assert!(paid < raw);
        let burned = (net * paid).div_ceil(raw) as u64;
        let retained = event.net_input_amount - burned;
        assert!(retained > 0);
        assert_eq!(event.haircut_amount, retained);
        assert_eq!(f.balance(f.mint, haircut, f.token_program), retained);
        assert_eq!(get_mint_supply(&f.svm, &f.mint), supply_before - burned);
        assert_eq!(
            f.balance(f.mint, vault(VaultKind::Fee), f.token_program),
            event.fee_amount
        );

        // A haircut vault belongs only on Prop AMM sells without a destination.
        let buy_config: OfferConfig = read(&f.svm, buy);
        let instruction = ix(
            accounts::UpdateOfferConfig {
                offer_config: buy,
                pricer: buy_config.pricer,
                quoter: buy_config.quoter,
                prop_amm_state: buy_config.pressure_state(),
                fee_config: buy_config.fee_config,
                proceeds_vault: buy_config.proceeds_vault,
                source_vault: buy_config.source_vault(),
                destination_vault: buy_config.destination_vault(),
                haircut_vault: Some(haircut),
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
            },
            instruction::UpdateOfferConfig {},
        );
        let boss = f.boss.insecure_clone();
        expect_error(
            send(&mut f.svm, &[instruction], &[&boss]),
            OnreError::UnexpectedHaircutVault,
        );

        // Retained haircut tokens are withdrawn by the boss only.
        let rogue = Keypair::new();
        f.svm.airdrop(&rogue.pubkey(), INITIAL_LAMPORTS).unwrap();
        let withdraw = |caller: Pubkey| {
            ix(
                accounts::WithdrawVaultConfig {
                    vault: haircut,
                    mint: f.mint,
                    vault_token_account: derive_ata(&haircut, &f.mint, &f.token_program),
                    destination: f.boss.pubkey(),
                    destination_token_account: derive_ata(
                        &f.boss.pubkey(),
                        &f.mint,
                        &f.token_program,
                    ),
                    caller,
                    state: find_state_pda().0,
                    token_program: f.token_program,
                    associated_token_program: ATA_PROGRAM_ID,
                    system_program: SYSTEM_PROGRAM_ID,
                },
                instruction::WithdrawVaultConfig { amount: 0 },
            )
        };
        let instruction = withdraw(rogue.pubkey());
        expect_error(
            send(&mut f.svm, &[instruction], &[&rogue]),
            OnreError::InvalidBoss,
        );
        let instruction = withdraw(f.boss.pubkey());
        send(&mut f.svm, &[instruction], &[&boss]).unwrap();
        assert_eq!(f.balance(f.mint, haircut, f.token_program), 0);
    }
}

/// Output of the same Prop AMM sell with the source vault's refill target and
/// hard-wall target set to `refill` and `hard_wall` bps of TVL.
fn sell_output_with_targets(refill: u16, hard_wall: u16) -> u64 {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.boss.pubkey(), 10_000_000_000);
    init_buffer(&mut f);
    let (_, sell, selected) = routes(&mut f, 0);
    f.seed_tokens(f.asset, selected, 20_000_000);
    // The user buys ONyc while no target is set, so every scenario starts equal.
    let instruction = f.take(2_000_000, 1);
    f.send_without_approval(instruction).unwrap();
    edit::<VaultConfig>(&mut f.svm, selected, |v| {
        v.refill_target_bps = refill;
        v.hard_wall_target_bps = hard_wall;
    });
    f.offer = sell;
    // 0.1 ONyc at NAV 2: about 0.2 USDC against a TVL of about 22 USDC.
    let instruction = f.take(100_000_000, 1);
    executed_event(&f.send_without_approval(instruction).unwrap()).amount_out
}

#[test]
fn curve_prices_against_the_lower_of_the_refill_and_hard_wall_targets() {
    let no_target = sell_output_with_targets(0, 0);
    let refill_10 = sell_output_with_targets(1_000, 0);
    let wall_1 = sell_output_with_targets(0, 100);
    // A tighter wall means higher utilization and a larger haircut.
    assert!(wall_1 < refill_10 && refill_10 <= no_target);

    // Refill to 10% of TVL, but price the curve against 1%: the hard-wall target wins.
    assert_eq!(sell_output_with_targets(1_000, 100), wall_1);
    // A hard-wall target above the refill target cannot widen the wall.
    assert_eq!(
        sell_output_with_targets(2_000, 3_000),
        sell_output_with_targets(2_000, 0)
    );
    // Without a hard-wall target the refill target applies, as before.
    assert_eq!(sell_output_with_targets(1_000, 0), refill_10);
}

#[test]
fn hard_wall_target_is_a_liquidity_vault_setting_within_bounds() {
    let mut f = Fixture::new(false, false);
    let boss = f.boss.insecure_clone();
    let create = |kind: VaultKind, id: u64, hard_wall: u16| {
        ix(
            accounts::CreateVaultConfig {
                vault: pda(&[b"vault", &[kind as u8], &id.to_le_bytes()]),
                state: find_state_pda().0,
                boss: boss.pubkey(),
                system_program: SYSTEM_PROGRAM_ID,
            },
            instruction::CreateVaultConfig {
                kind,
                instance_id: id,
                withdrawal_destination: boss.pubkey(),
                refill_target_bps: 0,
                refill_share_bps: 0,
                hard_wall_target_bps: hard_wall,
            },
        )
    };
    for (kind, id, hard_wall) in [
        (VaultKind::Liquidity, 7, 10_001), // above 100%
        (VaultKind::Proceeds, 7, 100),     // only Liquidity vaults have targets
        (VaultKind::Fee, 7, 100),
        (VaultKind::Haircut, 7, 100),
    ] {
        let error = send_tx(&mut f.svm, &[create(kind, id, hard_wall)], &[&boss]).unwrap_err();
        assert_eq!(
            error.err,
            TransactionError::InstructionError(
                1,
                InstructionError::Custom(6000 + OnreError::InvalidAmount as u32)
            )
        );
    }
    send_tx(
        &mut f.svm,
        &[create(VaultKind::Liquidity, 7, 100)],
        &[&boss],
    )
    .unwrap();
    let key = pda(&[
        b"vault",
        &[VaultKind::Liquidity as u8],
        &7_u64.to_le_bytes(),
    ]);
    assert_eq!(read::<VaultConfig>(&f.svm, key).hard_wall_target_bps, 100);

    // The update replaces it, and a change of only this setting is not "no change".
    let update = |hard_wall: u16| {
        ix(
            accounts::UpdateVaultConfig {
                vault: key,
                state: find_state_pda().0,
                boss: boss.pubkey(),
            },
            instruction::UpdateVaultConfig {
                withdrawal_destination: boss.pubkey(),
                refill_target_bps: 0,
                refill_share_bps: 0,
                hard_wall_target_bps: hard_wall,
            },
        )
    };
    advance_slot(&mut f.svm);
    send_tx(&mut f.svm, &[update(250)], &[&boss]).unwrap();
    assert_eq!(read::<VaultConfig>(&f.svm, key).hard_wall_target_bps, 250);
    advance_slot(&mut f.svm);
    let error = send_tx(&mut f.svm, &[update(250)], &[&boss]).unwrap_err();
    assert_eq!(
        error.err,
        TransactionError::InstructionError(
            1,
            InstructionError::Custom(6000 + OnreError::NoChange as u32)
        )
    );
}

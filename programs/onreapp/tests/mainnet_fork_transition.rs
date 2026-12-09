//! `docs/MODULAR_TRANSITION_CHECKLIST.md`, step by step, on a mainnet snapshot.
//!
//! Each test starts from the accounts and the binary that run on mainnet, performs
//! the checklist up to some step, and checks what the checklist promises there:
//! partners see no change, old and new give the same result, the market stats hold,
//! every setting can still be changed, and a wrong order fails without damage.
mod common;
#[path = "mainnet_fork/mod.rs"]
mod fork;

use anchor_lang::{__private::base64, Discriminator};
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use fork::modular::*;
use fork::*;
use onreapp::instructions::{
    BufferState, CirculatingSupplyExcludedBalanceUpdatedEvent,
    ManagedTokenSupplyExclusionsUpdatedEvent, PropAmmPairState,
};
use onreapp::model::*;
use onreapp::state::{CirculatingSupplyExcludedBalance, MarketStats};
use onreapp::OnreError;
use solana_sdk::{instruction::Instruction, pubkey::Pubkey, signature::Keypair, signer::Signer};

const USER: u8 = 10;
const OTHER: u8 = 11;
/// 50M of each stablecoin (6 decimals) and 50k ONyc (9 decimals).
const FUNDS: u64 = 50_000_000_000_000;

/// A world whose legacy BUFFER accrues, so an accrual left out anywhere changes
/// supply and shows up in every comparison. Mainnet runs the BUFFER at zero APR;
/// here it is 25%, above the NAV's own rate, which is what the BUFFER mints for.
fn accruing(stage: Stage) -> World {
    let mut world = World::at(Stage::Upgraded);
    let boss = world.fork.boss.pubkey();
    world.boss_each(vec![
        build_set_buffer_gross_yield_ix(&boss, &main_offer(), &ONYC, 250_000),
        build_set_buffer_fee_config_ix(&boss, &main_offer(), &ONYC, 100, 1_000, true),
    ]);
    world.advance_to(stage);
    world
}

/// The NAV the active vector of `vectors` gives at `now`.
fn vector_price(vectors: &[(u64, u64, u64, u64, u64)], now: u64) -> u64 {
    let (_, base_time, base_price, apr, duration) = vectors
        .iter()
        .filter(|vector| vector.0 != 0 && vector.0 <= now)
        .max_by_key(|vector| vector.0)
        .expect("an active vector");
    onre_pricing::calculate_step_price_at(*apr, *base_price, *base_time, *duration, now).unwrap()
}

fn main_offer_price(fork: &Fork) -> u64 {
    let vectors: Vec<_> = read_offer(&fork.svm, &USDC, &ONYC)
        .vectors
        .iter()
        .map(|v| {
            (
                v.start_time,
                v.base_time,
                v.base_price,
                v.apr,
                v.price_fix_duration,
            )
        })
        .collect();
    vector_price(&vectors, fork.now() as u64)
}

fn pricer_price(fork: &Fork) -> u64 {
    let vectors: Vec<_> = fork
        .read::<Pricer>(&pricer())
        .vectors
        .iter()
        .map(|v| {
            (
                v.start_time,
                v.base_time,
                v.base_price,
                v.apr,
                v.price_fix_duration,
            )
        })
        .collect();
    vector_price(&vectors, fork.now() as u64)
}

fn stats(fork: &Fork) -> MarketStats {
    read_market_stats(&fork.svm)
}

/// The values of the stats, without the slot and time they were written at.
fn stats_values(fork: &Fork) -> (u64, u64, u64, i64, u64) {
    let stats = stats(fork);
    (
        stats.apy,
        stats.circulating_supply,
        stats.nav,
        stats.nav_adjustment,
        stats.tvl,
    )
}

fn excluded_balance(fork: &Fork) -> u64 {
    legacy_excluded_token_accounts(fork)
        .iter()
        .map(|account| fork.token_amount(account))
        .sum()
}

/// The stats describe the chain: NAV is `price`, circulating supply is the mint
/// supply less the excluded accounts, and TVL is their product.
fn assert_stats_hold(fork: &Fork, price: u64, what: &str) {
    let stats = stats(fork);
    let circulating = fork.supply(&ONYC) - excluded_balance(fork);
    assert_eq!(stats.nav, price, "{what}: NAV");
    assert_eq!(
        stats.circulating_supply, circulating,
        "{what}: circulating supply"
    );
    assert_eq!(
        stats.tvl as u128,
        circulating as u128 * price as u128 / 1_000_000_000,
        "{what}: TVL"
    );
}

/// What one action changed for the user and for the token.
#[derive(Debug, PartialEq, Eq)]
struct Effect {
    ok: bool,
    usdc: i128,
    usdg: i128,
    onyc: i128,
    supply: u64,
    /// APY, circulating supply, NAV, NAV adjustment and TVL of the legacy singleton.
    stats: (u64, u64, u64, i64, u64),
    legacy_buffer: Vec<u8>,
    legacy_buffer_tokens: [u64; 3],
}

/// Runs `action` on a copy of `world` and reports its effect.
fn effect(world: &World, user: &Keypair, action: impl FnOnce(&mut World) -> Outcome) -> Effect {
    let mut copy = world.copy();
    let who = user.pubkey();
    let before = [USDC, USDG, ONYC].map(|mint| copy.fork.balance(&who, &mint) as i128);
    let outcome = action(&mut copy);
    let after = [USDC, USDG, ONYC].map(|mint| copy.fork.balance(&who, &mint) as i128);
    let data = |address: Pubkey| copy.fork.svm.get_account(&address).unwrap().data;
    Effect {
        ok: outcome.ok(),
        usdc: after[0] - before[0],
        usdg: after[1] - before[1],
        onyc: after[2] - before[2],
        supply: copy.fork.supply(&ONYC),
        stats: stats_values(&copy.fork),
        legacy_buffer: data(find_buffer_state_pda().0),
        legacy_buffer_tokens: legacy_buffer_tokens()
            .map(|account| copy.fork.token_amount(&account)),
    }
}

fn legacy(world: &mut World, instructions: Vec<Instruction>, signer: &Keypair) -> Outcome {
    world.fork.send(&instructions, &[signer])
}

// ------------------------------------------------------- A. the upgrade

#[test]
fn step_1_mint_to_with_the_new_account_list_works_before_and_after_the_upgrade() {
    // Callers can switch to the new account list before the upgrade: the deployed
    // program ignores the trailing accounts and mints the same amount.
    let mut world = World::at(Stage::Mainnet);
    let boss = world.boss();
    let old_list = |fork: &Fork| {
        let mut instruction = mint_to(fork, &fork.boss.pubkey(), 5_000_000_000).remove(0);
        instruction
            .accounts
            .truncate(DEPLOYED_MINT_TO_ACCOUNT_COUNT);
        instruction
    };
    let new_list = |fork: &Fork| mint_to(fork, &fork.boss.pubkey(), 5_000_000_000).remove(0);

    let with_old = effect(&world, &boss, |w| {
        let instruction = old_list(&w.fork);
        w.fork.send(&[instruction], &[&w.boss()])
    });
    let with_new = effect(&world, &boss, |w| {
        let instruction = new_list(&w.fork);
        w.fork.send(&[instruction], &[&w.boss()])
    });
    assert!(with_old.ok && with_new.ok);
    assert_eq!(with_old, with_new, "deployed program: old and new list");
    assert_eq!(with_new.onyc, 5_000_000_000);

    // After the upgrade the new list mints the same; the old list is rejected and
    // changes nothing.
    world.advance_to(Stage::Upgraded);
    let upgraded = effect(&world, &boss, |w| {
        let instruction = new_list(&w.fork);
        w.fork.send(&[instruction], &[&w.boss()])
    });
    assert_eq!(
        upgraded, with_new,
        "new list: deployed and upgraded program"
    );
    let stale = effect(&world, &boss, |w| {
        let instruction = old_list(&w.fork);
        w.fork.send(&[instruction], &[&w.boss()])
    });
    assert!(
        !stale.ok,
        "the old account list must fail after the upgrade"
    );
    assert_eq!(stale.onyc, 0);
}

// ------------------------------------- B. registration changes nothing legacy

/// A fixed run of legacy activity: buys, Prop AMM trades, a redemption that is
/// filled and one that is cancelled, a settle, a mint and a stats refresh.
fn legacy_activity(world: &mut World, user: &Keypair, round: u64) -> Vec<Outcome> {
    let who = user.pubkey();
    let (boss, worker) = (world.boss(), world.worker());
    let id = format!("round-{round}");
    let other = format!("cancel-{round}");
    let mut outcomes = Vec::new();
    let mut run = |world: &mut World, instructions: Vec<Instruction>, signer: &Keypair| {
        world.fork.advance(977);
        outcomes.push(world.fork.send(&instructions, &[signer]));
    };
    run(
        world,
        buy_permissionless(&who, &USDC, 250_000_000_000 + round),
        user,
    );
    run(
        world,
        buy_permissionless(&who, &USDG, 75_000_000_000 + round),
        user,
    );
    run(world, buy_direct(&who, &USDC, 1_000_000 + round), user);
    run(world, swap_buy(&who, 40_000_000_000 + round, 0), user);
    run(world, swap_sell(&who, 900_000_000_000 + round, 0), user);
    run(
        world,
        redeem_create(&who, &USDC, 3_000_000_000 + round, &id),
        user,
    );
    run(
        world,
        redeem_create(&who, &USDG, 2_000_000_000 + round, &other),
        user,
    );
    run(
        world,
        redeem_fulfill(&worker.pubkey(), &who, &USDC, &id, 3_000_000_000 + round),
        &worker,
    );
    run(
        world,
        redeem_cancel(&who, &who, &worker.pubkey(), &USDG, &other),
        user,
    );
    run(world, settle(&worker.pubkey()), &worker);
    let instruction = mint_to(&world.fork, &boss.pubkey(), 7_000_000_000 + round);
    run(world, instruction, &boss);
    run(world, refresh(&who), user);
    outcomes
}

/// Brings two worlds to the same slot and the same approver, the one legacy setting
/// the preparation changes, so that everything else can be compared byte for byte.
fn align(plain: &mut World, prepared: &mut World) {
    let boss = plain.fork.boss.pubkey();
    if plain.fork.state().approver1 != prepared.fork.state().approver1 {
        let approver = prepared.approver.pubkey();
        let add = build_add_approver_ix(&boss, &approver);
        let signer = plain.boss();
        plain.fork.must(&[add], &[&signer]);
    }
    let slot = plain.fork.slot().max(prepared.fork.slot()) + 1;
    plain.fork.warp_to_slot(slot);
    prepared.fork.warp_to_slot(slot);
}

fn assert_same_outcomes(a: &[Outcome], b: &[Outcome], what: &str) {
    for (step, (x, y)) in a.iter().zip(b).enumerate() {
        assert_eq!(x, y, "{what}, step {step}");
    }
}

fn remove_exclusion_refresh_event(outcomes: &mut [Outcome], discriminator: &[u8]) {
    let mut count = 0;
    for outcome in outcomes {
        outcome.events.retain(|event| {
            let refresh = STANDARD.decode(event).unwrap().starts_with(discriminator);
            count += usize::from(refresh);
            !refresh
        });
    }
    assert_eq!(count, 1, "mint_to must report one exclusion refresh");
}

#[test]
fn steps_3_to_11_change_nothing_for_legacy_users() {
    // The same legacy activity on a fork that was only upgraded and on one that
    // went through every preparation step gives the same trading events, balances
    // and account bytes. The mint refresh event identifies its exclusion source.
    let mut plain = accruing(Stage::Upgraded);
    let mut prepared = accruing(Stage::SideBySide);
    let users = [&mut plain, &mut prepared].map(|world| world.trader(USER, FUNDS));
    align(&mut plain, &mut prepared);
    let watched: Vec<Pubkey> = [USDC, USDG, ONYC]
        .iter()
        .map(|mint| ata(&users[0].pubkey(), mint))
        .collect();
    // The preparation funds and uses the boss's stablecoin accounts for the modular
    // liquidity; nothing else in the snapshot may differ.
    let boss = plain.fork.boss.pubkey();
    let prepared_only = [ata(&boss, &USDC), ata(&boss, &USDG)];
    let same_state = |plain: &World, prepared: &World, what: &str| {
        let (a, b) = (
            plain.fork.accounts(&watched),
            prepared.fork.accounts(&watched),
        );
        for (address, data) in &a {
            if prepared_only.contains(address) {
                continue;
            }
            // Step 6 rewrites the excluded-balance cache: same amount, new time.
            if *address == find_circulating_supply_excluded_balance_pda().0 {
                assert_eq!(data[8..16], b[address][8..16], "{what}: excluded amount");
                continue;
            }
            assert!(b[address] == *data, "{what}: account {address} differs");
        }
    };
    same_state(&plain, &prepared, "after the preparation");
    for round in 0..4 {
        let mut a = legacy_activity(&mut plain, &users[0], round);
        let mut b = legacy_activity(&mut prepared, &users[1], round);
        remove_exclusion_refresh_event(
            &mut a,
            CirculatingSupplyExcludedBalanceUpdatedEvent::DISCRIMINATOR,
        );
        remove_exclusion_refresh_event(
            &mut b,
            ManagedTokenSupplyExclusionsUpdatedEvent::DISCRIMINATOR,
        );
        assert_same_outcomes(&a, &b, &format!("round {round}"));
        assert!(a.iter().all(Outcome::ok), "round {round}: {a:?}");
        same_state(&plain, &prepared, &format!("round {round}"));
        let legacy_pda = find_circulating_supply_excluded_balance_pda().0;
        let legacy: CirculatingSupplyExcludedBalance = plain.fork.read(&legacy_pda);
        let mirror: CirculatingSupplyExcludedBalance = prepared.fork.read(&legacy_pda);
        let per_mint: ManagedTokenSupplyExclusions = prepared.fork.read(&exclusions(&ONYC));
        assert_eq!(legacy.last_updated_slot, mirror.last_updated_slot);
        assert_eq!(legacy.last_updated_at, mirror.last_updated_at);
        assert_eq!(mirror.amount, per_mint.excluded_amount);
        assert_eq!(mirror.last_updated_slot, per_mint.last_updated_slot);
        assert_eq!(mirror.last_updated_at, per_mint.last_updated_at);
    }
}

#[test]
fn each_preparation_step_alone_leaves_the_legacy_stats_and_buys_unchanged() {
    let mut world = accruing(Stage::Upgraded);
    let user = world.trader(USER, FUNDS);
    let reference = effect(&world, &user, |w| {
        legacy(
            w,
            buy_permissionless(&user.pubkey(), &USDC, 123_456_789),
            &user,
        )
    });
    assert!(reference.ok);
    let boss = world.fork.boss.pubkey();
    world.boss_each(vec![build_add_approver_ix(&boss, &world.approver.pubkey())]);
    let steps: [(&str, fn(&Fork) -> Vec<Instruction>); 6] = [
        ("3-4 register", step_register),
        ("5 pricer", step_pricer),
        ("6 exclusions", step_exclusions),
        ("7 market stats", step_stats),
        ("8 per-mint BUFFER", step_buffer),
        ("10 components", step_components),
    ];
    for (name, step) in steps {
        let before = world.fork.accounts(&[]);
        let instructions = step(&world.fork);
        world.boss_each(instructions);
        let after = world.fork.accounts(&[]);
        for (address, data) in &before {
            // Step 6 rewrites the legacy excluded-balance cache with the same amount.
            if *address == find_circulating_supply_excluded_balance_pda().0 && name.starts_with('6')
            {
                assert_eq!(data[8..16], after[address][8..16], "excluded amount");
                continue;
            }
            assert!(after[address] == *data, "step {name} changed {address}");
        }
        let now = effect(&world, &user, |w| {
            legacy(
                w,
                buy_permissionless(&user.pubkey(), &USDC, 123_456_789),
                &user,
            )
        });
        assert_eq!(now.ok, reference.ok, "step {name}");
        assert_eq!(now.onyc, reference.onyc, "step {name}: legacy buy output");
        assert_eq!(now.supply, reference.supply, "step {name}: supply");
    }
}

#[test]
fn step_4_fails_with_no_change_when_the_caps_are_already_equal() {
    // Mainnet has no caps in `State`, and registration starts with none, so the
    // step has nothing to set. A cap set later is copied by the step.
    let mut world = World::at(Stage::Upgraded);
    let boss = world.boss();
    assert_eq!(
        (
            world.fork.state().max_supply,
            world.fork.state().max_mint_amount
        ),
        (0, 0)
    );
    world.boss_each(vec![register(&boss.pubkey(), &ONYC)]);
    let outcome = world
        .fork
        .send_v0(&[set_mint_limits(&boss.pubkey(), 0, 0)], &[&boss]);
    assert!(outcome.is(OnreError::NoChange), "{outcome:?}");

    let supply = world.fork.supply(&ONYC);
    world.boss_each(vec![
        build_configure_max_supply_ix(&boss.pubkey(), supply + 1_000_000_000),
        build_configure_max_mint_amount_ix(&boss.pubkey(), 500_000_000),
    ]);
    let state = world.fork.state();
    world.boss_each(vec![set_mint_limits(
        &boss.pubkey(),
        state.max_supply,
        state.max_mint_amount,
    )]);
    let config: ManagedTokenConfig = world.fork.read(&managed(&ONYC));
    assert_eq!(
        config.mint_limits(),
        (state.max_supply, state.max_mint_amount)
    );
}

#[test]
fn step_5_the_pricer_is_an_exact_copy_and_cannot_be_edited_before_the_switch() {
    let mut world = World::at(Stage::Registered);
    let boss = world.boss();
    let offer = read_offer(&world.fork.svm, &USDC, &ONYC);
    let pricer_account: Pricer = world.fork.read(&pricer());
    for (legacy, copied) in offer.vectors.iter().zip(pricer_account.vectors.iter()) {
        assert_eq!(
            (
                legacy.start_time,
                legacy.base_time,
                legacy.base_price,
                legacy.apr,
                legacy.price_fix_duration
            ),
            (
                copied.start_time,
                copied.base_time,
                copied.base_price,
                copied.apr,
                copied.price_fix_duration
            )
        );
    }
    assert_eq!(main_offer_price(&world.fork), pricer_price(&world.fork));

    // Nobody can move the copy away from the main offer: not by adding a vector,
    // not by copying from another offer.
    let now = world.fork.now() as u64;
    let vector = PricingVector {
        start_time: now + 10,
        base_time: now + 10,
        base_price: 2_000_000_000,
        apr: 0,
        price_fix_duration: 86_400,
    };
    let outcome = world.fork.send_v0(
        &[add_pricer_vector(&boss.pubkey(), &pricer(), vector)],
        &[&boss],
    );
    assert!(
        outcome.is(OnreError::OnycPricerFollowsMainOffer),
        "{outcome:?}"
    );
    let other_offer = find_offer_pda(&USDG, &ONYC).0;
    let outcome = world
        .fork
        .send_v0(&[sync_pricer_from(&boss.pubkey(), &other_offer)], &[&boss]);
    assert!(
        !outcome.ok(),
        "copying from an offer that is not the main offer"
    );

    // Other ONyc Pricers take vectors as usual.
    world.boss_each(vec![
        create_pricer(&boss.pubkey(), &ONYC, 7),
        add_pricer_vector(&boss.pubkey(), &pricer_at(&ONYC, 7), vector),
    ]);
}

// ---------------------------------------------- C. both systems side by side

#[test]
fn step_10_copies_the_legacy_prop_amm_sell_minimum_to_its_own_fee_config() {
    let world = World::at(Stage::SideBySide);
    let legacy_pair = find_prop_amm_pair_state_pda(&find_offer_pda(&USDG, &ONYC).0).0;
    let legacy: PropAmmPairState = world.fork.read(&legacy_pair);
    assert!(legacy.minimum_sell_haircut_onyc > 0);

    let sell: OfferConfig = world.fork.read(&offers::amm_sell());
    let sell_fee: FeeConfig = world.fork.read(&sell.fee_config);
    assert_eq!(
        sell_fee.minimum_fee_amount,
        legacy.minimum_sell_haircut_onyc
    );

    for parts in mirror_offers(&world.fork) {
        let address = offer_config(&parts.token_in, &parts.token_out, parts.instance);
        if address == offers::amm_sell() {
            continue;
        }
        let offer: OfferConfig = world.fork.read(&address);
        let fee: FeeConfig = world.fork.read(&offer.fee_config);
        assert_ne!(offer.fee_config, sell.fee_config);
        assert_eq!(fee.minimum_fee_amount, 0, "offer {address}");
    }
}

#[test]
fn legacy_and_modular_buys_give_the_same_result_at_every_size() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let mut compared = 0;
    for elapsed in [0_u64, 3_600, 86_400, 9 * 86_400] {
        world.fork.advance(elapsed);
        for asset in [USDC, USDG] {
            for amount in [
                1_u64,
                7,
                999,
                1_000_000,
                123_456_789,
                250_000_000_000,
                30_000_000_000_000,
            ] {
                let old = effect(&world, &user, |w| {
                    legacy(w, buy_permissionless(&who, &asset, amount), &user)
                });
                let new = effect(&world, &user, |w| {
                    let take = w.take(&offers::buy(&asset), &who, amount);
                    w.send_take(&user, take)
                });
                assert_eq!(old, new, "permissionless {asset} {amount} after {elapsed}s");

                let old = effect(&world, &user, |w| {
                    legacy(w, buy_direct(&who, &asset, amount), &user)
                });
                let new = effect(&world, &user, |w| {
                    let take = w.take(&offers::buy_approved(&asset), &who, amount);
                    w.send_take(&user, take)
                });
                assert_eq!(old, new, "direct {asset} {amount} after {elapsed}s");
                compared += old.ok as u32;
            }
        }
    }
    assert!(compared >= 40, "only {compared} successful comparisons");
}

#[test]
fn legacy_redemptions_and_modular_fulfillment_requests_give_the_same_result() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let worker = world.worker();
    for (round, asset) in [USDC, USDG, USDC].into_iter().enumerate() {
        world.fork.advance(40_000);
        for amount in [1_000_000_u64, 4_321_000_000, 700_000_000_000] {
            // The legacy vault on mainnet holds little; give both the same depth.
            let depth = 20_000_000_000_000;
            world
                .fork
                .fund(&find_redemption_vault_authority_pda().0, &asset, depth);
            let vault = ata(&liquidity_vault(&asset), &asset);
            let mut account = world.fork.svm.get_account(&vault).unwrap();
            account.data[64..72].copy_from_slice(&depth.to_le_bytes());
            world.fork.svm.set_account(vault, account).unwrap();

            let id = format!("r{round}-{amount}");
            let old = effect(&world, &user, |w| {
                let created = legacy(w, redeem_create(&who, &asset, amount, &id), &user);
                assert!(created.ok(), "{created:?}");
                w.fork.advance(600);
                legacy(
                    w,
                    redeem_fulfill(&worker.pubkey(), &who, &asset, &id, amount),
                    &worker,
                )
            });
            let new = effect(&world, &user, |w| {
                let offer = offers::redeem(&asset);
                let create = create_request(&w.fork, &offer, &who, 1, amount, None);
                w.fork.must_v0(&[create], &[&user]);
                w.fork.advance(600);
                let fill = fill_request(
                    &w.fork,
                    &worker.pubkey(),
                    &offer,
                    &who,
                    1,
                    remaining_request_input(&w.fork, &offer, &who, 1),
                    w.multisig,
                );
                w.fork.send_v0(&[fill], &[&worker])
            });
            assert!(old.ok, "legacy redemption {asset} {amount}");
            assert_eq!(old, new, "redemption {asset} {amount}");
        }
    }
}

#[test]
fn step_15_a_price_change_applied_to_both_keeps_them_equal() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let boss = world.boss();
    let now = world.fork.now() as u64;
    let buy_old = |w: &mut World| legacy(w, buy_permissionless(&who, &USDC, 5_000_000_000), &user);
    let buy_new = |w: &mut World| {
        let take = w.take(&offers::buy(&USDC), &who, 5_000_000_000);
        w.send_take(&user, take)
    };
    let before = effect(&world, &user, buy_old);

    // A new price on every legacy offer and the copy, in one transaction.
    let new_vector = |asset: &Pubkey| {
        build_add_offer_vector_ix(
            &boss.pubkey(),
            asset,
            &ONYC,
            Some(now + 1_000),
            now + 1_000,
            1_250_000_000,
            200_000,
            86_400,
        )
    };
    let together = vec![
        new_vector(&USDC),
        new_vector(&USDG),
        sync_pricer(&boss.pubkey()),
    ];

    // Without the copy the modular offer keeps the old price once the vector starts.
    let mut stale = world.copy();
    stale.boss_tx(vec![new_vector(&USDC), new_vector(&USDG)]);
    stale.fork.advance(2_000);
    let (old, new) = (
        effect(&stale, &user, buy_old),
        effect(&stale, &user, buy_new),
    );
    assert!(old.ok && new.ok);
    assert!(
        new.onyc > old.onyc,
        "the stale copy sells cheaper: {new:?} vs {old:?}"
    );

    world.boss_tx(together);
    assert_eq!(
        effect(&world, &user, buy_old),
        before,
        "before the vector starts"
    );
    assert_eq!(
        effect(&world, &user, buy_old),
        effect(&world, &user, buy_new)
    );
    world.fork.advance(2_000);
    let (old, new) = (
        effect(&world, &user, buy_old),
        effect(&world, &user, buy_new),
    );
    assert!(old.ok && old.onyc < before.onyc, "the new price applies");
    assert_eq!(old, new, "after the vector starts");
    assert_eq!(main_offer_price(&world.fork), pricer_price(&world.fork));
    assert_eq!(pricer_price(&world.fork) / 1_000_000, 1_250);

    // The copy after deleting the main offer's vectors empties the Pricer too.
    let mut emptied = world.copy();
    emptied.boss_tx(vec![
        build_delete_all_offer_vectors_ix(&boss.pubkey(), &USDC, &ONYC),
        sync_pricer(&boss.pubkey()),
    ]);
    let vectors = emptied.fork.read::<Pricer>(&pricer()).vectors;
    assert!(vectors.iter().all(|vector| vector.start_time == 0));
    assert!(!effect(&emptied, &user, buy_new).ok);
}

#[test]
fn step_15_fees_and_caps_changed_on_both_keep_them_equal() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let boss = world.boss().pubkey();
    let buy_old =
        |w: &mut World, amount: u64| legacy(w, buy_permissionless(&who, &USDC, amount), &user);
    let buy_new = |w: &mut World, amount: u64| {
        let take = w.take(&offers::buy(&USDC), &who, amount);
        w.send_take(&user, take)
    };

    // Fees: 35 bps on the permissionless buy in both systems.
    let open_fee = fee_config(fee_instance(6, 0));
    world.boss_tx(vec![
        build_update_offer_permissionless_fee_ix(&boss, &USDC, &ONYC, 35),
        update_fee_config(&boss, &open_fee, 35, 0),
    ]);
    let free = effect(&world, &user, |w| {
        legacy(w, buy_direct(&who, &USDC, 10_000_000_000), &user)
    });
    for amount in [3_u64, 10_000_000_000, 987_654_321_000] {
        let (old, new) = (
            effect(&world, &user, |w| buy_old(w, amount)),
            effect(&world, &user, |w| buy_new(w, amount)),
        );
        assert_eq!(old, new, "35 bps, {amount}");
    }
    let charged = effect(&world, &user, |w| buy_old(w, 10_000_000_000));
    assert!(charged.onyc < free.onyc, "the fee reduces the output");

    // Caps: the same per-transaction and supply caps in both systems.
    let supply = world.fork.supply(&ONYC);
    world.boss_tx(vec![
        build_configure_max_supply_ix(&boss, supply + 9_000_000_000_000),
        build_configure_max_mint_amount_ix(&boss, 2_000_000_000_000),
        set_mint_limits(&boss, supply + 9_000_000_000_000, 2_000_000_000_000),
    ]);
    for amount in [
        1_000_000_000_u64,
        2_000_000_000,
        3_000_000_000,
        11_000_000_000,
    ] {
        let (old, new) = (
            effect(&world, &user, |w| buy_old(w, amount)),
            effect(&world, &user, |w| buy_new(w, amount)),
        );
        assert_eq!(old, new, "capped buy of {amount}");
    }
    assert!(effect(&world, &user, |w| buy_old(w, 1_000_000_000)).ok);
    assert!(
        !effect(&world, &user, |w| buy_new(w, 3_000_000_000)).ok,
        "over the mint cap"
    );
}

#[test]
fn market_stats_agree_between_the_legacy_and_the_modular_refresh() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    for round in 0..6_u64 {
        world.fork.advance(11_111 * (round + 1));
        // Activity in both systems between the refreshes.
        legacy(
            &mut world,
            buy_permissionless(&who, &USDC, 1_000_000_000 * (round + 1)),
            &user,
        );
        let take = world.take(&offers::buy(&USDG), &who, 2_000_000_000 * (round + 1));
        world.must_take(&user, take);
        world.fork.advance(500);

        let stats_after = |world: &World, modular: bool| {
            let mut copy = world.copy();
            if modular {
                let instruction = refresh_stats(&copy.fork, &who);
                copy.fork.must_v0(&[instruction], &[&user]);
            } else {
                copy.fork.must(&refresh(&who), &[&user]);
            }
            stats_values(&copy.fork)
        };
        let (old, new) = (stats_after(&world, false), stats_after(&world, true));
        assert_eq!(old, new, "round {round}: the two refreshes disagree");

        let instruction = refresh_stats(&world.fork, &who);
        world.fork.must_v0(&[instruction], &[&user]);
        assert_stats_hold(
            &world.fork,
            main_offer_price(&world.fork),
            &format!("round {round}"),
        );
    }
}

#[test]
fn every_trade_leaves_the_market_stats_as_a_refresh_would() {
    // Stats written by a trade equal stats written by an explicit refresh right
    // after it, in both systems and for every kind of trade.
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let worker = world.worker();
    let mut check = |world: &mut World, what: &str| {
        let written = stats(&world.fork);
        let mut copy = world.copy();
        copy.fork.must(&refresh(&who), &[&user]);
        let refreshed = stats(&copy.fork);
        assert_eq!(
            (
                written.nav,
                written.circulating_supply,
                written.tvl,
                written.apy
            ),
            (
                refreshed.nav,
                refreshed.circulating_supply,
                refreshed.tvl,
                refreshed.apy
            ),
            "{what}"
        );
        assert_stats_hold(&world.fork, main_offer_price(&world.fork), what);
        world.fork.advance(3_333);
    };
    for offer in [
        offers::buy(&USDC),
        offers::buy(&USDG),
        offers::buy_approved(&USDC),
        offers::amm_buy(),
        offers::amm_sell(),
    ] {
        let take = world.take(&offer, &who, 2_500_000_000);
        world.must_take(&user, take);
        check(&mut world, &format!("modular take_offer {offer}"));
    }
    let offer = offers::redeem(&USDC);
    let create = create_request(&world.fork, &offer, &who, 9, 2_000_000_000, None);
    world.fork.must_v0(&[create], &[&user]);
    let fill = fill_request(
        &world.fork,
        &worker.pubkey(),
        &offer,
        &who,
        9,
        remaining_request_input(&world.fork, &offer, &who, 9),
        world.multisig,
    );
    world.fork.must_v0(&[fill], &[&worker]);
    check(&mut world, "modular fulfillment");
    for (what, instructions) in [
        (
            "legacy permissionless buy",
            buy_permissionless(&who, &USDC, 2_500_000_000),
        ),
        ("legacy direct buy", buy_direct(&who, &USDG, 2_500_000_000)),
        ("legacy Prop AMM buy", swap_buy(&who, 2_500_000_000, 0)),
        ("legacy Prop AMM sell", swap_sell(&who, 2_500_000_000, 0)),
    ] {
        world.fork.must(&instructions, &[&user]);
        check(&mut world, what);
    }
    let boss = world.boss();
    world.fork.must(
        &mint_to(&world.fork, &boss.pubkey(), 3_000_000_000),
        &[&boss],
    );
    check(&mut world, "mint_to");
    world.fork.must(&settle(&worker.pubkey()), &[&worker]);
    check(&mut world, "settle_buffer");
}

#[test]
fn step_6_exclusions_changed_through_the_modular_instruction_reach_both_systems() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let boss = world.boss().pubkey();
    let before = stats(&world.fork).circulating_supply;

    // Excluding the user's ONyc account as well lowers circulating supply by its
    // balance, whichever system writes the stats next.
    let mut accounts = legacy_excluded_token_accounts(&world.fork);
    accounts.push(ata(&who, &ONYC));
    world.boss_each(vec![set_exclusions(&boss, &accounts)]);
    let legacy_pda = find_circulating_supply_excluded_balance_pda().0;
    let excluded_before: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
    let overwrite = build_update_circulating_supply_excluded_balance_ix(
        &who,
        &ONYC,
        &legacy_excluded_token_accounts(&world.fork),
        &TOKEN_PROGRAM_ID,
    );
    let outcome = world.fork.send_v0(&[overwrite], &[&user]);
    assert!(
        outcome.is(OnreError::LegacySupplyExclusionsRetired),
        "{outcome:?}"
    );
    let after_overwrite: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
    assert_eq!(after_overwrite.amount, excluded_before.amount);
    assert_eq!(
        after_overwrite.last_updated_slot,
        excluded_before.last_updated_slot
    );

    let held = world.fork.balance(&who, &ONYC);
    for modular in [false, true] {
        let mut copy = world.copy();
        if modular {
            let instruction = refresh_stats(&copy.fork, &who);
            copy.fork.must_v0(&[instruction], &[&user]);
        } else {
            copy.fork.must(&refresh(&who), &[&user]);
        }
        assert_eq!(
            stats(&copy.fork).circulating_supply,
            before - held,
            "modular={modular}"
        );
    }

    // The cached amount goes stale when an excluded balance moves; anyone can
    // refresh it, and both systems then report the new amount.
    let take = world.take(&offers::buy(&USDC), &who, 1_000_000_000);
    world.must_take(&user, take);
    let instruction = refresh_exclusions(&who, &accounts);
    world.fork.must_v0(&[instruction], &[&user]);
    world.fork.must(&refresh(&who), &[&user]);
    let expected_excluded = accounts
        .iter()
        .map(|a| world.fork.token_amount(a))
        .sum::<u64>();
    let per_mint: ManagedTokenSupplyExclusions = world.fork.read(&exclusions(&ONYC));
    let legacy: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
    assert_eq!(per_mint.excluded_amount, expected_excluded);
    assert_eq!(legacy.amount, expected_excluded);
    assert!(per_mint.last_updated_slot > excluded_before.last_updated_slot);
    assert_eq!(legacy.last_updated_slot, per_mint.last_updated_slot);
    assert_eq!(
        stats(&world.fork).circulating_supply,
        world.fork.supply(&ONYC) - expected_excluded
    );

    world.boss_each(vec![set_exclusions(&boss, &[])]);
    let signer = world.boss();
    let instruction = mint_to(&world.fork, &boss, 1_000_000_000);
    world.fork.must_v0(&instruction, &[&signer]);
    assert_eq!(
        world
            .fork
            .read::<CirculatingSupplyExcludedBalance>(&legacy_pda)
            .amount,
        0
    );
    assert_eq!(
        stats(&world.fork).circulating_supply,
        world.fork.supply(&ONYC)
    );
}

fn assert_mint_exclusion_account_checks(
    fork: &mut Fork,
    boss: &Keypair,
    instruction: &Instruction,
    watched: &[Pubkey],
) {
    let last = instruction.accounts.len() - 1;
    let mut missing = instruction.clone();
    missing.accounts.pop();
    let mut reordered = instruction.clone();
    reordered.accounts.swap(last - 1, last);
    let mut extra = instruction.clone();
    extra.accounts.push(instruction.accounts[last].clone());

    let before = fork.accounts(watched);
    for (instruction, error) in [
        (missing, OnreError::MissingExcludedTokenAccount),
        (reordered, OnreError::InvalidExcludedTokenAccount),
        (extra, OnreError::TooManyExcludedTokenAccounts),
    ] {
        let outcome = fork.send_v0(&[instruction], &[boss]);
        assert!(outcome.is(error), "{outcome:?}");
        assert_eq!(fork.accounts(watched), before);
    }
}

#[test]
fn mint_to_refreshes_legacy_exclusions_before_they_are_migrated() {
    let mut world = accruing(Stage::Upgraded);
    let boss = world.boss();
    let trader = world.trader(USER, FUNDS);
    let who = trader.pubkey();
    let reserve_owner = find_reserve_vault_authority_pda().0;
    let [reserve, _, _] = legacy_buffer_tokens();
    set_and_refresh_circulating_supply_exclusions(
        &mut world.fork.svm,
        &boss,
        &ONYC,
        &[who, reserve_owner],
    );

    world
        .fork
        .must(&buy_permissionless(&who, &USDC, 1_000_000_000), &[&trader]);
    let legacy_pda = find_circulating_supply_excluded_balance_pda().0;
    let before: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
    assert!(excluded_balance(&world.fork) > before.amount);
    world.fork.advance(86_400);
    let reserve_before = world.fork.token_amount(&reserve);
    let instruction = mint_to(&world.fork, &boss.pubkey(), 1_000_000_000).remove(0);
    assert_mint_exclusion_account_checks(
        &mut world.fork,
        &boss,
        &instruction,
        &[ata(&boss.pubkey(), &ONYC), ata(&who, &ONYC)],
    );
    world.fork.must_v0(&[instruction], &[&boss]);

    assert!(world.fork.token_amount(&reserve) > reserve_before);
    assert_eq!(world.fork.balance(&boss.pubkey(), &ONYC), 1_000_000_000);
    let after: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
    assert_eq!(after.amount, excluded_balance(&world.fork));
    assert!(after.last_updated_at > before.last_updated_at);
    assert_eq!(after.last_updated_at, world.fork.now());
    assert_eq!(after.last_updated_slot + 1, world.fork.slot());
    assert_stats_hold(&world.fork, main_offer_price(&world.fork), "after mint");
}

#[test]
fn mint_to_restores_the_exclusion_mirror_after_onyc_rotation() {
    let mut world = World::at(Stage::SideBySide);
    let boss = world.boss();
    let who = boss.pubkey();
    let trader = world.trader(USER, FUNDS);
    let excluded = ata(&trader.pubkey(), &ONYC);
    world.boss_each(vec![
        set_exclusions(&who, &[]),
        build_set_onyc_mint_ix(&who, &USDC),
        set_exclusions(&who, &[excluded]),
        build_set_onyc_mint_ix(&who, &ONYC),
    ]);
    let mirror = find_circulating_supply_excluded_balance_pda().0;
    let cache: ManagedTokenSupplyExclusions = world.fork.read(&exclusions(&ONYC));
    assert!(cache.excluded_amount > 0);
    assert_eq!(
        world
            .fork
            .read::<CirculatingSupplyExcludedBalance>(&mirror)
            .amount,
        0
    );
    let take = world.take(&offers::buy(&USDC), &trader.pubkey(), 1_000_000_000);
    world.must_take(&trader, take);
    let excluded_now = world.fork.token_amount(&excluded);
    assert!(excluded_now > cache.excluded_amount);
    world.fork.advance(60);

    // The trade changed the excluded ATA. The mint must read its current balance.
    for missing in [false, true] {
        let mut copy = world.copy();
        if missing {
            copy.fork
                .svm
                .set_account(mirror, Default::default())
                .unwrap();
        }
        let ix = mint_to(&copy.fork, &who, 1_000_000_000).remove(0);
        copy.fork.must_v0(&[ix], &[&boss]);
        let legacy: CirculatingSupplyExcludedBalance = copy.fork.read(&mirror);
        let per_mint: ManagedTokenSupplyExclusions = copy.fork.read(&exclusions(&ONYC));
        assert_eq!(legacy.amount, excluded_now);
        assert_eq!(per_mint.excluded_amount, excluded_now);
        assert_eq!(legacy.last_updated_at, copy.fork.now());
        assert_eq!(legacy.last_updated_slot + 1, copy.fork.slot());
        assert_eq!(per_mint.last_updated_at, legacy.last_updated_at);
        assert_eq!(per_mint.last_updated_slot, legacy.last_updated_slot);
        assert_eq!(
            stats(&copy.fork).circulating_supply,
            copy.fork.supply(&ONYC) - excluded_now
        );
    }
}

#[test]
fn mint_to_uses_per_mint_exclusions_before_and_after_buffer_switch() {
    let amount = 1_000_000_000;
    for stage in [Stage::SideBySide, Stage::Switched] {
        let mut world = accruing(stage);
        let boss = world.boss();
        let who = boss.pubkey();
        // Create the boss ATA before configuring it as an exclusion.
        let instruction = if stage == Stage::SideBySide {
            mint_to(&world.fork, &who, amount).remove(0)
        } else {
            mint_to_full(&world.fork, &who, amount, world.multisig)
        };
        world.fork.must_v0(&[instruction], &[&boss]);
        let boss_ata = ata(&who, &ONYC);
        let [reserve, _, _] = if stage == Stage::SideBySide {
            legacy_buffer_tokens()
        } else {
            buffer_tokens(&ONYC)
        };
        world.boss_each(vec![
            build_set_circulating_supply_excluded_accounts_ix(&who, &[]),
            set_exclusions(&who, &[boss_ata, reserve]),
        ]);

        let legacy_pda = find_circulating_supply_excluded_balance_pda().0;
        let before: ManagedTokenSupplyExclusions = world.fork.read(&exclusions(&ONYC));
        let legacy_before: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
        let reserve_before = world.fork.token_amount(&reserve);
        let boss_before = world.fork.token_amount(&boss_ata);
        world.fork.advance(86_400);
        // The full account list omits the legacy owners once per-mint exclusions are configured.
        let instruction = mint_to_full(&world.fork, &who, amount, world.multisig);
        let watched = [
            boss_ata,
            buffer(&ONYC),
            exclusions(&ONYC),
            buffer_tokens(&ONYC)[0],
            buffer_tokens(&ONYC)[1],
            buffer_tokens(&ONYC)[2],
        ];
        assert_mint_exclusion_account_checks(&mut world.fork, &boss, &instruction, &watched);
        world.fork.must_v0(&[instruction], &[&boss]);

        let reserve_after = world.fork.token_amount(&reserve);
        assert!(reserve_after > reserve_before, "{stage:?}: BUFFER accrual");
        assert_eq!(world.fork.token_amount(&boss_ata), boss_before + amount);
        let expected_excluded = boss_before + amount + reserve_after;
        let after: ManagedTokenSupplyExclusions = world.fork.read(&exclusions(&ONYC));
        let legacy: CirculatingSupplyExcludedBalance = world.fork.read(&legacy_pda);
        assert_eq!(after.excluded_amount, expected_excluded);
        assert!(after.last_updated_at > before.last_updated_at);
        assert_eq!(after.last_updated_at, world.fork.now());
        assert_eq!(after.last_updated_slot + 1, world.fork.slot());
        assert_eq!(legacy.amount, expected_excluded);
        assert!(legacy.last_updated_slot > legacy_before.last_updated_slot);
        assert_eq!(legacy.last_updated_at, after.last_updated_at);
        assert_eq!(legacy.last_updated_slot, after.last_updated_slot);

        let stats = stats(&world.fork);
        let circulating = world.fork.supply(&ONYC) - expected_excluded;
        let price = if stage == Stage::SideBySide {
            main_offer_price(&world.fork)
        } else {
            pricer_price(&world.fork)
        };
        assert_eq!(stats.nav, price);
        assert_eq!(stats.circulating_supply, circulating);
        assert_eq!(
            stats.tvl as u128,
            circulating as u128 * price as u128 / 1_000_000_000
        );
    }
}

#[test]
fn one_client_build_serves_every_stage_from_side_by_side_to_the_multisig() {
    // Step 12: a client passes both BUFFER account sets, both MarketStats accounts
    // and the prepared multisig from day one. The same account list then works
    // before the switch, after it, and after the multisig flip.
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let offers = [
        (offers::buy(&USDC), 1_000_000_000),
        (offers::buy(&USDG), 1_000_000_000),
        (offers::buy_approved(&USDC), 1_000_000_000),
        (offers::amm_buy(), 1_000_000_000),
        // The sell amount must cover the copied legacy minimum fee.
        (offers::amm_sell(), 2_500_000_000),
    ];
    let lists = |world: &World| -> Vec<Vec<solana_sdk::instruction::AccountMeta>> {
        offers
            .iter()
            .map(|(offer, amount)| take(&world.fork, world.take(offer, &who, *amount)).accounts)
            .collect()
    };
    let shipped = lists(&world);
    for stage in [Stage::SideBySide, Stage::Switched, Stage::Multisig] {
        world.advance_to(stage);
        assert_eq!(
            lists(&world),
            shipped,
            "{stage:?}: the account list changed"
        );
        for (offer, amount) in offers {
            world.fork.advance(600);
            let take_offer = world.take(&offer, &who, amount);
            // The whole transaction, approval included, fits one packet.
            let (verify, message) = approval(&world.fork, &world.approver, &who);
            let mut signed = take_offer.clone();
            signed.approval = Some(message);
            let instructions = [verify, take(&world.fork, signed)];
            let size = world.fork.v0_size(&instructions, &[&user]);
            assert!(size <= 1232, "{stage:?} {offer}: {size} bytes");
            world.must_take(&user, take_offer);
        }
    }
}

// ------------------------------------------------------------ D. the switch

/// A legacy offer vault deposit, so the legacy offers can pay out without minting.
fn legacy_probes(world: &World, user: &Keypair) -> Vec<(&'static str, bool)> {
    let who = user.pubkey();
    let (boss, worker) = (world.boss(), world.worker());
    let probe = |instructions: Vec<Instruction>, signer: &Keypair| {
        let mut copy = world.copy();
        copy.fork.send(&instructions, &[signer]).ok()
    };
    vec![
        (
            "take_offer_permissionless_v2",
            probe(buy_permissionless(&who, &USDC, 1_000_000_000), user),
        ),
        (
            "take_offer_v2",
            probe(buy_direct(&who, &USDG, 1_000_000_000), user),
        ),
        (
            "open_swap_buy",
            probe(swap_buy(&who, 1_000_000_000, 0), user),
        ),
        (
            "open_swap_sell",
            probe(swap_sell(&who, 100_000_000_000, 0), user),
        ),
        (
            "create_redemption_request",
            probe(redeem_create(&who, &USDC, 1_000_000_000, "probe"), user),
        ),
        ("settle_buffer", probe(settle(&worker.pubkey()), &worker)),
        ("refresh_market_stats", probe(refresh(&who), user)),
        (
            "mint_to (legacy accounts only)",
            probe(mint_to(&world.fork, &boss.pubkey(), 1_000_000_000), &boss),
        ),
    ]
}

#[test]
fn step_18_the_switch_hands_the_buffer_over_and_retires_the_legacy_paths() {
    let mut world = accruing(Stage::SideBySide);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let (boss, worker) = (world.boss(), world.worker());
    world.fork.advance(86_400);

    // A legacy redemption request created before the switch.
    world.fork.must(
        &redeem_create(&who, &USDC, 5_000_000_000, "pending"),
        &[&user],
    );
    for (name, works) in legacy_probes(&world, &user) {
        assert!(works, "before the switch {name} must work");
    }

    let legacy_before: BufferState = world.fork.read(&find_buffer_state_pda().0);
    let supply_before = world.fork.supply(&ONYC);
    let now = world.fork.now();
    let instructions = step_switch(&world.fork, world.multisig);
    world.boss_tx(instructions);
    world.stage = Stage::Switched;

    // The final legacy accrual ran, and the per-mint BUFFER continues from it.
    let state = world.fork.state();
    assert!(state.onyc_per_mint_buffer_active);
    let legacy_after: BufferState = world.fork.read(&find_buffer_state_pda().0);
    let per_mint: ManagedTokenBufferState = world.fork.read(&buffer(&ONYC));
    assert!(
        world.fork.supply(&ONYC) > supply_before,
        "the switch accrues the legacy BUFFER"
    );
    assert!(legacy_after.last_accrual_timestamp >= now);
    assert_eq!(per_mint.gross_apr, legacy_before.gross_apr);
    assert_eq!(
        per_mint.management_fee_basis_points,
        legacy_before.management_fee_basis_points
    );
    assert_eq!(
        per_mint.performance_fee_basis_points,
        legacy_before.performance_fee_basis_points
    );
    assert_eq!(
        per_mint.performance_fee_high_watermark_enabled,
        legacy_before.performance_fee_high_watermark_enabled
    );
    assert_eq!(
        per_mint.performance_fee_high_watermark,
        legacy_after.performance_fee_high_watermark
    );
    assert_eq!(
        per_mint.last_accrual_timestamp,
        legacy_after.last_accrual_timestamp
    );
    assert_eq!(per_mint.previous_supply, world.fork.supply(&ONYC));
    for account in buffer_tokens(&ONYC) {
        assert!(
            world.fork.exists(&account),
            "the switch creates the BUFFER token accounts"
        );
    }

    // Step 19: every legacy path that prices from vectors now fails.
    for (name, works) in legacy_probes(&world, &user) {
        assert!(!works, "after the switch {name} must fail");
    }
    // The pending request can no longer be filled, but its ONyc comes back.
    let fill = redeem_fulfill(&worker.pubkey(), &who, &USDC, "pending", 5_000_000_000);
    assert!(!world.fork.send(&fill, &[&worker]).ok());
    let before = world.fork.balance(&who, &ONYC);
    world.fork.must(
        &redeem_cancel(&who, &who, &worker.pubkey(), &USDC, "pending"),
        &[&user],
    );
    assert_eq!(world.fork.balance(&who, &ONYC), before + 5_000_000_000);

    // Step 25: the modular paths work, an immediate settle mints nothing, and the
    // stats follow the Pricer.
    let supply = world.fork.supply(&ONYC);
    let settle = settle_managed(&world.fork, &worker.pubkey());
    world.fork.must_v0(&[settle], &[&worker]);
    assert_eq!(
        world.fork.supply(&ONYC),
        supply,
        "an immediate settle mints nothing"
    );
    let take_offer = world.take(&offers::buy(&USDC), &who, 1_000_000_000);
    world.must_take(&user, take_offer);
    let mint = mint_to_full(&world.fork, &boss.pubkey(), 1_000_000_000, world.multisig);
    world.fork.must_v0(&[mint], &[&boss]);
    assert_stats_hold(&world.fork, pricer_price(&world.fork), "after the switch");
}

#[test]
fn after_the_switch_the_per_mint_buffer_accrues_what_the_legacy_one_would_have() {
    // The same elapsed time accrues the same ONyc whether the legacy BUFFER is
    // settled (no switch) or the per-mint BUFFER is (after the switch).
    let world = accruing(Stage::SideBySide);
    let worker = world.worker();
    let mut legacy_world = world.copy();
    let mut switched = world.copy();
    switched.advance_to(Stage::Switched);
    // The switch itself settles; bring the legacy side to the same point.
    legacy_world
        .fork
        .must(&settle(&worker.pubkey()), &[&worker]);
    assert_eq!(legacy_world.fork.supply(&ONYC), switched.fork.supply(&ONYC));
    let mut last = switched.fork.supply(&ONYC);

    for days in [1_u64, 3, 30] {
        legacy_world.fork.advance(days * 86_400);
        switched.fork.advance(days * 86_400);
        legacy_world
            .fork
            .must(&settle(&worker.pubkey()), &[&worker]);
        let instruction = settle_managed(&switched.fork, &worker.pubkey());
        switched.fork.must_v0(&[instruction], &[&worker]);
        assert_eq!(
            legacy_world.fork.supply(&ONYC),
            switched.fork.supply(&ONYC),
            "supply after {days} more days"
        );
        assert!(switched.fork.supply(&ONYC) > last, "{days} days accrue");
        last = switched.fork.supply(&ONYC);
        let old = legacy_buffer_tokens().map(|a| legacy_world.fork.token_amount(&a));
        let before = legacy_buffer_tokens().map(|a| switched.fork.token_amount(&a));
        let new = buffer_tokens(&ONYC).map(|a| switched.fork.token_amount(&a));
        for i in 0..3 {
            assert_eq!(
                old[i],
                before[i] + new[i],
                "vault {i} after {days} more days"
            );
        }
    }
}

#[test]
fn the_switch_transaction_is_all_or_nothing() {
    let world = accruing(Stage::SideBySide);
    let boss = world.boss();
    let snapshot = |world: &World| {
        let mut extra = vec![buffer(&ONYC), managed(&ONYC), pricer()];
        extra.extend(buffer_tokens(&ONYC));
        world.fork.accounts(&extra)
    };
    let before = snapshot(&world);

    // A failing last instruction undoes the switch and the deletions before it.
    let mut failed = world.copy();
    let mut instructions = step_switch(&failed.fork, failed.multisig);
    instructions.push(register(&boss.pubkey(), &ONYC));
    assert!(!failed.fork.send_v0(&instructions, &[&boss]).ok());
    assert!(
        snapshot(&failed) == before,
        "a failed switch transaction changed state"
    );
    assert!(!failed.fork.state().onyc_per_mint_buffer_active);

    // The switch cannot run twice.
    let mut switched = world.copy();
    switched.advance_to(Stage::Switched);
    let again = switch_buffer(&boss.pubkey(), switched.multisig);
    let outcome = switched.fork.send_v0(&[again], &[&boss]);
    assert!(!outcome.ok(), "a second switch must fail");
}

#[test]
fn doing_the_switch_steps_separately_fails_as_the_checklist_warns() {
    let world = accruing(Stage::SideBySide);
    let user = {
        let mut world = world.copy();
        world.trader(USER, FUNDS)
    };
    let (boss, worker) = (world.boss(), world.worker());

    // Deleting the vectors first breaks `mint_to` and `settle_buffer`.
    let mut deleted = world.copy();
    deleted.trader(USER, FUNDS);
    deleted.boss_tx(vec![build_delete_all_offer_vectors_ix(
        &boss.pubkey(),
        &USDC,
        &ONYC,
    )]);
    assert!(!deleted
        .fork
        .send(
            &mint_to(&deleted.fork, &boss.pubkey(), 1_000_000_000),
            &[&boss]
        )
        .ok());
    assert!(!deleted
        .fork
        .send(&settle(&worker.pubkey()), &[&worker])
        .ok());
    // The switch itself still works from there, so the mistake is recoverable.
    let instructions = step_switch(&deleted.fork, deleted.multisig);
    deleted.boss_tx(instructions);

    // Switching without deleting the vectors leaves the legacy paths open. They
    // must not mint or burn un-accrued supply.
    let mut open = world.copy();
    open.trader(USER, FUNDS);
    open.boss_tx(vec![switch_buffer(&boss.pubkey(), open.multisig)]);
    open.fork.advance(86_400);
    let who = user.pubkey();
    let per_mint_before: ManagedTokenBufferState = open.fork.read(&buffer(&ONYC));
    let supply_before = open.fork.supply(&ONYC);
    let mut changed = Vec::new();
    for (name, instructions) in [
        (
            "take_offer_permissionless_v2",
            buy_permissionless(&who, &USDC, 1_000_000_000),
        ),
        ("take_offer_v2", buy_direct(&who, &USDG, 1_000_000_000)),
        ("open_swap_buy", swap_buy(&who, 1_000_000_000, 0)),
        ("open_swap_sell", swap_sell(&who, 100_000_000_000, 0)),
    ] {
        let mut copy = open.copy();
        let outcome = copy.fork.send(&instructions, &[&user]);
        if outcome.ok() && copy.fork.supply(&ONYC) != supply_before {
            changed.push(name);
        }
    }
    // These legacy trades still execute and change supply without touching the
    // per-mint BUFFER. That is the reason step 18 deletes the vectors in the same
    // transaction; this assertion fails if the program ever closes the gap itself.
    let per_mint_after: ManagedTokenBufferState = open.fork.read(&buffer(&ONYC));
    assert_eq!(
        per_mint_before.previous_supply,
        per_mint_after.previous_supply
    );
    assert_eq!(
        changed,
        [
            "take_offer_permissionless_v2",
            "take_offer_v2",
            "open_swap_buy",
            "open_swap_sell"
        ]
    );
    assert!(
        !open.fork.send(&settle(&worker.pubkey()), &[&worker]).ok(),
        "the legacy settle is closed by the switch itself"
    );
}

#[test]
fn steps_out_of_order_or_repeated_fail_without_damage() {
    let boss = key(1);
    let b = boss.pubkey();
    // (stage the fork is at, what is attempted, the instruction)
    let cases: Vec<(Stage, &str, fn(&World, &Pubkey) -> Instruction)> = vec![
        (Stage::Upgraded, "Pricer before registration", |_, b| {
            create_pricer(b, &ONYC, 0)
        }),
        (Stage::Upgraded, "copy before the Pricer exists", |_, b| {
            sync_pricer(b)
        }),
        (Stage::Upgraded, "exclusions before registration", |w, b| {
            set_exclusions(b, &legacy_excluded_token_accounts(&w.fork))
        }),
        (
            Stage::Upgraded,
            "market stats before registration",
            |_, b| select_stats(b, &legacy_stats()),
        ),
        (
            Stage::Upgraded,
            "per-mint BUFFER before registration",
            |_, b| initialize_buffer(b),
        ),
        (Stage::Upgraded, "switch before registration", |_, b| {
            switch_buffer(b, None)
        }),
        (Stage::Upgraded, "offer before any component", |w, b| {
            create_offer(b, &mirror_offers(&w.fork)[0])
        }),
        (Stage::Registered, "register twice", |_, b| {
            register(b, &ONYC)
        }),
        (Stage::Registered, "Pricer twice", |_, b| {
            create_pricer(b, &ONYC, 0)
        }),
        (Stage::Registered, "per-mint BUFFER twice", |_, b| {
            initialize_buffer(b)
        }),
        (Stage::Registered, "multisig before the switch", |w, b| {
            toggle_multisig(b, &w.multisig.unwrap(), true)
        }),
        (Stage::Registered, "offer before its quoter", |w, b| {
            create_offer(b, &mirror_offers(&w.fork)[0])
        }),
        (Stage::SideBySide, "offer twice", |w, b| {
            create_offer(b, &mirror_offers(&w.fork)[0])
        }),
        (Stage::SideBySide, "quoter twice", |_, b| {
            create_quoter(b, QuoterKind::Nav)
        }),
        (Stage::SideBySide, "multisig before the switch", |w, b| {
            toggle_multisig(b, &w.multisig.unwrap(), true)
        }),
        (Stage::SideBySide, "unregister ONyc", |_, b| {
            unregister(b, &ONYC)
        }),
        (Stage::Switched, "switch twice", |w, b| {
            switch_buffer(b, w.multisig)
        }),
        (
            Stage::Switched,
            "copy the Pricer after the switch",
            |_, b| sync_pricer(b),
        ),
        (Stage::Switched, "unregister ONyc", |_, b| {
            unregister(b, &ONYC)
        }),
        (Stage::Multisig, "enable the multisig twice", |w, b| {
            toggle_multisig(b, &w.multisig.unwrap(), true)
        }),
    ];
    let mut worlds = std::collections::BTreeMap::new();
    for (stage, what, build) in cases {
        let world = worlds.entry(stage).or_insert_with(|| World::at(stage));
        let mut copy = world.copy();
        let instruction = build(&copy, &b);
        let before = copy
            .fork
            .accounts(&[managed(&ONYC), pricer(), buffer(&ONYC)]);
        let outcome = copy.fork.send_v0(&[instruction], &[&boss]);
        assert!(!outcome.ok(), "{stage:?}: {what} must fail");
        assert!(
            copy.fork
                .accounts(&[managed(&ONYC), pricer(), buffer(&ONYC)])
                == before,
            "{stage:?}: {what} changed state"
        );
    }

    // Missing the per-mint BUFFER (step 8) or the Pricer copy (step 5) stops the switch.
    let mut world = World::at(Stage::Upgraded);
    world.boss_each(step_register(&world.fork));
    assert!(!world
        .fork
        .send_v0(&[switch_buffer(&b, None)], &[&boss])
        .ok());
    let instructions = step_pricer(&world.fork);
    world.boss_each(instructions);
    assert!(!world
        .fork
        .send_v0(&[switch_buffer(&b, None)], &[&boss])
        .ok());
}

// ------------------------------------------------- E. after the switch

#[test]
fn section_e_settings_and_balances_move_to_the_modular_instructions() {
    let mut world = accruing(Stage::Switched);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let (boss, worker) = (world.boss(), world.worker());
    let b = boss.pubkey();

    // Step 22: the legacy setters are closed, the modular ones work.
    for (name, instruction) in [
        (
            "set_buffer_gross_apr",
            build_set_buffer_gross_yield_ix(&b, &main_offer(), &ONYC, 1),
        ),
        (
            "set_buffer_fee_config",
            build_set_buffer_fee_config_ix(&b, &main_offer(), &ONYC, 1, 1, true),
        ),
        (
            "burn_for_nav_increase",
            build_burn_for_nav_increase_ix(&b, &main_offer(), &ONYC, 1_000_000),
        ),
    ] {
        assert!(
            !world.fork.send(&[instruction], &[&boss]).ok(),
            "{name} after the switch"
        );
    }
    let settings = BufferSettings {
        gross_apr: 120_000,
        management_fee_basis_points: 50,
        performance_fee_basis_points: 500,
        performance_fee_high_watermark_enabled: true,
    };
    let instruction = set_buffer_settings(&world.fork, &b, settings);
    world.fork.must_v0(&[instruction], &[&boss]);
    let state: ManagedTokenBufferState = world.fork.read(&buffer(&ONYC));
    assert_eq!(
        (
            state.gross_apr,
            state.management_fee_basis_points,
            state.performance_fee_basis_points
        ),
        (120_000, 50, 500)
    );
    world.fork.advance(86_400);
    let supply = world.fork.supply(&ONYC);
    let instruction = settle_managed(&world.fork, &worker.pubkey());
    world.fork.must_v0(&[instruction], &[&worker]);
    assert!(world.fork.supply(&ONYC) > supply, "the new APR accrues");

    // Caps: `State` no longer binds, the per-mint limits do.
    world.boss_each(vec![
        build_configure_max_supply_ix(&b, 1),
        build_configure_max_mint_amount_ix(&b, 1),
    ]);
    let take_offer = world.take(&offers::buy(&USDC), &who, 1_000_000_000);
    world.must_take(&user, take_offer.clone());
    world.boss_each(vec![set_mint_limits(&b, world.fork.supply(&ONYC) + 10, 0)]);
    let outcome = world.send_take(&user, take_offer.clone());
    assert!(outcome.is(OnreError::MaxSupplyExceeded), "{outcome:?}");
    world.boss_each(vec![set_mint_limits(&b, 0, 0)]);
    world.must_take(&user, take_offer);

    // Step 23: the legacy vault balances can be moved out.
    let reserve = legacy_buffer_tokens()[0];
    let held = world.fork.token_amount(&reserve);
    if held > 0 {
        let before = world.fork.balance(&b, &ONYC);
        world.fork.must(
            &[build_withdraw_reserve_vault_ix(&b, &ONYC, held)],
            &[&boss],
        );
        assert_eq!(world.fork.balance(&b, &ONYC), before + held);
    }
    for (asset, authority, withdraw) in [
        (USDC, find_redemption_vault_authority_pda().0, true),
        (USDG, find_redemption_vault_authority_pda().0, true),
        (ONYC, find_offer_vault_authority_pda().0, false),
    ] {
        let held = world.fork.balance(&authority, &asset);
        if held == 0 {
            continue;
        }
        let before = world.fork.balance(&b, &asset);
        let instruction = if withdraw {
            build_redemption_vault_withdraw_ix(&b, &asset, held, &token_program(&asset))
        } else {
            build_offer_vault_withdraw_ix(&b, &asset, held, &token_program(&asset))
        };
        world.fork.must(&[instruction], &[&boss]);
        assert_eq!(world.fork.balance(&b, &asset), before + held, "{asset}");
        assert_eq!(world.fork.balance(&authority, &asset), 0);
    }

    // The ONyc Pricer is now edited directly.
    let now = world.fork.now() as u64;
    let vector = PricingVector {
        start_time: now + 60,
        base_time: now + 60,
        base_price: 1_300_000_000,
        apr: 90_000,
        price_fix_duration: 86_400,
    };
    world.boss_each(vec![add_pricer_vector(&b, &pricer(), vector)]);
    world.fork.advance(120);
    let instruction = refresh_stats(&world.fork, &who);
    world.fork.must_v0(&[instruction], &[&user]);
    assert_stats_hold(
        &world.fork,
        pricer_price(&world.fork),
        "after a Pricer vector",
    );
}

// ----------------------------------------------------- F. the mint multisig

#[test]
fn section_f_the_multisig_flip_keeps_every_mint_path_working_and_rolls_back() {
    let mut world = accruing(Stage::Switched);
    let user = world.trader(USER, FUNDS);
    let who = user.pubkey();
    let (boss, worker) = (world.boss(), world.worker());
    let multisig = world.multisig.unwrap();
    let pda = find_mint_authority_pda().0;
    let authority = |world: &World| get_mint_authority_pubkey(&world.fork.svm, &ONYC);

    // Instruction 1 alone leaves the program unable to mint; the full transaction
    // does not.
    let mut partial = world.copy();
    partial.boss_tx(vec![build_transfer_mint_authority_to_boss_ix(
        &boss.pubkey(),
        &ONYC,
        &TOKEN_PROGRAM_ID,
    )]);
    let take_offer = partial.take(&offers::buy(&USDC), &who, 1_000_000_000);
    assert!(!partial.send_take(&user, take_offer).ok());
    partial.boss_tx(vec![build_transfer_mint_authority_to_program_ix(
        &boss.pubkey(),
        &ONYC,
        &TOKEN_PROGRAM_ID,
    )]);
    let take_offer = partial.take(&offers::buy(&USDC), &who, 1_000_000_000);
    partial.must_take(&user, take_offer);

    world.advance_to(Stage::Multisig);
    assert_eq!(authority(&world), Some(multisig));
    let mints = |world: &mut World, what: &str| {
        world.fork.advance(86_400);
        let supply = world.fork.supply(&ONYC);
        let take_offer = world.take(&offers::buy(&USDC), &who, 1_000_000_000);
        world.must_take(&user, take_offer);
        let instruction = mint_to_full(&world.fork, &boss.pubkey(), 1_000_000_000, world.multisig);
        world.fork.must_v0(&[instruction], &[&boss]);
        world.fork.advance(86_400);
        let instruction = settle_managed(&world.fork, &worker.pubkey());
        world.fork.must_v0(&[instruction], &[&worker]);
        assert!(world.fork.supply(&ONYC) > supply + 1_000_000_000, "{what}");
    };
    mints(&mut world, "through the multisig");

    // A client that does not pass the multisig fails from the flip on.
    let mut bare = world.take(&offers::buy(&USDC), &who, 1_000_000_000);
    bare.multisig = None;
    let outcome = world.send_take(&user, bare);
    assert!(outcome.is(OnreError::MintMultisigRequired), "{outcome:?}");

    // Rollback: one instruction returns mint authority to the program.
    world.boss_tx(vec![toggle_multisig(&boss.pubkey(), &multisig, false)]);
    assert_eq!(authority(&world), Some(pda));
    mints(&mut world, "directly again");
}

// ------------------------------------------------------- program rollback

#[test]
fn rolling_the_program_back_before_the_switch_restores_the_legacy_system() {
    // Before step 19 the previous binary can be put back at any point. Legacy
    // activity then matches a fork that was never upgraded, as long as only legacy
    // instructions ran in between.
    let mut never = accruing(Stage::Upgraded);
    never.fork.load_program(Binary::Mainnet);
    let mut rolled = accruing(Stage::SideBySide);
    rolled.fork.load_program(Binary::Mainnet);
    let users = [&mut never, &mut rolled].map(|world| world.trader(USER, FUNDS));
    align(&mut never, &mut rolled);
    let boss = never.fork.boss.pubkey();
    let skip = [ata(&boss, &USDC), ata(&boss, &USDG)];
    for round in 0..3 {
        let a = legacy_activity(&mut never, &users[0], round);
        let b = legacy_activity(&mut rolled, &users[1], round);
        assert_same_outcomes(&a, &b, &format!("round {round}"));
        assert!(a.iter().all(Outcome::ok), "round {round}: {a:?}");
        let (x, y) = (never.fork.accounts(&[]), rolled.fork.accounts(&[]));
        for (address, data) in &x {
            if *address == find_circulating_supply_excluded_balance_pda().0 {
                assert_eq!(
                    data[8..16],
                    y[address][8..16],
                    "round {round}: excluded amount"
                );
                continue;
            }
            assert!(
                skip.contains(address) || y[address] == *data,
                "round {round}: {address}"
            );
        }
    }

    // Upgrading forward again keeps the modular accounts, and they still work.
    rolled.fork.load_program(Binary::Current);
    let take_offer = rolled.take(&offers::buy(&USDC), &users[1].pubkey(), 1_000_000_000);
    rolled.must_take(&users[1], take_offer);
}

#[test]
fn rolling_the_program_back_after_the_switch_breaks_the_legacy_system() {
    // The checklist says: do not roll back after step 19. This is why.
    let mut world = accruing(Stage::Switched);
    let user = world.trader(USER, FUNDS);
    world.fork.load_program(Binary::Mainnet);
    for (name, works) in legacy_probes(&world, &user) {
        if name == "refresh_market_stats" || name == "create_redemption_request" {
            continue;
        }
        assert!(
            !works,
            "{name} works on the previous program after the switch"
        );
    }
}

// ------------------------------------------------------ configurability

#[test]
fn every_modular_setting_can_be_changed_and_takes_effect() {
    for stage in [Stage::SideBySide, Stage::Switched] {
        let mut world = accruing(stage);
        let user = world.trader(USER, FUNDS);
        let who = user.pubkey();
        let boss = world.boss();
        let b = boss.pubkey();
        let offer = offers::buy(&USDC);
        let buy = |world: &mut World| {
            let take_offer = world.take(&offer, &who, 1_000_000_000);
            world.send_take(&user, take_offer)
        };
        let output = |world: &World| effect(world, &user, |w| buy(w)).onyc;
        assert!(buy(&mut world).ok(), "{stage:?}: baseline");

        // Every component can be switched off and on again.
        let fee = fee_config(fee_instance(6, 0));
        let toggles: Vec<(&str, Box<dyn Fn(bool) -> Instruction>)> = vec![
            (
                "offer",
                Box::new(move |on| set_offer_enabled(&b, &offer, on)),
            ),
            (
                "pricer",
                Box::new(move |on| set_pricer_enabled(&b, &pricer(), on)),
            ),
            (
                "quoter",
                Box::new(move |on| set_quoter_enabled(&b, QuoterKind::Nav, on)),
            ),
            (
                "fee config",
                Box::new(move |on| set_fee_config_enabled(&b, &fee, on)),
            ),
            (
                "managed token",
                Box::new(move |on| set_managed_token_enabled(&b, on)),
            ),
        ];
        for (name, toggle) in &toggles {
            world.boss_each(vec![toggle(false)]);
            assert!(
                !buy(&mut world).ok(),
                "{stage:?}: buy with the {name} disabled"
            );
            world.boss_each(vec![toggle(true)]);
            assert!(
                buy(&mut world).ok(),
                "{stage:?}: buy with the {name} enabled again"
            );
        }

        // The kill switch stops both systems; the boss lifts it.
        world.boss_each(vec![build_set_kill_switch_ix(&b, true)]);
        assert!(
            !buy(&mut world).ok(),
            "{stage:?}: modular buy under the kill switch"
        );
        assert!(
            !world
                .fork
                .send(&buy_permissionless(&who, &USDC, 1_000_000_000), &[&user])
                .ok(),
            "{stage:?}: legacy buy under the kill switch"
        );
        world.boss_each(vec![build_set_kill_switch_ix(&b, false)]);
        assert!(buy(&mut world).ok(), "{stage:?}: after the kill switch");

        // Fee: rate and minimum.
        let free = output(&world);
        world.boss_each(vec![update_fee_config(&b, &fee, 100, 0)]);
        let one_percent = output(&world);
        assert!(
            one_percent < free && one_percent > free * 98 / 100,
            "{stage:?}: 1% fee"
        );
        world.boss_each(vec![update_fee_config(&b, &fee, 100, 500_000_000)]);
        assert!(output(&world) < free * 51 / 100, "{stage:?}: minimum fee");
        world.boss_each(vec![update_fee_config(&b, &fee, 0, 0)]);
        assert_eq!(output(&world), free, "{stage:?}: fee restored");

        // Vault: refill target, share and destination.
        let liquidity = liquidity_vault(&USDC);
        let balances = |world: &World| {
            (
                world.fork.balance(&liquidity, &USDC),
                world.fork.balance(&proceeds_vault(), &USDC),
            )
        };
        let split = |world: &World| {
            let mut copy = world.copy();
            let before = balances(&copy);
            assert!(buy(&mut copy).ok());
            let after = balances(&copy);
            (after.0 - before.0, after.1 - before.1)
        };
        assert_eq!(
            split(&world),
            (0, 1_000_000_000),
            "{stage:?}: no target, all proceeds"
        );
        world.boss_each(vec![update_vault(&b, &liquidity, &b, 10_000, 2_500, 0)]);
        assert_eq!(
            split(&world),
            (250_000_000, 750_000_000),
            "{stage:?}: 25% refill share"
        );
        let other = key(OTHER).pubkey();
        world.boss_each(vec![update_vault(&b, &liquidity, &other, 0, 10_000, 0)]);
        assert_eq!(
            world
                .fork
                .read::<VaultConfig>(&liquidity)
                .withdrawal_destination,
            other
        );
        world.boss_each(vec![update_vault(&b, &liquidity, &b, 0, 10_000, 0)]);

        // Offer: replace the Pricer with another instance at another price. Before
        // the switch only instance 0 follows the main offer; others are free.
        let now = world.fork.now() as u64;
        let vector = PricingVector {
            start_time: now,
            base_time: now,
            base_price: 2_000_000_000,
            apr: 0,
            price_fix_duration: 86_400,
        };
        world.boss_each(vec![
            create_pricer(&b, &ONYC, 5),
            add_pricer_vector(&b, &pricer_at(&ONYC, 5), vector),
        ]);
        let mut parts = mirror_offers(&world.fork)
            .into_iter()
            .find(|parts| parts.address() == offer)
            .unwrap();
        parts.pricer = pricer_at(&ONYC, 5);
        world.boss_each(vec![update_offer(&b, &parts)]);
        assert_eq!(
            output(&world),
            500_000_000_000,
            "{stage:?}: 1000 USDC at 2.0"
        );
        parts.pricer = pricer();
        world.boss_each(vec![update_offer(&b, &parts)]);
        assert_eq!(output(&world), free, "{stage:?}: Pricer restored");

        // Prop AMM parameters.
        let mut config = legacy_prop_amm_config(&world.fork);
        config.curve_peg_haircut_bps += 100;
        world.boss_each(vec![update_prop_amm_config(&b, config)]);
        assert_eq!(
            world
                .fork
                .read::<PropAmmState>(&prop_amm())
                .config
                .curve_peg_haircut_bps,
            config.curve_peg_haircut_bps
        );

        // Whitelist: only listed wallets, and removal closes the door again.
        let listed = offers::buy_whitelisted(&USDC);
        let take_offer = world.take(&listed, &who, 1_000_000_000);
        let outcome = world.send_take(&user, take_offer.clone());
        assert!(
            outcome.is(OnreError::NotWhitelisted),
            "{stage:?}: {outcome:?}"
        );
        world.boss_each(vec![add_to_whitelist(&b, &listed, &who)]);
        world.must_take(&user, take_offer.clone());
        world.boss_each(vec![remove_from_whitelist(&b, &listed, &who)]);
        assert!(
            !world.send_take(&user, take_offer).ok(),
            "{stage:?}: removed from the whitelist"
        );
        let outcome = world
            .fork
            .send_v0(&[add_to_whitelist(&b, &offer, &who)], &[&boss]);
        assert!(
            outcome.is(OnreError::OfferNotWhitelisted),
            "{stage:?}: {outcome:?}"
        );

        // Market stats: a per-mint account can replace the legacy singleton and back.
        world.boss_each(vec![initialize_per_mint_stats(&b)]);
        assert_eq!(selected_stats(&world.fork), per_mint_stats(&ONYC));
        assert!(buy(&mut world).ok(), "{stage:?}: buy with per-mint stats");
        world.boss_each(vec![select_stats(&b, &legacy_stats())]);
        assert!(
            buy(&mut world).ok(),
            "{stage:?}: buy with the legacy stats again"
        );

        // Vault withdrawals pay the configured destination.
        let held = world.fork.balance(&proceeds_vault(), &USDC);
        let before = world.fork.balance(&b, &USDC);
        world.boss_each(vec![withdraw_vault(&b, &proceeds_vault(), &USDC, &b, 0)]);
        assert_eq!(world.fork.balance(&b, &USDC), before + held);
    }
}

#[test]
fn a_bridge_settle_starts_the_next_accrual_from_the_supply_after_the_bridge_change() {
    // A bridge pool settles, then mints or burns outside the program. The settle
    // takes that change, so the next interval accrues on the supply after it.
    let mut world = accruing(Stage::Switched);
    let worker = world.worker();
    let ccip = world.ccip.insecure_clone();
    world.boss_each(vec![set_bridge_settler(
        &world.boss().pubkey(),
        &ccip.pubkey(),
    )]);
    world.fork.advance(86_400);
    let baseline = |fork: &Fork| fork.read::<ManagedTokenBufferState>(&buffer(&ONYC));
    let bridged = 1_000_000_000_000;

    // What 30 days accrue after each kind of settle at the same moment.
    let accrued_after = |world: &World, settle: &dyn Fn(&Fork) -> (Instruction, Keypair)| {
        let mut world = world.copy();
        let (instruction, signer) = settle(&world.fork);
        world.fork.must_v0(&[instruction], &[&signer]);
        let supply = world.fork.supply(&ONYC);
        let state = baseline(&world.fork);
        world.fork.advance(30 * 86_400);
        let instruction = settle_managed(&world.fork, &worker.pubkey());
        world.fork.must_v0(&[instruction], &[&worker]);
        (supply, state, world.fork.supply(&ONYC) - supply)
    };
    let bridge = |change: BridgeSupplyChange| {
        let ccip = ccip.insecure_clone();
        move |fork: &Fork| {
            (
                settle_managed_for_bridge(fork, &ccip.pubkey(), change),
                ccip.insecure_clone(),
            )
        }
    };

    let (supply, state, plain) = accrued_after(&world, &|fork: &Fork| {
        (
            settle_managed(fork, &worker.pubkey()),
            worker.insecure_clone(),
        )
    });
    assert_eq!(state.previous_supply, supply);
    assert!(plain > 0, "the BUFFER accrues");

    let (minted_supply, state, after_mint) =
        accrued_after(&world, &bridge(BridgeSupplyChange::Mint(bridged)));
    assert_eq!(minted_supply, supply, "the settle itself mints the same");
    assert_eq!(state.previous_supply, supply + bridged);
    assert_eq!(state.last_accrual_timestamp, world.fork.now());
    assert!(
        after_mint > plain,
        "a bridge mint accrues from the settle on"
    );

    let (_, state, after_burn) = accrued_after(&world, &bridge(BridgeSupplyChange::Burn(bridged)));
    assert_eq!(state.previous_supply, supply - bridged);
    assert!(after_burn < plain, "bridged-out ONyc stops accruing");

    // Accrual is linear in supply. `plain` is already rounded, so scaling it can be
    // off by the scale factor in base units.
    let expected = |supply_with: u64| (plain as u128 * supply_with as u128 / supply as u128) as u64;
    let tolerance = |supply_with: u64| supply_with.div_ceil(supply) + 1;
    assert!(after_mint.abs_diff(expected(supply + bridged)) <= tolerance(supply + bridged));
    assert!(after_burn.abs_diff(expected(supply - bridged)) <= tolerance(supply - bridged));

    // No change leaves the baseline at the supply, and a burn above supply fails.
    let (_, state, unchanged) = accrued_after(&world, &bridge(BridgeSupplyChange::Mint(0)));
    assert_eq!((state.previous_supply, unchanged), (supply, plain));
    let too_much = settle_managed_for_bridge(
        &world.fork,
        &ccip.pubkey(),
        BridgeSupplyChange::Burn(u64::MAX),
    );
    assert!(world
        .fork
        .send_v0(&[too_much], &[&ccip])
        .is(OnreError::MathOverflow));
}

#[test]
fn a_bridge_settle_reports_the_supply_after_the_bridge_change_in_the_market_stats() {
    // The pool mints or burns right after the settle, so the stats the settle
    // writes already count that change, as a refresh after it would.
    let mut world = accruing(Stage::Switched);
    let ccip = world.ccip.insecure_clone();
    world.boss_each(vec![set_bridge_settler(
        &world.boss().pubkey(),
        &ccip.pubkey(),
    )]);
    world.fork.advance(86_400);
    let bridged = 1_000_000_000_000;

    for (change, sign) in [
        (BridgeSupplyChange::Mint(bridged), 1_i128),
        (BridgeSupplyChange::Burn(bridged), -1),
        (BridgeSupplyChange::Mint(0), 0),
    ] {
        let mut world = world.copy();
        let instruction = settle_managed_for_bridge(&world.fork, &ccip.pubkey(), change);
        world.fork.must_v0(&[instruction], &[&ccip]);
        let supply = world.fork.supply(&ONYC);
        let after = (supply as i128 + sign * bridged as i128) as u64;
        let stats = stats(&world.fork);
        let price = pricer_price(&world.fork);
        let circulating = after - excluded_balance(&world.fork);
        assert_eq!(
            stats.circulating_supply, circulating,
            "{change:?}: circulating"
        );
        assert_eq!(
            stats.tvl as u128,
            circulating as u128 * price as u128 / 1_000_000_000,
            "{change:?}: TVL"
        );
        assert_eq!(stats.nav, price, "{change:?}: NAV");
    }
}

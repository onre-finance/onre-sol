//! The current build against the binary deployed on mainnet, on a mainnet snapshot:
//! the legacy instructions must behave exactly as they do today.
//!
//! Every step runs on two copies of the snapshot, one per binary, and must give the
//! same result (success or the same error), the same events, and the same bytes in
//! every snapshot account and every account the step touches.
mod common;
#[path = "mainnet_fork/mod.rs"]
mod fork;

use anchor_lang::{AccountDeserialize, Discriminator};
use common::*;
use fork::*;
use onreapp::instructions::{
    BufferState, Offer, PropAmmPairState, RedemptionOffer, RedemptionRequest,
};
use onreapp::state::{
    CirculatingSupplyExcludedAccounts, CirculatingSupplyExcludedBalance, ConfigurableVault,
    MarketStats, PermissionlessAuthority, State,
};
use solana_sdk::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
    signature::Keypair,
    signer::Signer,
};

const USER: u8 = 10;
const OTHER: u8 = 11;

/// Both forks with two funded users, and the accounts to compare after each step.
struct World {
    pair: Pair,
    user: Keypair,
    other: Keypair,
    boss: Keypair,
    worker: Keypair,
    watched: Vec<Pubkey>,
    /// `(step, mainnet compute units, current compute units)` of successful steps.
    compute: Vec<(String, u64, u64)>,
}

impl World {
    fn new() -> Self {
        let mut pair = Pair::new();
        let (user, other) = (key(USER), key(OTHER));
        let mut watched = Vec::new();
        for who in [&user, &other] {
            for mint in [USDC, USDG, ONYC] {
                watched.push(ata(&who.pubkey(), &mint));
            }
        }
        pair.each(|f| {
            f.actor(USER);
            f.actor(OTHER);
            for who in [key(USER), key(OTHER)] {
                f.fund(&who.pubkey(), &USDC, 50_000_000_000_000);
                f.fund(&who.pubkey(), &USDG, 50_000_000_000_000);
            }
        });
        let (boss, worker) = (key(1), key(2));
        Self {
            pair,
            user,
            other,
            boss,
            worker,
            watched,
            compute: Vec::new(),
        }
    }

    /// One transaction on both forks: same outcome, same events, same state.
    fn step(
        &mut self,
        what: &str,
        instructions: Vec<Instruction>,
        signers: &[&Keypair],
    ) -> Outcome {
        let outcome = self.pair.send(what, |_| instructions.clone(), signers);
        self.pair.assert_same_state(what, &self.watched);
        if outcome.ok() {
            self.compute.push((
                what.to_string(),
                self.pair.mainnet.last_compute_units,
                self.pair.current.last_compute_units,
            ));
        }
        outcome
    }

    fn must(&mut self, what: &str, instructions: Vec<Instruction>, signers: &[&Keypair]) {
        let outcome = self.step(what, instructions, signers);
        assert!(outcome.ok(), "{what}: {outcome:?}");
    }

    fn advance(&mut self, seconds: u64) {
        self.pair.each(|f| f.advance(seconds));
    }

    fn balance(&self, owner: &Pubkey, mint: &Pubkey) -> u64 {
        self.pair.current.balance(owner, mint)
    }

    fn stats(&self) -> MarketStats {
        read_market_stats(&self.pair.current.svm)
    }
}

fn buy_permissionless(user: &Pubkey, asset: &Pubkey, amount: u64) -> Vec<Instruction> {
    vec![build_take_offer_permissionless_v2_ix_with_main_offer(
        user,
        &key(1).pubkey(),
        asset,
        &ONYC,
        amount,
        &token_program(asset),
        &TOKEN_PROGRAM_ID,
        &main_offer(),
    )]
}

fn buy_direct(user: &Pubkey, asset: &Pubkey, amount: u64) -> Vec<Instruction> {
    vec![build_take_offer_v2_ix_with_main_offer(
        user,
        &key(1).pubkey(),
        asset,
        &ONYC,
        amount,
        None,
        &token_program(asset),
        &TOKEN_PROGRAM_ID,
        &main_offer(),
    )]
}

fn swap_buy(user: &Pubkey, amount: u64, minimum_out: u64) -> Vec<Instruction> {
    vec![build_open_swap_buy_ix_with_main_offer(
        &ONYC,
        user,
        &key(1).pubkey(),
        &USDG,
        &ONYC,
        amount,
        minimum_out,
        &TOKEN_2022_PROGRAM_ID,
        &TOKEN_PROGRAM_ID,
        &main_offer(),
    )]
}

fn swap_sell(user: &Pubkey, amount: u64, minimum_out: u64) -> Vec<Instruction> {
    vec![build_open_swap_sell_ix_with_main_offer(
        &ONYC,
        user,
        &key(1).pubkey(),
        &ONYC,
        &USDG,
        amount,
        minimum_out,
        &TOKEN_PROGRAM_ID,
        &TOKEN_2022_PROGRAM_ID,
        &main_offer(),
    )]
}

fn request_address(redeemer: &Pubkey, asset: &Pubkey, id: &str) -> Pubkey {
    find_redemption_request_pda(&find_redemption_offer_pda(&ONYC, asset).0, redeemer, id).0
}

fn redeem_create(redeemer: &Pubkey, asset: &Pubkey, amount: u64, id: &str) -> Vec<Instruction> {
    vec![build_create_redemption_request_ix(
        redeemer,
        &ONYC,
        asset,
        amount,
        id,
        &TOKEN_PROGRAM_ID,
    )]
}

fn redeem_fulfill(
    worker: &Pubkey,
    redeemer: &Pubkey,
    asset: &Pubkey,
    id: &str,
    amount: u64,
) -> Vec<Instruction> {
    vec![build_fulfill_redemption_request_ix_with_main_offer(
        worker,
        &key(1).pubkey(),
        &find_offer_pda(asset, &ONYC).0,
        &main_offer(),
        redeemer,
        &ONYC,
        asset,
        id,
        &TOKEN_PROGRAM_ID,
        &token_program(asset),
        amount,
    )]
}

fn redeem_cancel(
    signer: &Pubkey,
    redeemer: &Pubkey,
    worker: &Pubkey,
    asset: &Pubkey,
    id: &str,
) -> Vec<Instruction> {
    vec![build_cancel_redemption_request_ix(
        signer, redeemer, worker, &ONYC, asset, id,
    )]
}

fn settle(worker: &Pubkey) -> Vec<Instruction> {
    vec![build_settle_buffer_ix(worker, &main_offer(), &ONYC)]
}

fn mint_to(boss: &Pubkey, amount: u64) -> Vec<Instruction> {
    vec![build_mint_to_ix_for_offer(
        boss,
        &ONYC,
        amount,
        &TOKEN_PROGRAM_ID,
        &main_offer(),
    )]
}

fn refresh(signer: &Pubkey) -> Vec<Instruction> {
    vec![build_refresh_market_stats_ix(signer, &USDC, &ONYC)]
}

/// Small deterministic generator for the random sequences.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }
}

#[test]
fn every_program_account_on_mainnet_loads_under_the_current_types() {
    let fork = Fork::new(Binary::Current);
    let mut seen = std::collections::BTreeMap::<&str, u32>::new();
    for address in &fork.snapshot {
        let account = fork.svm.get_account(address).unwrap();
        if account.owner != PROGRAM_ID {
            continue;
        }
        let data = account.data.as_slice();
        let name = match &data[..8.min(data.len())] {
            d if d == State::DISCRIMINATOR => State::try_deserialize(&mut &*data).map(|_| "State"),
            d if d == MarketStats::DISCRIMINATOR => {
                MarketStats::try_deserialize(&mut &*data).map(|_| "MarketStats")
            }
            d if d == CirculatingSupplyExcludedAccounts::DISCRIMINATOR => {
                CirculatingSupplyExcludedAccounts::try_deserialize(&mut &*data)
                    .map(|_| "CirculatingSupplyExcludedAccounts")
            }
            d if d == CirculatingSupplyExcludedBalance::DISCRIMINATOR => {
                CirculatingSupplyExcludedBalance::try_deserialize(&mut &*data)
                    .map(|_| "CirculatingSupplyExcludedBalance")
            }
            d if d == ConfigurableVault::DISCRIMINATOR => {
                ConfigurableVault::try_deserialize(&mut &*data).map(|_| "ConfigurableVault")
            }
            d if d == RedemptionOffer::DISCRIMINATOR => {
                RedemptionOffer::try_deserialize(&mut &*data).map(|_| "RedemptionOffer")
            }
            d if d == RedemptionRequest::DISCRIMINATOR => {
                RedemptionRequest::try_deserialize(&mut &*data).map(|_| "RedemptionRequest")
            }
            d if d == PropAmmPairState::DISCRIMINATOR => {
                PropAmmPairState::try_deserialize(&mut &*data).map(|_| "PropAmmPairState")
            }
            d if d == BufferState::DISCRIMINATOR => {
                BufferState::try_deserialize(&mut &*data).map(|_| "BufferState")
            }
            d if d == PermissionlessAuthority::DISCRIMINATOR => {
                PermissionlessAuthority::try_deserialize(&mut &*data)
                    .map(|_| "PermissionlessAuthority")
            }
            d if d == Offer::DISCRIMINATOR => {
                // Zero-copy: the stored size must be exactly the current struct.
                assert_eq!(
                    data.len(),
                    8 + std::mem::size_of::<Offer>(),
                    "Offer {address}"
                );
                Ok("Offer")
            }
            // The permissionless authority was created by an early version under the
            // type name `PermissionlessAccount`. The program only signs with this PDA
            // and never reads it, so the old type name is harmless.
            d if d == anchor_discriminator("account", "PermissionlessAccount") => {
                assert_eq!(*address, find_permissionless_authority_pda().0);
                Ok("PermissionlessAccount (legacy name)")
            }
            // Program-owned accounts that carry no data of ours (never initialized).
            d if d.iter().all(|byte| *byte == 0) => Ok("empty"),
            other => panic!("{address}: unknown account type {other:?}"),
        }
        .unwrap_or_else(|error| panic!("{address} no longer deserializes: {error:?}"));
        *seen.entry(name).or_default() += 1;
    }
    // The snapshot has the accounts the legacy system runs on.
    for required in [
        "State",
        "Offer",
        "RedemptionOffer",
        "PropAmmPairState",
        "BufferState",
        "MarketStats",
        "ConfigurableVault",
    ] {
        assert!(
            seen.contains_key(required),
            "snapshot has no {required}: {seen:?}"
        );
    }
}

#[test]
fn upgrading_changes_no_account() {
    // Loading the new binary over the deployed one touches nothing but the program.
    let mut fork = Fork::new(Binary::Mainnet);
    let before = fork.accounts(&[]);
    fork.load_program(Binary::Current);
    assert_eq!(fork.accounts(&[]), before);
}

#[test]
fn buys_match_for_both_offers_and_every_size() {
    let mut w = World::new();
    let user = w.user.insecure_clone();
    for asset in [USDC, USDG] {
        for amount in [
            1,
            999,
            1_000_000,
            1_000_000_000,
            250_000_000_000,
            4_000_000_000_000,
        ] {
            let before = w.balance(&user.pubkey(), &ONYC);
            w.must(
                &format!("permissionless buy {amount} of {asset}"),
                buy_permissionless(&user.pubkey(), &asset, amount),
                &[&user],
            );
            let permissionless = w.balance(&user.pubkey(), &ONYC) - before;
            w.must(
                &format!("direct buy {amount} of {asset}"),
                buy_direct(&user.pubkey(), &asset, amount),
                &[&user],
            );
            // Both paths price at the same NAV with today's zero fees.
            assert_eq!(
                w.balance(&user.pubkey(), &ONYC) - before - permissionless,
                permissionless
            );
        }
        // Zero input and more than the user holds fail the same way on both.
        assert!(!w
            .step(
                "zero buy",
                buy_permissionless(&user.pubkey(), &asset, 0),
                &[&user]
            )
            .ok());
        assert!(!w
            .step(
                "unfunded buy",
                buy_permissionless(&user.pubkey(), &asset, u64::MAX / 2),
                &[&user]
            )
            .ok());
    }
}

#[test]
fn prop_amm_buys_and_sells_match_across_sizes() {
    let mut w = World::new();
    let user = w.user.insecure_clone();
    w.must(
        "seed ONyc",
        buy_permissionless(&user.pubkey(), &USDC, 20_000_000_000_000),
        &[&user],
    );
    for amount in [1_000_000, 1_000_000_000, 750_000_000_000] {
        w.must(
            &format!("open_swap_buy {amount}"),
            swap_buy(&user.pubkey(), amount, 0),
            &[&user],
        );
    }
    let mut sold_something = false;
    for amount in [
        1,
        1_000_000_000,
        2_000_000_000,
        37_000_000_000,
        1_234_567_891_234,
        9_000_000_000_000_000,
    ] {
        // Dust below the minimum haircut and a sell beyond liquidity fail on both.
        sold_something |= w
            .step(
                &format!("open_swap_sell {amount}"),
                swap_sell(&user.pubkey(), amount, 0),
                &[&user],
            )
            .ok();
    }
    assert!(sold_something);
    // Slippage protection rejects on both.
    assert!(!w
        .step(
            "sell with unreachable minimum",
            swap_sell(&user.pubkey(), 5_000_000_000, u64::MAX),
            &[&user]
        )
        .ok());
    assert!(!w
        .step(
            "buy with unreachable minimum",
            swap_buy(&user.pubkey(), 5_000_000, u64::MAX),
            &[&user]
        )
        .ok());
}

#[test]
fn prop_amm_pressure_matches_through_every_epoch_phase() {
    let mut w = World::new();
    let (user, other) = (w.user.insecure_clone(), w.other.insecure_clone());
    w.must(
        "seed user",
        buy_permissionless(&user.pubkey(), &USDC, 20_000_000_000_000),
        &[&user],
    );
    w.must(
        "seed other",
        buy_permissionless(&other.pubkey(), &USDC, 20_000_000_000_000),
        &[&other],
    );
    let tracker = find_prop_amm_pair_state_pda(&find_offer_pda(&USDG, &ONYC).0).0;
    let state = |w: &World| {
        let account = w.pair.current.svm.get_account(&tracker).unwrap();
        PropAmmPairState::try_deserialize(&mut account.data.as_slice()).unwrap()
    };
    let epoch = state(&w).epoch_duration_seconds as u64;

    // Inside one epoch: pressure accumulates, buys relieve it.
    for round in 0..4 {
        w.must(
            &format!("sell in epoch, round {round}"),
            swap_sell(&user.pubkey(), 400_000_000_000, 0),
            &[&user],
        );
        w.advance(epoch / 10);
        // Buys worth less than the sells, so net sell pressure remains.
        w.must(
            &format!("buy in epoch, round {round}"),
            swap_buy(&other.pubkey(), 100_000_000, 0),
            &[&other],
        );
    }
    // In the epoch after the stored one, before and after a trade rolls the tracker.
    w.advance(epoch);
    w.must(
        "sell that rolls the tracker",
        swap_sell(&other.pubkey(), 300_000_000_000, 0),
        &[&other],
    );
    let rolled = state(&w);
    assert!(rolled.prev_net_sell_value_stable > 0);
    // Deployed rule: the roll restarts the epoch at the trade's own timestamp.
    assert_eq!(rolled.epoch_start, w.pair.current.now());
    w.advance(epoch / 2);
    w.must(
        "sell against decayed pressure",
        swap_sell(&user.pubkey(), 300_000_000_000, 0),
        &[&user],
    );
    // Late in the following epoch, with no roll yet.
    w.advance(epoch + epoch / 2);
    w.must(
        "sell late in the following epoch",
        swap_sell(&user.pubkey(), 300_000_000_000, 0),
        &[&user],
    );
    // After two or more idle epochs history is gone.
    w.advance(3 * epoch);
    w.must(
        "sell after expiry",
        swap_sell(&other.pubkey(), 300_000_000_000, 0),
        &[&other],
    );
    assert_eq!(state(&w).prev_net_sell_value_stable, 0);
}

#[test]
fn redemptions_match_from_request_to_fulfillment_and_cancel() {
    let mut w = World::new();
    let (user, worker, other) = (
        w.user.insecure_clone(),
        w.worker.insecure_clone(),
        w.other.insecure_clone(),
    );
    w.must(
        "seed ONyc",
        buy_permissionless(&user.pubkey(), &USDC, 5_000_000_000_000),
        &[&user],
    );
    // The legacy redemption vaults hold little on mainnet; give them enough to pay.
    w.pair.each(|f| {
        let vault = find_redemption_vault_authority_pda().0;
        f.fund(&vault, &USDC, 10_000_000_000_000);
        let existing = f.balance(&vault, &USDG);
        f.fund(&vault, &USDG, existing.max(10_000_000_000_000));
    });
    for asset in [USDC, USDG] {
        let id = if asset == USDC {
            "fork-usdc"
        } else {
            "fork-usdg"
        };
        w.watched.push(request_address(&user.pubkey(), &asset, id));
        w.must(
            "create request",
            redeem_create(&user.pubkey(), &asset, 1_000_000_000_000, id),
            &[&user],
        );
        // Only the worker fulfills.
        assert!(!w
            .step(
                "fulfill by a stranger",
                redeem_fulfill(&other.pubkey(), &user.pubkey(), &asset, id, 1),
                &[&other]
            )
            .ok());
        let before = w.balance(&user.pubkey(), &asset);
        w.must(
            "partial fulfill",
            redeem_fulfill(
                &worker.pubkey(),
                &user.pubkey(),
                &asset,
                id,
                400_000_000_000,
            ),
            &[&worker],
        );
        assert!(w.balance(&user.pubkey(), &asset) > before);
        assert!(!w
            .step(
                "over-fulfill",
                redeem_fulfill(
                    &worker.pubkey(),
                    &user.pubkey(),
                    &asset,
                    id,
                    600_000_000_001
                ),
                &[&worker]
            )
            .ok());
        w.must(
            "fulfill the rest",
            redeem_fulfill(
                &worker.pubkey(),
                &user.pubkey(),
                &asset,
                id,
                600_000_000_000,
            ),
            &[&worker],
        );

        let cancelled = if asset == USDC {
            "fork-cancel-usdc"
        } else {
            "fork-cancel-usdg"
        };
        w.watched
            .push(request_address(&user.pubkey(), &asset, cancelled));
        let onyc = w.balance(&user.pubkey(), &ONYC);
        w.must(
            "create request to cancel",
            redeem_create(&user.pubkey(), &asset, 77_000_000_000, cancelled),
            &[&user],
        );
        assert!(!w
            .step(
                "cancel by a stranger",
                redeem_cancel(
                    &other.pubkey(),
                    &user.pubkey(),
                    &worker.pubkey(),
                    &asset,
                    cancelled
                ),
                &[&other]
            )
            .ok());
        w.must(
            "cancel by the redeemer",
            redeem_cancel(
                &user.pubkey(),
                &user.pubkey(),
                &worker.pubkey(),
                &asset,
                cancelled,
            ),
            &[&user],
        );
        assert_eq!(w.balance(&user.pubkey(), &ONYC), onyc);
    }
}

#[test]
fn redemption_requests_pending_on_mainnet_survive_the_upgrade() {
    // Requests that exist in the snapshot are fulfilled or cancelled by the worker
    // with the same result under either binary.
    let mut w = World::new();
    let worker = w.worker.insecure_clone();
    let pending: Vec<(Pubkey, RedemptionRequest)> = w
        .pair
        .current
        .snapshot
        .iter()
        .filter_map(|address| {
            let account = w.pair.current.svm.get_account(address)?;
            (account.owner == PROGRAM_ID
                && account.data.starts_with(RedemptionRequest::DISCRIMINATOR))
            .then(|| {
                (
                    *address,
                    RedemptionRequest::try_deserialize(&mut account.data.as_slice()).unwrap(),
                )
            })
        })
        .collect();
    assert!(
        !pending.is_empty(),
        "the snapshot has no pending redemption request"
    );
    w.pair.each(|f| {
        let vault = find_redemption_vault_authority_pda().0;
        for asset in [USDC, USDG] {
            let existing = f.balance(&vault, &asset);
            f.fund(&vault, &asset, existing.max(50_000_000_000_000));
        }
    });
    for (index, (address, request)) in pending.iter().enumerate() {
        let offer_account = w.pair.current.svm.get_account(&request.offer).unwrap();
        let offer = RedemptionOffer::try_deserialize(&mut offer_account.data.as_slice()).unwrap();
        let asset = offer.token_out_mint;
        let remaining = request.amount - request.fulfilled_amount;
        w.watched.push(ata(&request.redeemer, &asset));
        w.watched.push(ata(&request.redeemer, &ONYC));
        let id = request.request_id.clone();
        assert_eq!(request_address(&request.redeemer, &asset, &id), *address);
        let outcome = if index % 2 == 0 {
            w.step(
                "fulfill a mainnet request",
                redeem_fulfill(&worker.pubkey(), &request.redeemer, &asset, &id, remaining),
                &[&worker],
            )
        } else {
            w.step(
                "cancel a mainnet request",
                redeem_cancel(
                    &worker.pubkey(),
                    &request.redeemer,
                    &worker.pubkey(),
                    &asset,
                    &id,
                ),
                &[&worker],
            )
        };
        assert!(outcome.ok(), "request {address}: {outcome:?}");
    }
}

#[test]
fn buffer_settlement_minting_and_stats_match_over_time() {
    let mut w = World::new();
    let (user, boss, worker) = (
        w.user.insecure_clone(),
        w.boss.insecure_clone(),
        w.worker.insecure_clone(),
    );
    w.watched.push(ata(&boss.pubkey(), &ONYC));
    w.must("refresh stats", refresh(&worker.pubkey()), &[&worker]);
    w.must(
        "settle with mainnet settings",
        settle(&worker.pubkey()),
        &[&worker],
    );
    w.must(
        "mint_to",
        mint_to(&boss.pubkey(), 123_456_789_000),
        &[&boss],
    );
    assert!(!w
        .step(
            "mint_to by the worker",
            mint_to(&worker.pubkey(), 1),
            &[&worker]
        )
        .ok());

    // Turn the BUFFER on, as the boss could today, and let it accrue through trades.
    w.must(
        "set gross APR",
        vec![build_set_buffer_gross_yield_ix(
            &boss.pubkey(),
            &main_offer(),
            &ONYC,
            150_000,
        )],
        &[&boss],
    );
    w.must(
        "set BUFFER fees",
        vec![build_set_buffer_fee_config_ix(
            &boss.pubkey(),
            &main_offer(),
            &ONYC,
            100,
            1_000,
            true,
        )],
        &[&boss],
    );
    let supply = w.pair.current.supply(&ONYC);
    for day in 0..5 {
        w.advance(86_400);
        w.must(
            &format!("buy on day {day}"),
            buy_permissionless(&user.pubkey(), &USDC, 3_000_000_000),
            &[&user],
        );
        w.must(
            &format!("settle on day {day}"),
            settle(&worker.pubkey()),
            &[&worker],
        );
        w.must(
            &format!("refresh on day {day}"),
            refresh(&worker.pubkey()),
            &[&worker],
        );
    }
    assert!(
        w.pair.current.supply(&ONYC) > supply,
        "the BUFFER minted nothing"
    );
    w.must(
        "mint_to after accrual",
        mint_to(&boss.pubkey(), 1_000_000_000),
        &[&boss],
    );

    // The published stats are consistent with themselves.
    let stats = w.stats();
    assert!(stats.nav > 1_000_000_000);
    assert_eq!(
        stats.tvl as u128,
        stats.circulating_supply as u128 * stats.nav as u128 / 1_000_000_000
    );
}

#[test]
fn boss_settings_take_effect_identically() {
    let mut w = World::new();
    let (user, boss, worker, other) = (
        w.user.insecure_clone(),
        w.boss.insecure_clone(),
        w.worker.insecure_clone(),
        w.other.insecure_clone(),
    );
    w.watched.push(ata(&boss.pubkey(), &ONYC));
    w.watched.push(ata(&boss.pubkey(), &USDC));
    w.must(
        "seed ONyc",
        buy_permissionless(&user.pubkey(), &USDC, 2_000_000_000_000),
        &[&user],
    );

    // Fees.
    assert!(!w
        .step(
            "fee change by a stranger",
            vec![build_update_offer_permissionless_fee_ix(
                &other.pubkey(),
                &USDC,
                &ONYC,
                50
            )],
            &[&other]
        )
        .ok());
    w.must(
        "permissionless fee 0.5%",
        vec![build_update_offer_permissionless_fee_ix(
            &boss.pubkey(),
            &USDC,
            &ONYC,
            50,
        )],
        &[&boss],
    );
    w.must(
        "direct fee 0.3%",
        vec![build_update_offer_fee_ix(&boss.pubkey(), &USDC, &ONYC, 30)],
        &[&boss],
    );
    let before = w.balance(&user.pubkey(), &ONYC);
    w.must(
        "buy with the permissionless fee",
        buy_permissionless(&user.pubkey(), &USDC, 1_000_000_000),
        &[&user],
    );
    let with_fee = w.balance(&user.pubkey(), &ONYC) - before;
    w.must(
        "buy with the direct fee",
        buy_direct(&user.pubkey(), &USDC, 1_000_000_000),
        &[&user],
    );
    assert!(
        w.balance(&user.pubkey(), &ONYC) - before - with_fee > with_fee,
        "the lower fee did not give more"
    );
    w.must(
        "redemption fee 1%",
        vec![build_update_redemption_offer_fee_ix(
            &boss.pubkey(),
            &ONYC,
            &USDC,
            100,
        )],
        &[&boss],
    );

    // A scheduled price.
    let start = w.pair.current.now() as u64 + 3_600;
    w.must(
        "schedule a price",
        vec![build_add_offer_vector_ix(
            &boss.pubkey(),
            &USDC,
            &ONYC,
            Some(start),
            start,
            1_250_000_000,
            80_000,
            86_400,
        )],
        &[&boss],
    );
    w.advance(3_700);
    w.must(
        "refresh at the new price",
        refresh(&worker.pubkey()),
        &[&worker],
    );
    assert!(w.stats().nav >= 1_250_000_000);
    w.must(
        "buy at the new price",
        buy_permissionless(&user.pubkey(), &USDC, 1_000_000_000),
        &[&user],
    );

    // Disabling an offer, and the kill switch.
    w.must(
        "disable the USDC offer",
        vec![build_set_offer_disabled_ix(
            &boss.pubkey(),
            &USDC,
            &ONYC,
            true,
        )],
        &[&boss],
    );
    assert!(!w
        .step(
            "buy on a disabled offer",
            buy_permissionless(&user.pubkey(), &USDC, 1_000_000),
            &[&user]
        )
        .ok());
    w.must(
        "enable it again",
        vec![build_set_offer_disabled_ix(
            &boss.pubkey(),
            &USDC,
            &ONYC,
            false,
        )],
        &[&boss],
    );
    assert!(!w
        .step(
            "kill switch by a stranger",
            vec![build_set_kill_switch_ix(&other.pubkey(), true)],
            &[&other]
        )
        .ok());
    w.must(
        "kill switch on",
        vec![build_set_kill_switch_ix(&boss.pubkey(), true)],
        &[&boss],
    );
    assert!(!w
        .step(
            "buy while killed",
            buy_permissionless(&user.pubkey(), &USDG, 1_000_000),
            &[&user]
        )
        .ok());
    assert!(!w
        .step(
            "sell while killed",
            swap_sell(&user.pubkey(), 10_000_000_000, 0),
            &[&user]
        )
        .ok());
    w.must(
        "kill switch off",
        vec![build_set_kill_switch_ix(&boss.pubkey(), false)],
        &[&boss],
    );

    // Prop AMM curve and the redemption vault target.
    w.must(
        "reconfigure the Prop AMM",
        vec![build_configure_prop_amm_ix(
            &boss.pubkey(),
            &USDG,
            &ONYC,
            true,
            1_500,
            20_000,
        )],
        &[&boss],
    );
    w.must(
        "sell on the new curve",
        swap_sell(&user.pubkey(), 50_000_000_000, 0),
        &[&user],
    );
    w.must(
        "vault target 5%",
        vec![build_update_redemption_offer_vault_target_ix(
            &boss.pubkey(),
            &ONYC,
            &USDG,
            500,
        )],
        &[&boss],
    );
    w.must(
        "refresh for the target",
        refresh(&worker.pubkey()),
        &[&worker],
    );
    w.must(
        "sell against the target",
        swap_sell(&user.pubkey(), 50_000_000_000, 0),
        &[&user],
    );
    w.must(
        "disable the Prop AMM",
        vec![build_configure_prop_amm_ix(
            &boss.pubkey(),
            &USDG,
            &ONYC,
            false,
            1_500,
            20_000,
        )],
        &[&boss],
    );
    assert!(!w
        .step(
            "sell on a disabled Prop AMM",
            swap_sell(&user.pubkey(), 50_000_000_000, 0),
            &[&user]
        )
        .ok());

    // Vaults: only the boss withdraws custody.
    assert!(!w
        .step(
            "offer vault withdraw by a stranger",
            vec![build_offer_vault_withdraw_ix(
                &other.pubkey(),
                &USDC,
                1,
                &TOKEN_PROGRAM_ID
            )],
            &[&other]
        )
        .ok());
    assert!(!w
        .step(
            "redemption vault withdraw by a stranger",
            vec![build_redemption_vault_withdraw_ix(
                &other.pubkey(),
                &USDG,
                1,
                &TOKEN_2022_PROGRAM_ID
            )],
            &[&other]
        )
        .ok());
    w.must(
        "redemption vault deposit",
        vec![build_redemption_vault_deposit_ix(
            &user.pubkey(),
            &USDC,
            5_000_000,
            &TOKEN_PROGRAM_ID,
        )],
        &[&user],
    );
}

#[test]
fn a_random_sequence_of_legacy_activity_matches_step_by_step() {
    let mut w = World::new();
    let (user, other, boss, worker) = (
        w.user.insecure_clone(),
        w.other.insecure_clone(),
        w.boss.insecure_clone(),
        w.worker.insecure_clone(),
    );
    w.watched.push(ata(&boss.pubkey(), &ONYC));
    w.pair.each(|f| {
        let vault = find_redemption_vault_authority_pda().0;
        f.fund(&vault, &USDC, 10_000_000_000_000);
    });
    w.must(
        "seed user",
        buy_permissionless(&user.pubkey(), &USDC, 30_000_000_000_000),
        &[&user],
    );
    w.must(
        "seed other",
        buy_permissionless(&other.pubkey(), &USDG, 30_000_000_000_000),
        &[&other],
    );
    w.must(
        "BUFFER on",
        vec![build_set_buffer_gross_yield_ix(
            &boss.pubkey(),
            &main_offer(),
            &ONYC,
            130_000,
        )],
        &[&boss],
    );

    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let mut requests: Vec<(Keypair, Pubkey, String, u64)> = Vec::new();
    let (mut succeeded, mut failed) = (0, 0);
    for step in 0..250 {
        let who = if rng.next() % 2 == 0 {
            user.insecure_clone()
        } else {
            other.insecure_clone()
        };
        let asset = if rng.next() % 2 == 0 { USDC } else { USDG };
        // Mostly short gaps, sometimes hours or days, to cross steps and epochs.
        let gap = match rng.next() % 10 {
            0 => rng.range(3_600, 86_400),
            1 => rng.range(86_400, 400_000),
            _ => rng.range(0, 600),
        };
        w.advance(gap);
        let outcome = match rng.next() % 12 {
            0 | 1 => w.step(
                &format!("#{step} permissionless buy"),
                buy_permissionless(&who.pubkey(), &asset, rng.range(1, 2_000_000_000_000)),
                &[&who],
            ),
            2 => w.step(
                &format!("#{step} direct buy"),
                buy_direct(&who.pubkey(), &asset, rng.range(1, 500_000_000_000)),
                &[&who],
            ),
            3 | 4 => w.step(
                &format!("#{step} swap buy"),
                swap_buy(&who.pubkey(), rng.range(1_000, 800_000_000_000), 0),
                &[&who],
            ),
            5 | 6 | 7 => w.step(
                &format!("#{step} swap sell"),
                swap_sell(&who.pubkey(), rng.range(1_000_000_000, 900_000_000_000), 0),
                &[&who],
            ),
            8 => {
                let id = format!("rnd-{step}");
                let amount = rng.range(1_000_000_000, 300_000_000_000);
                w.watched.push(request_address(&who.pubkey(), &asset, &id));
                let outcome = w.step(
                    &format!("#{step} create request"),
                    redeem_create(&who.pubkey(), &asset, amount, &id),
                    &[&who],
                );
                if outcome.ok() {
                    requests.push((who.insecure_clone(), asset, id, amount));
                }
                outcome
            }
            9 => match requests.pop() {
                Some((redeemer, asset, id, _)) if rng.next() % 3 == 0 => w.step(
                    &format!("#{step} cancel request"),
                    redeem_cancel(
                        &redeemer.pubkey(),
                        &redeemer.pubkey(),
                        &worker.pubkey(),
                        &asset,
                        &id,
                    ),
                    &[&redeemer],
                ),
                Some((redeemer, asset, id, amount)) => w.step(
                    &format!("#{step} fulfill request"),
                    redeem_fulfill(&worker.pubkey(), &redeemer.pubkey(), &asset, &id, amount),
                    &[&worker],
                ),
                None => w.step(&format!("#{step} refresh"), refresh(&who.pubkey()), &[&who]),
            },
            10 => w.step(
                &format!("#{step} settle"),
                settle(&worker.pubkey()),
                &[&worker],
            ),
            _ => w.step(
                &format!("#{step} mint_to"),
                mint_to(&boss.pubkey(), rng.range(1, 50_000_000_000_000)),
                &[&boss],
            ),
        };
        if outcome.ok() {
            succeeded += 1;
        } else {
            failed += 1;
        }
    }
    // The sequence exercises real activity, not a wall of failures.
    assert!(succeeded > 150, "{succeeded} succeeded, {failed} failed");
}

#[test]
fn the_upgrade_can_land_in_the_middle_of_activity() {
    // One fork is upgraded half-way; the other stays on the deployed binary. Both
    // run the same steps and must end in the same state.
    let mut reference = Fork::new(Binary::Mainnet);
    let mut upgraded = Fork::new(Binary::Mainnet);
    let (user, worker) = (key(USER), key(2));
    let mut watched = vec![
        ata(&user.pubkey(), &USDC),
        ata(&user.pubkey(), &USDG),
        ata(&user.pubkey(), &ONYC),
    ];
    for f in [&mut reference, &mut upgraded] {
        f.actor(USER);
        f.fund(&user.pubkey(), &USDC, 20_000_000_000_000);
        f.fund(&user.pubkey(), &USDG, 1_000_000_000_000);
        f.fund(
            &find_redemption_vault_authority_pda().0,
            &USDC,
            10_000_000_000_000,
        );
    }
    let id = "mid-upgrade";
    watched.push(request_address(&user.pubkey(), &USDC, id));
    let before: Vec<(Vec<Instruction>, Keypair)> = vec![
        (
            buy_permissionless(&user.pubkey(), &USDC, 9_000_000_000_000),
            user.insecure_clone(),
        ),
        (
            swap_sell(&user.pubkey(), 800_000_000_000, 0),
            user.insecure_clone(),
        ),
        (
            redeem_create(&user.pubkey(), &USDC, 500_000_000_000, id),
            user.insecure_clone(),
        ),
        (
            redeem_fulfill(&worker.pubkey(), &user.pubkey(), &USDC, id, 200_000_000_000),
            worker.insecure_clone(),
        ),
    ];
    let after: Vec<(Vec<Instruction>, Keypair)> = vec![
        (
            redeem_fulfill(&worker.pubkey(), &user.pubkey(), &USDC, id, 300_000_000_000),
            worker.insecure_clone(),
        ),
        (
            swap_sell(&user.pubkey(), 600_000_000_000, 0),
            user.insecure_clone(),
        ),
        (
            swap_buy(&user.pubkey(), 100_000_000_000, 0),
            user.insecure_clone(),
        ),
        (
            buy_direct(&user.pubkey(), &USDC, 1_000_000_000),
            user.insecure_clone(),
        ),
        (settle(&worker.pubkey()), worker.insecure_clone()),
        (refresh(&worker.pubkey()), worker.insecure_clone()),
    ];
    for (instructions, signer) in &before {
        reference.must(instructions, &[signer]);
        upgraded.must(instructions, &[signer]);
    }
    upgraded.load_program(Binary::Current);
    // The reference fork advances the same slot the upgrade consumed.
    advance_slot(&mut reference.svm);
    for (instructions, signer) in &after {
        reference.must(instructions, &[signer]);
        upgraded.must(instructions, &[signer]);
    }
    assert_eq!(reference.accounts(&watched), upgraded.accounts(&watched));
}

#[test]
fn compute_units_stay_close_to_the_deployed_program() {
    let mut w = World::new();
    let (user, worker, boss) = (
        w.user.insecure_clone(),
        w.worker.insecure_clone(),
        w.boss.insecure_clone(),
    );
    w.pair.each(|f| {
        f.fund(
            &find_redemption_vault_authority_pda().0,
            &USDC,
            10_000_000_000_000,
        )
    });
    w.watched.push(ata(&boss.pubkey(), &ONYC));
    w.watched.push(request_address(&user.pubkey(), &USDC, "cu"));
    w.must(
        "permissionless buy USDC",
        buy_permissionless(&user.pubkey(), &USDC, 5_000_000_000_000),
        &[&user],
    );
    w.must(
        "permissionless buy USDG",
        buy_permissionless(&user.pubkey(), &USDG, 1_000_000_000),
        &[&user],
    );
    w.must(
        "direct buy USDC",
        buy_direct(&user.pubkey(), &USDC, 1_000_000_000),
        &[&user],
    );
    w.must(
        "open_swap_buy",
        swap_buy(&user.pubkey(), 1_000_000_000, 0),
        &[&user],
    );
    w.must(
        "open_swap_sell",
        swap_sell(&user.pubkey(), 500_000_000_000, 0),
        &[&user],
    );
    w.must(
        "create redemption request",
        redeem_create(&user.pubkey(), &USDC, 100_000_000_000, "cu"),
        &[&user],
    );
    w.must(
        "fulfill redemption request",
        redeem_fulfill(
            &worker.pubkey(),
            &user.pubkey(),
            &USDC,
            "cu",
            100_000_000_000,
        ),
        &[&worker],
    );
    w.must("settle_buffer", settle(&worker.pubkey()), &[&worker]);
    w.must(
        "refresh_market_stats",
        refresh(&worker.pubkey()),
        &[&worker],
    );
    w.must("mint_to", mint_to(&boss.pubkey(), 1_000_000_000), &[&boss]);
    println!(
        "{:<32} {:>10} {:>10} {:>8}",
        "instruction", "mainnet", "current", "change"
    );
    for (what, mainnet, current) in &w.compute {
        println!(
            "{what:<32} {mainnet:>10} {current:>10} {:>+7.1}%",
            (*current as f64 / *mainnet as f64 - 1.0) * 100.0
        );
        // The new binary may cost a little more; a jump means something regressed.
        let allowed = (*mainnet as u128 * 112 / 100).max(*mainnet as u128 + 12_000);
        assert!(
            *current as u128 <= allowed,
            "{what}: {mainnet} -> {current} compute units"
        );
        assert!(*current < 400_000, "{what}: {current} compute units");
    }
}

#[test]
fn removed_and_changed_entry_points_fail_without_touching_state() {
    let mut fork = Fork::new(Binary::Current);
    let user = fork.actor(USER);
    fork.fund(&user.pubkey(), &USDC, 1_000_000_000);
    let watched = [ata(&user.pubkey(), &USDC), ata(&user.pubkey(), &ONYC)];
    let before = fork.accounts(&watched);

    // Read-only getters that integrators called on the deployed program are gone.
    for name in [
        "get_nav",
        "get_apy",
        "get_tvl",
        "get_tvl_v2",
        "get_circulating_supply",
        "get_circulating_supply_v2",
        "get_nav_adjustment",
        "take_offer_permissionless",
    ] {
        let call = Instruction {
            program_id: PROGRAM_ID,
            accounts: vec![AccountMeta::new_readonly(find_state_pda().0, false)],
            data: ix_discriminator(name).to_vec(),
        };
        let outcome = fork.send(&[call], &[&user]);
        let error = outcome.error.expect(name);
        // Anchor's InstructionFallbackNotFound.
        assert!(error.contains("Custom(101)"), "{name}: {error}");
    }

    // The old `take_offer` shares its name with the modular one. A client still
    // sending the old call (the v2 account list, old arguments) must be rejected.
    let mut old_call = buy_direct(&user.pubkey(), &USDC, 1_000_000_000).remove(0);
    let mut data = ix_discriminator("take_offer").to_vec();
    data.extend_from_slice(&1_000_000_000_u64.to_le_bytes());
    data.push(0); // no approval
    old_call.data = data;
    assert!(!fork.send(&[old_call], &[&user]).ok());

    // `mint_to` with the account list of the deployed program.
    let boss = fork.boss.insecure_clone();
    let mut old_mint = mint_to(&boss.pubkey(), 1_000_000_000).remove(0);
    old_mint.accounts.truncate(15);
    assert!(!fork.send(&[old_mint.clone()], &[&boss]).ok());
    assert_eq!(fork.accounts(&watched), before);

    // The same old `mint_to` is what mainnet accepts today, and the new list with
    // its placeholders works on both: clients can switch before the upgrade.
    let mut mainnet = Fork::new(Binary::Mainnet);
    mainnet.must(&[old_mint], &[&boss]);
    mainnet.must(&mint_to(&boss.pubkey(), 1_000_000_000), &[&boss]);
    fork.must(&mint_to(&boss.pubkey(), 1_000_000_000), &[&boss]);
}

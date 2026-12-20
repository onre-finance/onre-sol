//! ONyc's canonical Pricer follows the legacy main offer until the BUFFER switch:
//! `sync_onyc_pricer_from_main_offer` copies the vectors and `add_pricer_vector`
//! is rejected for it.
use super::admin_updates::boss_send;
use super::market_stats_refresh::refresh_ix;
use super::mint_multisig::{expect_error, send};
use super::*;

/// An ONyc fixture before the switch, with its legacy main offer (one vector at
/// price 1, started now) and the fixture's unrelated Pricer vector at price 2.
fn before_switch() -> Fixture {
    let mut f = Fixture::new(true, false);
    f.initialize_legacy_main_offer();
    f.set_onyc_per_mint_buffer_active(false);
    f
}

fn sync_ix(f: &Fixture, boss: Pubkey, main_offer: Pubkey) -> Instruction {
    ix(
        accounts::SyncOnycPricerFromMainOffer {
            pricer: price(f.mint, 0),
            main_offer,
            state: find_state_pda().0,
            boss,
        },
        instruction::SyncOnycPricerFromMainOffer {},
    )
}

fn main_offer(f: &Fixture) -> Pubkey {
    find_offer_pda(&f.asset, &f.mint).0
}

fn add_legacy_vector(f: &mut Fixture, start: u64, base_price: u64, apr: u64, duration: u64) {
    let instruction = build_add_offer_vector_ix(
        &f.boss.pubkey(),
        &f.asset,
        &f.mint,
        Some(start),
        start,
        base_price,
        apr,
        duration,
    );
    boss_send(f, instruction).unwrap();
}

/// Non-empty vectors as `(start, base_time, base_price, apr, duration)`, by start.
fn pricer_vectors(f: &Fixture) -> Vec<(u64, u64, u64, u64, u64)> {
    let pricer: Pricer = read(&f.svm, price(f.mint, 0));
    let mut vectors: Vec<_> = pricer
        .vectors
        .iter()
        .filter(|v| v.start_time != 0)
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
    vectors.sort_unstable();
    vectors
}

fn legacy_vectors(f: &Fixture) -> Vec<(u64, u64, u64, u64, u64)> {
    let mut vectors: Vec<_> = read_offer(&f.svm, &f.asset, &f.mint)
        .vectors
        .iter()
        .filter(|v| v.start_time != 0)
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
    vectors.sort_unstable();
    vectors
}

#[test]
fn sync_copies_past_and_future_vectors_and_the_nav_adjustment() {
    let mut f = before_switch();
    // A second vector that is already active when copied, and a scheduled third.
    advance_clock_by(&mut f.svm, 100);
    let second = get_clock_time(&f.svm);
    add_legacy_vector(&mut f, second, 1_100_000_000, 0, 86_400);
    add_legacy_vector(&mut f, second + 5_000, 1_200_000_000, 50_000, 3_600);
    advance_clock_by(&mut f.svm, 50);

    let instruction = sync_ix(&f, f.boss.pubkey(), main_offer(&f));
    boss_send(&mut f, instruction).unwrap();
    let copied = pricer_vectors(&f);
    assert_eq!(copied, legacy_vectors(&f));
    // Both started vectors keep their past start times; the fixture's own Pricer
    // vector (price 2) is gone.
    assert_eq!(copied.len(), 3);
    assert_eq!(copied[1], (second, second, 1_100_000_000, 0, 86_400));
    assert!(copied[0].0 < second && copied.iter().all(|v| v.2 != 2_000_000_000));

    // The Pricer reports the main offer's NAV and the step from its previous
    // vector, which a single appended vector cannot give.
    let stats = find_market_stats_pda().0;
    let payer = f.boss.pubkey();
    let instruction = refresh_ix(&f, payer, price(f.mint, 0), stats, Some(stats));
    boss_send(&mut f, instruction).unwrap();
    let report = read_market_stats(&f.svm);
    assert_eq!(report.nav, 1_100_000_000);
    assert_eq!(report.nav_adjustment, 100_000_000);

    // Copying again after a legacy change keeps the two equal.
    let instruction = build_delete_all_offer_vectors_ix(&f.boss.pubkey(), &f.asset, &f.mint);
    boss_send(&mut f, instruction).unwrap();
    let instruction = sync_ix(&f, f.boss.pubkey(), main_offer(&f));
    boss_send(&mut f, instruction).unwrap();
    assert!(pricer_vectors(&f).is_empty());
}

#[test]
fn sync_is_boss_only_and_ends_with_the_buffer_switch() {
    let mut f = before_switch();
    let stranger = Keypair::new();
    f.svm.airdrop(&stranger.pubkey(), INITIAL_LAMPORTS).unwrap();
    let instruction = sync_ix(&f, stranger.pubkey(), main_offer(&f));
    expect_error(
        send(&mut f.svm, &[instruction], &[&stranger]),
        OnreError::InvalidBoss,
    );

    f.set_onyc_per_mint_buffer_active(true);
    let before = pricer_vectors(&f);
    let instruction = sync_ix(&f, f.boss.pubkey(), main_offer(&f));
    expect_error(
        boss_send(&mut f, instruction),
        OnreError::LegacyBufferRetired,
    );
    assert_eq!(pricer_vectors(&f), before);
}

#[test]
fn sync_rejects_a_legacy_vector_beyond_pricer_limits() {
    let mut f = before_switch();
    let before = pricer_vectors(&f);
    advance_clock_by(&mut f.svm, 10);
    let now = get_clock_time(&f.svm);
    // Legacy offers accept a step longer than one day; the Pricer does not.
    add_legacy_vector(&mut f, now, 1_100_000_000, 0, 86_401);
    let instruction = sync_ix(&f, f.boss.pubkey(), main_offer(&f));
    expect_error(
        boss_send(&mut f, instruction),
        OnreError::InvalidPriceFixDuration,
    );
    assert_eq!(pricer_vectors(&f), before);
}

#[test]
fn add_pricer_vector_is_rejected_for_onyc_until_the_switch() {
    let mut f = before_switch();
    let now = get_clock_time(&f.svm);
    let vector = PricingVector {
        start_time: now + 10,
        base_time: now + 10,
        base_price: 3_000_000_000,
        apr: 0,
        price_fix_duration: 86_400,
    };
    let add = |f: &Fixture, pricer: Pubkey| {
        ix(
            accounts::AddPricerVector {
                pricer,
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
            },
            instruction::AddPricerVector { vector },
        )
    };
    let instruction = add(&f, price(f.mint, 0));
    expect_error(
        boss_send(&mut f, instruction),
        OnreError::OnycPricerFollowsMainOffer,
    );

    // Other ONyc Pricers are independent of the main offer.
    let other = price(f.mint, 1);
    let instruction = ix(
        accounts::CreatePricer {
            managed_token: managed(f.mint),
            pricer: other,
            state: find_state_pda().0,
            boss: f.boss.pubkey(),
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreatePricer {
            instance_id: 1,
            denomination: PricingDenomination::Usd,
        },
    );
    boss_send(&mut f, instruction).unwrap();
    let instruction = add(&f, other);
    boss_send(&mut f, instruction).unwrap();

    // After the switch the canonical Pricer takes vectors directly.
    f.set_onyc_per_mint_buffer_active(true);
    let instruction = add(&f, price(f.mint, 0));
    boss_send(&mut f, instruction).unwrap();
}

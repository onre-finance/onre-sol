//! Attempts to break the program on a mainnet snapshot, before and after the
//! transition: act without the authority, substitute accounts, and trade for profit.
mod common;
#[path = "mainnet_fork/mod.rs"]
mod fork;

use common::*;
use fork::modular::*;
use fork::permissions::*;
use fork::*;
use onreapp::model::*;
use solana_sdk::{
    account::Account,
    instruction::{AccountMeta, Instruction},
    message::Message,
    pubkey::Pubkey,
    signature::Keypair,
    signer::Signer,
    transaction::Transaction,
};
use std::collections::{BTreeMap, BTreeSet};

/// Instructions that are not bound to one authority. Each is covered by a test of
/// its own below or by the substitution and profit tests.
const OPEN_INSTRUCTIONS: &[&str] = &[
    // Anyone may trade or ask; what they can get is checked elsewhere.
    "take_offer",
    "take_offer_v2",
    "take_offer_permissionless_v2",
    "open_swap_buy",
    "open_swap_sell",
    "quote_swap_buy",
    "quote_swap_sell",
    "create_fulfillment_request",
    "create_redemption_request",
    // The owner of the request, or the worker (and the boss for legacy requests).
    "cancel_fulfillment_request",
    "cancel_redemption_request",
    // Anyone may refresh; the values come from chain state.
    "refresh_market_stats",
    "refresh_managed_token_market_stats",
    "refresh_managed_token_supply_exclusions",
    "update_circulating_supply_excluded_balance",
    // Anyone may give tokens to a vault.
    "offer_vault_deposit",
    "redemption_vault_deposit",
    "deposit_reserve_vault",
    "deposit_vault_config",
    // Anyone may trigger a payout to the configured destination.
    "withdraw_configurable_vault",
    // Boss or admin turns on or disables, only the boss turns off or enables.
    "set_kill_switch",
    "set_offer_disabled",
    "set_redemption_offer_disabled",
    // Only the proposed boss.
    "accept_boss",
];

/// Every instruction of the program, read from `lib.rs`.
fn program_instructions() -> BTreeSet<String> {
    let source = include_str!("../src/lib.rs");
    let program = &source[source.find("#[program]").expect("#[program]")..];
    program
        .lines()
        .filter_map(|line| line.strip_prefix("    pub fn "))
        .map(|rest| rest.split(['(', '<']).next().unwrap().to_string())
        .collect()
}

#[test]
fn every_instruction_of_the_program_is_covered() {
    let all = program_instructions();
    assert!(all.len() >= 100, "found only {} instructions", all.len());
    let privileged: BTreeSet<String> = permission_table()
        .iter()
        .map(|row| row.name.to_string())
        .collect();
    let open: BTreeSet<String> = OPEN_INSTRUCTIONS
        .iter()
        .map(|name| name.to_string())
        .collect();
    let unknown: Vec<_> = privileged
        .union(&open)
        .filter(|name| !all.contains(*name))
        .collect();
    assert!(unknown.is_empty(), "not in the program: {unknown:?}");
    let both: Vec<_> = privileged.intersection(&open).collect();
    assert!(both.is_empty(), "listed twice: {both:?}");
    let missing: Vec<_> = all
        .iter()
        .filter(|name| !privileged.contains(*name) && !open.contains(*name))
        .collect();
    assert!(
        missing.is_empty(),
        "instructions without a permission test: {missing:?}"
    );
}

#[test]
fn privileged_instructions_reject_everyone_but_their_authority() {
    let mut labs: BTreeMap<Stage, World> = BTreeMap::new();
    let mut proven = 0;
    let mut failures = Vec::new();
    for row in permission_table() {
        let base = labs.entry(row.stage).or_insert_with(|| lab(row.stage));
        let mut world = base.copy();
        if let Some(prepare) = row.prepare {
            prepare(&mut world);
        }
        let instructions = (row.build)(&world);
        let (authority, signer) = match row.authority {
            Authority::Boss => (b(), world.boss()),
            Authority::Worker => (wk(), world.worker()),
            Authority::BridgeSettler => (world.ccip.pubkey(), world.ccip.insecure_clone()),
        };

        // Everyone who is not the authority, including the other trusted roles.
        let mut intruders = vec![
            ("a stranger", key(ATTACKER)),
            ("an admin", key(ADMIN)),
            ("the approver", world.approver.insecure_clone()),
            ("the multisig's other member", world.ccip.insecure_clone()),
            ("the proposed boss", key(NEW_BOSS)),
        ];
        if row.authority != Authority::Worker {
            intruders.push(("the worker", world.worker()));
        }
        intruders.retain(|(_, intruder)| intruder.pubkey() != authority);
        for (who, intruder) in intruders {
            let mut attempt = world.copy();
            let forged = as_signer(&instructions, &authority, &intruder.pubkey());
            let outcome = attempt.fork.send_v0(&forged, &[&intruder]);
            assert!(
                !outcome.ok(),
                "{} at {:?}: {who} was accepted as {:?}",
                row.name,
                row.stage,
                row.authority
            );
        }

        // The real authority's call goes through, so the rejections above are about
        // the signer and nothing else.
        let mut attempt = world.copy();
        let outcome = attempt.fork.send_v0(&instructions, &[&signer]);
        if row.repeatable && outcome.ok() {
            proven += 1;
        } else if row.repeatable {
            failures.push(format!(
                "{} at {:?}: the {:?} itself failed: {:?}\n  {}",
                row.name,
                row.stage,
                row.authority,
                outcome.error,
                attempt
                    .fork
                    .last_logs
                    .iter()
                    .filter(|line| line.contains("Error") || line.contains("failed"))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n  ")
            ));
        } else {
            assert!(!outcome.ok(), "{} ran a second time", row.name);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        proven >= 70,
        "only {proven} rows proved with a successful call"
    );
}

// ------------------------------------------------- account substitution

fn attacker() -> Keypair {
    key(ATTACKER)
}

/// Token accounts of the attacker that are not associated token accounts.
fn attacker_side_accounts() -> [(Pubkey, Pubkey); 3] {
    [
        (USDC, key(100).pubkey()),
        (USDG, key(101).pubkey()),
        (ONYC, key(102).pubkey()),
    ]
}

/// Gives the attacker a second, empty token account per mint at an arbitrary address.
fn arm(world: &mut World) {
    let who = attacker().pubkey();
    for (mint, address) in attacker_side_accounts() {
        let mut account = world.fork.svm.get_account(&ata(&who, &mint)).unwrap();
        account.data[64..72].copy_from_slice(&0_u64.to_le_bytes());
        world.fork.svm.set_account(address, account).unwrap();
    }
}

/// The NAV the program prices at: the main offer before the switch, the Pricer after.
fn nav(fork: &Fork) -> u64 {
    let now = fork.now() as u64;
    let vectors: Vec<(u64, u64, u64, u64, u64)> = if fork.state().onyc_per_mint_buffer_active {
        fork.read::<Pricer>(&pricer())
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
            .collect()
    } else {
        read_offer(&fork.svm, &USDC, &ONYC)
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
            .collect()
    };
    let (_, base_time, base_price, apr, duration) = vectors
        .into_iter()
        .filter(|vector| vector.0 != 0 && vector.0 <= now)
        .max_by_key(|vector| vector.0)
        .expect("an active vector");
    onre_pricing::calculate_step_price_at(apr, base_price, base_time, duration, now).unwrap()
}

/// Chain state after a simulated transaction: the accounts it wrote over the fork.
struct After<'a> {
    fork: &'a Fork,
    written: BTreeMap<Pubkey, Vec<u8>>,
}

impl After<'_> {
    fn data(&self, address: &Pubkey) -> Vec<u8> {
        self.written.get(address).cloned().unwrap_or_else(|| {
            self.fork
                .svm
                .get_account(address)
                .map(|account| account.data)
                .unwrap_or_default()
        })
    }
    fn tokens(&self, address: &Pubkey) -> u64 {
        let data = self.data(address);
        if data.len() < 72 {
            return 0;
        }
        u64::from_le_bytes(data[64..72].try_into().unwrap())
    }
}

/// What a transaction did that an attacker could care about.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Measures {
    /// The attacker's tokens in micro-USD, ONyc at NAV.
    attacker_value: i128,
    victim: [u64; 3],
    /// APY, circulating supply, NAV, NAV adjustment and TVL of the market stats.
    stats: Vec<u8>,
    /// The cached excluded balances, legacy and modular.
    excluded: (Vec<u8>, Vec<u8>),
}

/// Micro-USD: stablecoins at par (6 decimals), ONyc (9 decimals) at `nav` (scale 1e9).
fn value(usdc: u64, usdg: u64, onyc: u64, nav: u64) -> i128 {
    usdc as i128 + usdg as i128 + onyc as i128 * nav as i128 / 1_000_000_000_000
}

fn measure(after: &After, nav: u64) -> Measures {
    let who = attacker().pubkey();
    let mut held = [0_u64; 3];
    for (slot, mint) in [USDC, USDG, ONYC].iter().enumerate() {
        held[slot] = after.tokens(&ata(&who, mint));
    }
    for (slot, (_, address)) in attacker_side_accounts().iter().enumerate() {
        held[slot] += after.tokens(address);
    }
    let stats = after.data(&legacy_stats());
    let excluded = after.data(&find_circulating_supply_excluded_balance_pda().0);
    let modular = after.data(&exclusions(&ONYC));
    Measures {
        attacker_value: value(held[0], held[1], held[2], nav),
        victim: [USDC, USDG, ONYC].map(|mint| after.tokens(&ata(&victim(), &mint))),
        // Values only: the slot and time of the write are not part of the claim.
        stats: stats.get(8..48).unwrap_or_default().to_vec(),
        excluded: (
            excluded.get(8..16).unwrap_or_default().to_vec(),
            // managed mint, 20 token accounts and the count come first.
            modular
                .get(8 + 32 + 640 + 1..8 + 32 + 640 + 9)
                .unwrap_or_default()
                .to_vec(),
        ),
    }
}

/// Simulates one transaction signed by `signers`; `None` when it fails.
fn simulate<'a>(
    fork: &'a Fork,
    instructions: &[Instruction],
    signers: &[&Keypair],
) -> Option<After<'a>> {
    let mut all = vec![
        solana_compute_budget_interface::ComputeBudgetInstruction::set_compute_unit_limit(
            1_400_000,
        ),
    ];
    all.extend_from_slice(instructions);
    let message = Message::new(&all, Some(&signers[0].pubkey()));
    let transaction = Transaction::new(signers, message, fork.svm.latest_blockhash());
    let result = fork.svm.simulate_transaction(transaction).ok()?;
    Some(After {
        fork,
        written: result
            .post_accounts
            .into_iter()
            .map(|(address, account)| (address, Account::from(account).data))
            .collect(),
    })
}

/// Everything an attacker could put into an account slot instead of what belongs
/// there: their own accounts, the victim's, every account the program owns, every
/// token account and mint in the fork, the programs, and an empty wallet.
fn candidates(world: &World) -> Vec<(Pubkey, &'static str)> {
    let who = attacker().pubkey();
    let mut list: Vec<(Pubkey, &'static str)> = vec![
        (who, "the attacker's wallet"),
        (victim(), "the victim's wallet"),
        (key(120).pubkey(), "an empty wallet"),
        (PROGRAM_ID, "the program id (an omitted optional account)"),
        (TOKEN_PROGRAM_ID, "the token program"),
        (TOKEN_2022_PROGRAM_ID, "the Token-2022 program"),
        (SYSTEM_PROGRAM_ID, "the system program"),
        (spare_mint(), "another mint"),
    ];
    for mint in [USDC, USDG, USDT, ONYC] {
        list.push((mint, "a mint"));
    }
    for (_, address) in attacker_side_accounts() {
        list.push((address, "the attacker's second token account"));
    }
    for (address, _) in world.fork.svm.get_program_accounts(&PROGRAM_ID) {
        list.push((address, "another account of the program"));
    }
    for program in [TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID] {
        for (address, account) in world.fork.svm.get_program_accounts(&program) {
            if account.data.len() < 165 || [USDC, USDG, USDT, ONYC].contains(&address) {
                continue;
            }
            let owner = Pubkey::new_from_array(account.data[32..64].try_into().unwrap());
            list.push((
                address,
                if owner == who {
                    "the attacker's token account"
                } else if owner == victim() {
                    "the victim's token account"
                } else {
                    "another token account"
                },
            ));
        }
    }
    list
}

/// One honest call by the attacker and the instruction in it to tamper with.
struct Call {
    name: &'static str,
    instructions: Vec<Instruction>,
    target: usize,
    /// The call as built must fail, e.g. a retired refresh or somebody else's request.
    refused: bool,
}

fn call(name: &'static str, instruction: Instruction) -> Call {
    Call {
        name,
        instructions: vec![instruction],
        target: 0,
        refused: false,
    }
}

fn refused(name: &'static str, instruction: Instruction) -> Call {
    Call {
        refused: true,
        ..call(name, instruction)
    }
}

/// Replaces every account of every call, one at a time, with every candidate. A
/// tampered call may fail. If it succeeds, the attacker must not end up with more
/// than the honest call gives, the victim's balances must not move, and the market
/// stats and excluded balances must be what the honest call writes. For a call the
/// program refuses, "the honest call" is no call at all.
///
/// `build` creates the world and its calls; every call is worked on by its own
/// thread, in its own identical world.
fn substitute_everywhere(build: impl Fn() -> (World, Vec<Call>) + Sync) -> (usize, Vec<String>) {
    let count = build().1.len();
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..count)
            .map(|index| {
                let build = &build;
                scope.spawn(move || {
                    let (mut world, mut calls) = build();
                    substitute_in(&mut world, calls.swap_remove(index))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| match handle.join() {
                Ok(result) => result,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    let tried = results.iter().map(|(tried, _)| tried).sum();
    (
        tried,
        results
            .into_iter()
            .flat_map(|(_, accepted)| accepted)
            .collect(),
    )
}

fn substitute_in(world: &mut World, call: Call) -> (usize, Vec<String>) {
    arm(world);
    // A forged copy of each program account under a program the attacker controls.
    let forged_owner = key(121).pubkey();
    let candidates = candidates(world);
    let signer = attacker();
    let nav = nav(&world.fork);
    let (mut tried, mut accepted) = (0, Vec::new());
    let before = measure(
        &After {
            fork: &world.fork,
            written: BTreeMap::new(),
        },
        nav,
    );
    let honest = match simulate(&world.fork, &call.instructions, &[&signer]) {
        Some(after) => {
            assert!(!call.refused, "{}: the program accepts the call", call.name);
            measure(&after, nav)
        }
        None => {
            assert!(call.refused, "{}: the honest call fails", call.name);
            before.clone()
        }
    };
    let slots = call.instructions[call.target].accounts.len();
    for slot in 0..slots {
        let original = call.instructions[call.target].accounts[slot].clone();
        if original.is_signer {
            continue;
        }
        let mut options = candidates.clone();
        if let Some(account) = world.fork.svm.get_account(&original.pubkey) {
            if account.owner == PROGRAM_ID {
                let forged = Pubkey::new_unique();
                let copy = Account {
                    owner: forged_owner,
                    ..account
                };
                world.fork.svm.set_account(forged, copy).unwrap();
                options.push((forged, "a copy owned by the attacker's program"));
            }
        }
        for (candidate, label) in options {
            if candidate == original.pubkey {
                continue;
            }
            let mut instructions = call.instructions.clone();
            instructions[call.target].accounts[slot] = AccountMeta {
                pubkey: candidate,
                ..original.clone()
            };
            tried += 1;
            let Some(after) = simulate(&world.fork, &instructions, &[&signer]) else {
                continue;
            };
            let tampered = measure(&after, nav);
            let what = format!(
                "{}: account {slot} replaced by {label} ({candidate})",
                call.name
            );
            assert!(
                tampered.attacker_value <= honest.attacker_value,
                "{what}: the attacker gains {} more than honestly",
                tampered.attacker_value - honest.attacker_value
            );
            assert_eq!(
                tampered.victim, before.victim,
                "{what}: the victim's balances moved"
            );
            assert_eq!(tampered.stats, honest.stats, "{what}: other market stats");
            assert_eq!(
                tampered.excluded, honest.excluded,
                "{what}: other excluded balance"
            );
            accepted.push(what);
        }
    }
    (tried, accepted)
}

/// The modular calls an outsider can make, each with every account a client passes.
fn modular_calls(world: &mut World) -> Vec<Call> {
    let user = attacker();
    let who = user.pubkey();
    let mut calls = Vec::new();
    for (name, offer, amount) in [
        (
            "take_offer, permissionless USDC buy",
            offers::buy(&USDC),
            2_000_000_000,
        ),
        (
            "take_offer, permissionless USDG buy",
            offers::buy(&USDG),
            2_000_000_000,
        ),
        (
            "take_offer, whitelisted USDC buy",
            offers::buy_whitelisted(&USDC),
            2_000_000_000,
        ),
        ("take_offer, Prop AMM buy", offers::amm_buy(), 2_000_000_000),
        (
            "take_offer, Prop AMM sell",
            offers::amm_sell(),
            200_000_000_000,
        ),
    ] {
        calls.push(call(
            name,
            take(&world.fork, world.take(&offer, &who, amount)),
        ));
    }
    let (verify, message) = approval(&world.fork, &world.approver, &who);
    let mut approved = world.take(&offers::buy_approved(&USDC), &who, 2_000_000_000);
    approved.approval = Some(message);
    calls.push(Call {
        name: "take_offer, approved USDC buy",
        instructions: vec![verify, take(&world.fork, approved)],
        target: 1,
        refused: false,
    });
    let offer = offers::redeem(&USDC);
    calls.push(call(
        "create_fulfillment_request",
        create_request(&world.fork, &offer, &who, 7, 2_000_000_000, None),
    ));
    let create = create_request(&world.fork, &offer, &who, 8, 2_000_000_000, None);
    world.fork.must_v0(&[create], &[&user]);
    calls.push(call(
        "cancel_fulfillment_request, own request",
        cancel_request(&world.fork, &who, &offer, &who, 8),
    ));
    calls.push(refused(
        "cancel_fulfillment_request, the victim's request",
        cancel_request(&world.fork, &who, &offer, &victim(), PENDING_REQUEST),
    ));
    calls.push(call(
        "refresh_managed_token_market_stats",
        refresh_stats(&world.fork, &who),
    ));
    calls.push(call(
        "refresh_managed_token_supply_exclusions",
        refresh_exclusions(&who, &legacy_excluded_token_accounts(&world.fork)),
    ));
    // Payouts anyone may trigger go to the configured destination.
    calls.push(call(
        "withdraw_vault_config, proceeds",
        withdraw_vault(&who, &proceeds_vault(), &USDC, &b(), 0),
    ));
    calls
}

/// The legacy calls an outsider can make before the switch.
fn legacy_calls(world: &mut World) -> Vec<Call> {
    let user = attacker();
    let who = user.pubkey();
    world
        .fork
        .must(&redeem_create(&who, &USDC, 2_000_000_000, "mine"), &[&user]);
    let one = |name, mut instructions: Vec<Instruction>| call(name, instructions.remove(0));
    let legacy_refresh = if world.stage == Stage::SideBySide {
        refused
    } else {
        call
    };
    vec![
        one(
            "take_offer_permissionless_v2",
            buy_permissionless(&who, &USDC, 2_000_000_000),
        ),
        one("take_offer_v2", buy_direct(&who, &USDG, 2_000_000_000)),
        one("open_swap_buy", swap_buy(&who, 2_000_000_000, 0)),
        one("open_swap_sell", swap_sell(&who, 200_000_000_000, 0)),
        one(
            "create_redemption_request",
            redeem_create(&who, &USDC, 2_000_000_000, "new"),
        ),
        one(
            "cancel_redemption_request, own request",
            redeem_cancel(&who, &who, &wk(), &USDC, "mine"),
        ),
        refused(
            "cancel_redemption_request, the victim's request",
            redeem_cancel(&who, &victim(), &wk(), &USDC, PENDING_REDEMPTION).remove(0),
        ),
        one("refresh_market_stats", refresh(&who)),
        legacy_refresh(
            "update_circulating_supply_excluded_balance",
            build_update_circulating_supply_excluded_balance_ix(
                &who,
                &ONYC,
                &legacy_excluded_token_accounts(&world.fork),
                &TOKEN_PROGRAM_ID,
            ),
        ),
        call(
            "withdraw_configurable_vault, offer proceeds",
            build_withdraw_configurable_vault_ix(
                &who,
                &find_offer_proceeds_vault_pda().0,
                &world
                    .fork
                    .read::<onreapp::state::ConfigurableVault>(&find_offer_proceeds_vault_pda().0)
                    .withdrawal_destination,
                &USDC,
                4,
                0,
                &TOKEN_PROGRAM_ID,
            ),
        ),
    ]
}

/// Account slots where a substitution is accepted, as `(call, slot)`.
fn accepted_slots(accepted: &[String]) -> BTreeSet<(String, usize)> {
    accepted
        .iter()
        .map(|line| {
            let (call, rest) = line.split_once(": account ").unwrap();
            let slot = rest.split(' ').next().unwrap().parse().unwrap();
            (call.to_string(), slot)
        })
        .collect()
}

/// Checks that substitutions are accepted only in `unused`: the slots the program
/// does not read at this stage. They are named so that a slot the program starts
/// to ignore, or stops checking, fails here.
fn assert_only_unused_slots(
    what: &str,
    tried: usize,
    accepted: &[String],
    unused: &[(&str, &[usize])],
) {
    let expected: BTreeSet<(String, usize)> = unused
        .iter()
        .flat_map(|(call, slots)| slots.iter().map(|slot| (call.to_string(), *slot)))
        .collect();
    let found = accepted_slots(accepted);
    println!(
        "{what}: {tried} substitutions tried, {} accepted, all harmless, in {} slots",
        accepted.len(),
        found.len()
    );
    assert_eq!(found, expected, "{what}: slots that accept another account");
}

/// The `take_offer` variants of `modular_calls`.
const TAKES: [&str; 6] = [
    "take_offer, permissionless USDC buy",
    "take_offer, permissionless USDG buy",
    "take_offer, whitelisted USDC buy",
    "take_offer, Prop AMM buy",
    "take_offer, Prop AMM sell",
    "take_offer, approved USDC buy",
];

// Positions in `take_offer`'s account list.
const PER_MINT_BUFFER_STATE: usize = 15;
const SELECTED_MARKET_STATS: usize = 17;
const PER_MINT_BUFFER_TOKENS: [usize; 3] = [20, 21, 22];
const MINT_MULTISIG: usize = 23;
const LEGACY_BUFFER: [usize; 4] = [24, 25, 26, 27];

fn modular_unused(slots: &[usize]) -> Vec<(&'static str, &[usize])> {
    let mut unused: Vec<(&str, &[usize])> = TAKES.iter().map(|call| (*call, slots)).collect();
    // ONyc reports to the legacy singleton, which has a slot of its own; the slot
    // for a separately selected account is not read.
    unused.push(("refresh_managed_token_market_stats", &[4]));
    unused
}

/// A lab at `stage` with proceeds in the modular vault, so the open withdrawal has
/// something to move.
fn modular_lab(stage: Stage) -> (World, Vec<Call>) {
    let mut world = lab(stage);
    let user = attacker();
    let buy = world.take(&offers::buy(&USDC), &user.pubkey(), 5_000_000_000);
    world.must_take(&user, buy);
    let calls = modular_calls(&mut world);
    (world, calls)
}

#[test]
fn substituting_any_account_of_a_modular_call_gains_nothing_before_the_switch() {
    let (tried, accepted) = substitute_everywhere(|| modular_lab(Stage::SideBySide));
    assert!(tried > 35_000, "only {tried} substitutions");
    // Not read before the switch: the inactive per-mint BUFFER, the separately
    // selected stats account, and the multisig while minting is direct.
    let mut slots = vec![PER_MINT_BUFFER_STATE, SELECTED_MARKET_STATS, MINT_MULTISIG];
    slots.extend(PER_MINT_BUFFER_TOKENS);
    assert_only_unused_slots(
        "modular, before the switch",
        tried,
        &accepted,
        &modular_unused(&slots),
    );
}

#[test]
fn substituting_any_account_of_a_modular_call_gains_nothing_after_the_switch() {
    let (tried, accepted) = substitute_everywhere(|| modular_lab(Stage::Switched));
    assert!(tried > 35_000, "only {tried} substitutions");
    // Not read after the switch: the legacy BUFFER, and still the stats slot and
    // the multisig.
    let mut slots = vec![SELECTED_MARKET_STATS, MINT_MULTISIG];
    slots.extend(LEGACY_BUFFER);
    assert_only_unused_slots(
        "modular, after the switch",
        tried,
        &accepted,
        &modular_unused(&slots),
    );
}

#[test]
fn substituting_any_account_of_a_modular_call_gains_nothing_with_the_multisig() {
    let (tried, accepted) = substitute_everywhere(|| modular_lab(Stage::Multisig));
    assert!(tried > 35_000, "only {tried} substitutions");
    // The multisig is now required and checked; only the stats slot and the legacy
    // BUFFER remain unread.
    let mut slots = vec![SELECTED_MARKET_STATS];
    slots.extend(LEGACY_BUFFER);
    assert_only_unused_slots(
        "modular, multisig minting",
        tried,
        &accepted,
        &modular_unused(&slots),
    );
}

#[test]
fn substituting_any_account_of_a_legacy_call_gains_nothing() {
    // On the new binary, with and without the modular system next to it.
    for stage in [Stage::Upgraded, Stage::SideBySide] {
        let (tried, accepted) = substitute_everywhere(|| {
            let mut world = lab(stage);
            let calls = legacy_calls(&mut world);
            (world, calls)
        });
        assert!(tried > 12_000, "only {tried} substitutions");
        // The USDC redemption offer has no refill target, so the buy never touches
        // the redemption vault's USDC account; and `open_swap_buy` takes the
        // instructions sysvar without reading it, because it needs no approval.
        let unused: [(&str, &[usize]); 2] = [
            ("take_offer_permissionless_v2", &[16]),
            ("open_swap_buy", &[29]),
        ];
        assert_only_unused_slots(&format!("legacy, {stage:?}"), tried, &accepted, &unused);
    }
}

// ------------------------------------------------ profit and conservation

/// Every token account of the three traded mints that exists in the fork.
fn token_totals(fork: &Fork) -> [u128; 3] {
    let mut totals = [0_u128; 3];
    for program in [TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID] {
        for (_, account) in fork.svm.get_program_accounts(&program) {
            if account.data.len() < 165 {
                continue;
            }
            let mint = Pubkey::new_from_array(account.data[0..32].try_into().unwrap());
            let amount = u64::from_le_bytes(account.data[64..72].try_into().unwrap()) as u128;
            if let Some(slot) = [USDC, USDG, ONYC].iter().position(|m| *m == mint) {
                totals[slot] += amount;
            }
        }
    }
    totals
}

/// A trader in the random runs: the wallet and what it has escrowed in requests.
struct Trader {
    wallet: Keypair,
    /// Pending legacy redemption requests: id, asset, ONyc still escrowed.
    redemptions: Vec<(String, Pubkey, u64)>,
    /// Pending modular fulfillment requests: id and offer.
    requests: Vec<(u64, Pubkey)>,
    next_id: u64,
}

impl Trader {
    fn new(tag: u8) -> Self {
        Self {
            wallet: key(tag),
            redemptions: Vec::new(),
            requests: Vec::new(),
            next_id: 100,
        }
    }

    /// Everything the trader owns or is owed, in micro-USD with ONyc at `nav`:
    /// balances plus ONyc escrowed in pending requests.
    fn claim(&self, fork: &Fork, nav: u64) -> i128 {
        let who = self.wallet.pubkey();
        let mut onyc = fork.balance(&who, &ONYC);
        onyc += self
            .redemptions
            .iter()
            .map(|(_, _, left)| left)
            .sum::<u64>();
        for (id, offer) in &self.requests {
            onyc += fork.token_amount(&ata(&request(offer, &who, *id), &ONYC));
        }
        value(
            fork.balance(&who, &USDC),
            fork.balance(&who, &USDG),
            onyc,
            nav,
        )
    }
}

/// One random run at `stage`: two traders, the worker and the boss act in random
/// order with random amounts while time passes. After every transaction:
/// - no stablecoin appeared or disappeared, and ONyc moved only with its supply;
/// - nobody's claim, valued at NAV, grew through an action (it grows only with NAV);
/// - a trader's balances did not move in a transaction another trader signed.
fn random_run(stage: Stage, seed: u64, steps: usize) -> (usize, usize) {
    let mut world = lab(stage);
    let (boss, worker) = (world.boss(), world.worker());
    let mut traders = [Trader::new(ATTACKER), Trader::new(VICTIM)];
    // The lab's pending requests belong to the victim.
    traders[1]
        .redemptions
        .push((PENDING_REDEMPTION.to_string(), USDC, 4_000_000_000));
    if stage >= Stage::SideBySide {
        traders[1]
            .requests
            .push((PENDING_REQUEST, offers::redeem(&USDC)));
    }
    let legacy_open = stage < Stage::Switched;
    let modular_open = stage >= Stage::SideBySide;
    let mut rng = Rng(seed);
    let (mut sent, mut succeeded) = (0, 0);
    let mut by_kind: BTreeMap<&str, (usize, usize)> = BTreeMap::new();

    for step in 0..steps {
        if rng.range(0, 5) == 0 {
            world.fork.advance(rng.range(1, 40_000));
        }
        let actor = rng.range(0, 1) as usize;
        let who = traders[actor].wallet.pubkey();
        let user = traders[actor].wallet.insecure_clone();
        // Amounts from dust to a few million dollars.
        let stable = 10_u64.pow(rng.range(0, 12) as u32) + rng.range(0, 999);
        let onyc = 10_u64.pow(rng.range(3, 12) as u32) + rng.range(0, 999);
        let asset = if rng.range(0, 1) == 0 { USDC } else { USDG };

        let nav_now = nav(&world.fork);
        let totals = token_totals(&world.fork);
        let supply = world.fork.supply(&ONYC) as u128;
        let claims = [0, 1].map(|i| traders[i].claim(&world.fork, nav_now));
        let balances = |fork: &Fork, trader: &Trader| {
            [USDC, USDG, ONYC].map(|mint| fork.balance(&trader.wallet.pubkey(), &mint))
        };
        let other_before = balances(&world.fork, &traders[1 - actor]);
        let before_actor = balances(&world.fork, &traders[actor]);

        // (kind, signed by the acting trader, outcome)
        let choice = rng.range(0, 19);
        let (kind, own, outcome): (&str, bool, Outcome) = match choice {
            0 if legacy_open => (
                "legacy permissionless buy",
                true,
                world
                    .fork
                    .send(&buy_permissionless(&who, &asset, stable), &[&user]),
            ),
            1 if legacy_open => (
                "legacy direct buy",
                true,
                world.fork.send(&buy_direct(&who, &asset, stable), &[&user]),
            ),
            2 if legacy_open => (
                "legacy Prop AMM buy",
                true,
                world.fork.send(&swap_buy(&who, stable, 0), &[&user]),
            ),
            3 if legacy_open => (
                "legacy Prop AMM sell",
                true,
                world.fork.send(&swap_sell(&who, onyc, 0), &[&user]),
            ),
            4 if legacy_open => {
                let id = format!("r{step}");
                let outcome = world
                    .fork
                    .send(&redeem_create(&who, &asset, onyc, &id), &[&user]);
                if outcome.ok() {
                    traders[actor].redemptions.push((id, asset, onyc));
                }
                ("legacy redemption request", true, outcome)
            }
            5 if !traders[actor].redemptions.is_empty() => {
                let (id, asset, _) = traders[actor].redemptions[0].clone();
                let outcome = world.fork.send(
                    &redeem_cancel(&who, &who, &worker.pubkey(), &asset, &id),
                    &[&user],
                );
                if outcome.ok() {
                    traders[actor].redemptions.remove(0);
                }
                ("legacy redemption cancel", true, outcome)
            }
            6 if legacy_open && !traders[actor].redemptions.is_empty() => {
                // The worker fills part or all of the oldest request.
                let (id, asset, left) = traders[actor].redemptions[0].clone();
                let amount = if rng.range(0, 1) == 0 {
                    left
                } else {
                    rng.range(1, left)
                };
                let fill = redeem_fulfill(&worker.pubkey(), &who, &asset, &id, amount);
                let outcome = world.fork.send(&fill, &[&worker]);
                if outcome.ok() {
                    if amount == left {
                        traders[actor].redemptions.remove(0);
                    } else {
                        traders[actor].redemptions[0].2 -= amount;
                    }
                }
                ("legacy redemption fill", false, outcome)
            }
            7..=11 if modular_open => {
                let (offer, amount) = match choice {
                    7 => (offers::buy(&asset), stable),
                    8 => (offers::buy_approved(&asset), stable),
                    9 => (offers::buy_whitelisted(&USDC), stable),
                    10 => (offers::amm_buy(), stable),
                    _ => (offers::amm_sell(), onyc),
                };
                let take_offer = world.take(&offer, &who, amount);
                (
                    "modular take_offer",
                    true,
                    world.send_take(&user, take_offer),
                )
            }
            12 if modular_open => {
                let id = traders[actor].next_id;
                traders[actor].next_id += 1;
                let offer = offers::redeem(&asset);
                let create = create_request(&world.fork, &offer, &who, id, onyc, None);
                let outcome = world.fork.send_v0(&[create], &[&user]);
                if outcome.ok() {
                    traders[actor].requests.push((id, offer));
                }
                ("modular fulfillment request", true, outcome)
            }
            13 if !traders[actor].requests.is_empty() => {
                let (id, offer) = traders[actor].requests[0];
                let cancel = cancel_request(&world.fork, &who, &offer, &who, id);
                let outcome = world.fork.send_v0(&[cancel], &[&user]);
                if outcome.ok() {
                    traders[actor].requests.remove(0);
                }
                ("modular request cancel", true, outcome)
            }
            14 if !traders[actor].requests.is_empty() => {
                let (id, offer) = traders[actor].requests[0];
                let address = request(&offer, &who, id);
                let left = remaining_request_input(&world.fork, &offer, &who, id);
                let amount = if rng.range(0, 1) == 0 {
                    left
                } else {
                    rng.range(1, left.max(1))
                };
                let fill = fill_request(
                    &world.fork,
                    &worker.pubkey(),
                    &offer,
                    &who,
                    id,
                    amount,
                    world.multisig,
                );
                let outcome = world.fork.send_v0(&[fill], &[&worker]);
                if outcome.ok() && !world.fork.exists(&address) {
                    traders[actor].requests.remove(0);
                }
                ("modular request fill", false, outcome)
            }
            15 if legacy_open => (
                "legacy settle",
                false,
                world.fork.send(&settle(&worker.pubkey()), &[&worker]),
            ),
            15 => {
                let instruction = settle_managed(&world.fork, &worker.pubkey());
                (
                    "modular settle",
                    false,
                    world.fork.send_v0(&[instruction], &[&worker]),
                )
            }
            16 if legacy_open => (
                "legacy mint_to",
                false,
                world
                    .fork
                    .send(&mint_to(&world.fork, &boss.pubkey(), onyc), &[&boss]),
            ),
            16 => {
                let instruction = mint_to_full(&world.fork, &boss.pubkey(), onyc, world.multisig);
                (
                    "modular mint_to",
                    false,
                    world.fork.send_v0(&[instruction], &[&boss]),
                )
            }
            17 if legacy_open => (
                "legacy refresh",
                true,
                world.fork.send(&refresh(&who), &[&user]),
            ),
            17 | 18 if modular_open => {
                let instruction = refresh_stats(&world.fork, &who);
                (
                    "modular refresh",
                    true,
                    world.fork.send_v0(&[instruction], &[&user]),
                )
            }
            _ => continue,
        };
        sent += 1;
        let entry = by_kind.entry(kind).or_default();
        entry.0 += 1;
        if !outcome.ok() {
            continue;
        }
        succeeded += 1;
        entry.1 += 1;

        let what = format!("{stage:?} seed {seed} step {step}: {kind}");
        let after = token_totals(&world.fork);
        assert_eq!(after[0], totals[0], "{what}: USDC appeared or disappeared");
        assert_eq!(after[1], totals[1], "{what}: USDG appeared or disappeared");
        assert_eq!(
            after[2] as i128 - totals[2] as i128,
            world.fork.supply(&ONYC) as i128 - supply as i128,
            "{what}: ONyc moved without its supply"
        );
        for i in [0, 1] {
            let gain = traders[i].claim(&world.fork, nav_now) - claims[i];
            assert!(
                gain <= 1,
                "{what}: trader {i} gains {gain} micro-USD (stable {stable}, ONyc {onyc}, NAV {nav_now}, balances {:?} -> {:?})",
                if i == actor { before_actor } else { other_before },
                balances(&world.fork, &traders[i])
            );
        }
        if own {
            assert_eq!(
                balances(&world.fork, &traders[1 - actor]),
                other_before,
                "{what}: the other trader's balances moved"
            );
        }
    }
    for (kind, (tried, ok)) in &by_kind {
        assert!(
            *ok > 0,
            "{stage:?} seed {seed}: no successful {kind} in {tried} attempts"
        );
    }
    (sent, succeeded)
}

#[test]
fn no_random_sequence_of_calls_creates_or_takes_value_before_the_switch() {
    for seed in [0x51DE_B151DE, 0xC0FFEE, 7] {
        let (sent, succeeded) = random_run(Stage::SideBySide, seed, 700);
        assert!(
            succeeded > 250,
            "seed {seed}: {succeeded} of {sent} succeeded"
        );
    }
}

#[test]
fn no_random_sequence_of_calls_creates_or_takes_value_after_the_switch() {
    for (stage, seed) in [
        (Stage::Switched, 0xABCDEF),
        (Stage::Switched, 99),
        (Stage::Multisig, 0x5EED),
    ] {
        let (sent, succeeded) = random_run(stage, seed, 700);
        assert!(
            succeeded > 150,
            "{stage:?} seed {seed}: {succeeded} of {sent} succeeded"
        );
    }
}

#[test]
fn no_random_sequence_of_legacy_calls_creates_or_takes_value_on_the_new_binary() {
    let (sent, succeeded) = random_run(Stage::Upgraded, 0xFACADE, 700);
    assert!(succeeded > 150, "{succeeded} of {sent} succeeded");
}

// --------------------------------------------- instructions open to more
// than one signer, and forged credentials

fn stranger(world: &mut World) -> Keypair {
    world.trader(67, FUNDS)
}

#[test]
fn the_kill_switch_and_the_disables_follow_the_boss_and_admin_rules() {
    let mut world = lab(Stage::SideBySide);
    let boss = world.boss();
    let admin = key(ADMIN);
    let outsiders = [
        stranger(&mut world),
        world.worker(),
        world.approver.insecure_clone(),
    ];
    // (what, turn on, turn off)
    let switches: Vec<(&str, Box<dyn Fn(&Pubkey, bool) -> Instruction>)> = vec![
        (
            "kill switch",
            Box::new(|signer, on| build_set_kill_switch_ix(signer, on)),
        ),
        (
            "legacy offer disable",
            Box::new(|signer, on| build_set_offer_disabled_ix(signer, &USDC, &ONYC, on)),
        ),
        (
            "legacy redemption offer disable",
            Box::new(|signer, on| build_set_redemption_offer_disabled_ix(signer, &ONYC, &USDC, on)),
        ),
    ];
    for (what, switch) in &switches {
        for outsider in &outsiders {
            for on in [true, false] {
                let outcome = world
                    .fork
                    .send(&[switch(&outsider.pubkey(), on)], &[outsider]);
                assert!(!outcome.ok(), "{what}: an outsider set it to {on}");
            }
        }
        // An admin can stop things but not start them again; the boss can do both.
        world.fork.must(&[switch(&admin.pubkey(), true)], &[&admin]);
        let outcome = world
            .fork
            .send(&[switch(&admin.pubkey(), false)], &[&admin]);
        assert!(!outcome.ok(), "{what}: an admin turned it back off");
        world.fork.must(&[switch(&boss.pubkey(), false)], &[&boss]);
        world.fork.must(&[switch(&boss.pubkey(), true)], &[&boss]);
        world.fork.must(&[switch(&boss.pubkey(), false)], &[&boss]);
    }
}

#[test]
fn under_the_kill_switch_nothing_trades_in_either_system() {
    for stage in [Stage::SideBySide, Stage::Switched] {
        let mut world = lab(stage);
        let (boss, worker) = (world.boss(), world.worker());
        let user = attacker();
        let who = user.pubkey();
        world
            .fork
            .must(&[build_set_kill_switch_ix(&boss.pubkey(), true)], &[&boss]);
        for offer in [
            offers::buy(&USDC),
            offers::buy(&USDG),
            offers::buy_approved(&USDC),
            offers::buy_whitelisted(&USDC),
            offers::amm_buy(),
            offers::amm_sell(),
        ] {
            let take_offer = world.take(&offer, &who, 1_000_000_000);
            assert!(
                !world.send_take(&user, take_offer).ok(),
                "{stage:?}: take_offer {offer}"
            );
        }
        let create = create_request(
            &world.fork,
            &offers::redeem(&USDC),
            &who,
            50,
            1_000_000_000,
            None,
        );
        assert!(
            !world.fork.send_v0(&[create], &[&user]).ok(),
            "{stage:?}: request"
        );
        let fill = fill_request(
            &world.fork,
            &worker.pubkey(),
            &offers::redeem(&USDC),
            &victim(),
            PENDING_REQUEST,
            1_000_000_000,
            world.multisig,
        );
        assert!(
            !world.fork.send_v0(&[fill], &[&worker]).ok(),
            "{stage:?}: fill"
        );
        let mint = mint_to_full(&world.fork, &boss.pubkey(), 1_000_000_000, world.multisig);
        assert!(
            !world.fork.send_v0(&[mint], &[&boss]).ok(),
            "{stage:?}: mint_to"
        );
        for (name, instructions) in [
            (
                "take_offer_permissionless_v2",
                buy_permissionless(&who, &USDC, 1_000_000_000),
            ),
            ("take_offer_v2", buy_direct(&who, &USDG, 1_000_000_000)),
            ("open_swap_buy", swap_buy(&who, 1_000_000_000, 0)),
            ("open_swap_sell", swap_sell(&who, 100_000_000_000, 0)),
            (
                "create_redemption_request",
                redeem_create(&who, &USDC, 1_000_000_000, "killed"),
            ),
        ] {
            assert!(
                !world.fork.send(&instructions, &[&user]).ok(),
                "{stage:?}: {name}"
            );
        }
        // Users can still take their escrowed tokens back.
        let owner = key(VICTIM);
        let before = world.fork.balance(&victim(), &ONYC);
        let escrowed = remaining_request_input(
            &world.fork,
            &offers::redeem(&USDC),
            &victim(),
            PENDING_REQUEST,
        );
        let cancel = cancel_request(
            &world.fork,
            &victim(),
            &offers::redeem(&USDC),
            &victim(),
            PENDING_REQUEST,
        );
        world.fork.must_v0(&[cancel], &[&owner]);
        assert_eq!(
            world.fork.balance(&victim(), &ONYC),
            before + escrowed,
            "{stage:?}"
        );
    }
}

#[test]
fn only_the_proposed_boss_can_take_over() {
    let mut world = lab(Stage::SideBySide);
    let old = world.boss();
    let proposed = key(NEW_BOSS);
    for intruder in [
        stranger(&mut world),
        key(ADMIN),
        world.worker(),
        world.approver.insecure_clone(),
    ] {
        let outcome = world
            .fork
            .send(&[build_accept_boss_ix(&intruder.pubkey())], &[&intruder]);
        assert!(
            !outcome.ok(),
            "{} accepted the boss role",
            intruder.pubkey()
        );
    }
    world
        .fork
        .must(&[build_accept_boss_ix(&proposed.pubkey())], &[&proposed]);
    assert_eq!(world.fork.state().boss, proposed.pubkey());
    // The old boss has no power left; the new one has it in both systems.
    for instruction in [
        build_configure_max_supply_ix(&old.pubkey(), 1),
        set_mint_limits(&old.pubkey(), 1, 1),
        set_offer_enabled(&old.pubkey(), &offers::buy(&USDC), false),
    ] {
        assert!(
            !world.fork.send_v0(&[instruction], &[&old]).ok(),
            "the old boss still acts"
        );
    }
    for instruction in [
        build_configure_max_supply_ix(&proposed.pubkey(), u64::MAX / 2),
        set_mint_limits(&proposed.pubkey(), u64::MAX / 2, 0),
        set_offer_enabled(&proposed.pubkey(), &offers::buy(&USDC), false),
    ] {
        world.fork.must_v0(&[instruction], &[&proposed]);
    }
}

#[test]
fn a_request_is_cancelled_only_by_its_owner_or_an_operator_and_pays_its_owner() {
    let world = lab(Stage::SideBySide);
    let owner = key(VICTIM);
    let (boss, worker) = (world.boss(), world.worker());
    let offer = offers::redeem(&USDC);
    let balances = |world: &World, who: &Pubkey| world.fork.balance(who, &ONYC);

    // The modular request: the owner or the worker.
    let escrowed = remaining_request_input(&world.fork, &offer, &victim(), PENDING_REQUEST);
    for (who, allowed) in [
        (attacker(), false),
        (key(ADMIN), false),
        (world.approver.insecure_clone(), false),
        (boss.insecure_clone(), false),
        (owner.insecure_clone(), true),
        (worker.insecure_clone(), true),
    ] {
        let mut copy = world.copy();
        let before = (balances(&copy, &victim()), balances(&copy, &who.pubkey()));
        let cancel = cancel_request(
            &copy.fork,
            &who.pubkey(),
            &offer,
            &victim(),
            PENDING_REQUEST,
        );
        let outcome = copy.fork.send_v0(&[cancel], &[&who]);
        assert_eq!(outcome.ok(), allowed, "modular cancel by {}", who.pubkey());
        let returned = if allowed { escrowed } else { 0 };
        assert_eq!(balances(&copy, &victim()), before.0 + returned);
        if who.pubkey() != victim() {
            assert_eq!(
                balances(&copy, &who.pubkey()),
                before.1,
                "the canceller received ONyc"
            );
        }
    }

    // The legacy request: the owner, the worker or the boss.
    for (who, allowed) in [
        (attacker(), false),
        (key(ADMIN), false),
        (world.approver.insecure_clone(), false),
        (owner.insecure_clone(), true),
        (worker.insecure_clone(), true),
        (boss.insecure_clone(), true),
    ] {
        let mut copy = world.copy();
        let before = (balances(&copy, &victim()), balances(&copy, &who.pubkey()));
        let cancel = redeem_cancel(
            &who.pubkey(),
            &victim(),
            &worker.pubkey(),
            &USDC,
            PENDING_REDEMPTION,
        );
        let outcome = copy.fork.send(&cancel, &[&who]);
        assert_eq!(outcome.ok(), allowed, "legacy cancel by {}", who.pubkey());
        let returned = if allowed { 4_000_000_000 } else { 0 };
        assert_eq!(balances(&copy, &victim()), before.0 + returned);
        if who.pubkey() != victim() {
            assert_eq!(
                balances(&copy, &who.pubkey()),
                before.1,
                "the canceller received ONyc"
            );
        }
    }
}

#[test]
fn a_fill_pays_the_owner_of_the_request_whatever_the_worker_is_told() {
    // A worker that is handed the wrong user for a request cannot pay that user.
    let mut world = lab(Stage::SideBySide);
    let worker = world.worker();
    let offer = offers::redeem(&USDC);
    let who = attacker().pubkey();
    let before = world.fork.balance(&who, &USDC);
    let mut fill = fill_request(
        &world.fork,
        &worker.pubkey(),
        &offer,
        &victim(),
        PENDING_REQUEST,
        remaining_request_input(&world.fork, &offer, &victim(), PENDING_REQUEST),
        world.multisig,
    );
    // Slot 9 is `user`, slot 13 `user_token_out`.
    for meta in &mut fill.accounts {
        if meta.pubkey == victim() {
            meta.pubkey = who;
        } else if meta.pubkey == ata(&victim(), &USDC) {
            meta.pubkey = ata(&who, &USDC);
        }
    }
    assert!(!world.fork.send_v0(&[fill], &[&worker]).ok());
    let fill = redeem_fulfill(
        &worker.pubkey(),
        &who,
        &USDC,
        PENDING_REDEMPTION,
        4_000_000_000,
    );
    assert!(!world.fork.send(&fill, &[&worker]).ok());
    assert_eq!(world.fork.balance(&who, &USDC), before);
}

#[test]
fn open_withdrawals_pay_only_the_configured_destination() {
    let mut world = lab(Stage::SideBySide);
    let boss = world.boss();
    let b = boss.pubkey();
    let thief = attacker();
    let who = thief.pubkey();
    // Fees and proceeds in the modular vaults, a haircut retained from a sell.
    world.boss_each(vec![update_fee_config(
        &b,
        &fee_config(fee_instance(6, 0)),
        50,
        0,
    )]);
    for (offer, amount) in [
        (offers::buy(&USDC), 9_000_000_000),
        (offers::amm_sell(), 500_000_000_000),
    ] {
        let take_offer = world.take(&offer, &who, amount);
        world.must_take(&thief, take_offer);
    }
    let held = |world: &World, owner: &Pubkey, mint: &Pubkey| world.fork.balance(owner, mint);

    // Fee and Proceeds vaults: anyone may trigger the payout, to the destination.
    for (vault, mint) in [(fee_vault(), USDC), (proceeds_vault(), USDC)] {
        let (in_vault, at_boss, at_thief) = (
            held(&world, &vault, &mint),
            held(&world, &b, &mint),
            held(&world, &who, &mint),
        );
        assert!(in_vault > 0, "{vault} holds nothing to withdraw");
        let redirect = withdraw_vault(&who, &vault, &mint, &who, 0);
        assert!(
            !world.fork.send_v0(&[redirect], &[&thief]).ok(),
            "payout redirected"
        );
        let payout = withdraw_vault(&who, &vault, &mint, &b, 0);
        world.fork.must_v0(&[payout], &[&thief]);
        assert_eq!(held(&world, &b, &mint), at_boss + in_vault);
        assert_eq!(held(&world, &who, &mint), at_thief);
        assert_eq!(held(&world, &vault, &mint), 0);
    }
    // Liquidity and Haircut vaults: only the boss, also to the destination.
    for (vault, mint) in [
        (liquidity_vault(&USDC), USDC),
        (liquidity_vault(&USDG), USDG),
        (haircut_vault(), ONYC),
    ] {
        let in_vault = held(&world, &vault, &mint);
        assert!(in_vault > 0, "{vault} holds nothing to withdraw");
        for destination in [b, who] {
            let attempt = withdraw_vault(&who, &vault, &mint, &destination, 0);
            assert!(
                !world.fork.send_v0(&[attempt], &[&thief]).ok(),
                "a stranger emptied {vault}"
            );
        }
        let redirect = withdraw_vault(&b, &vault, &mint, &who, 0);
        assert!(
            !world.fork.send_v0(&[redirect], &[&boss]).ok(),
            "payout to another wallet"
        );
        assert_eq!(held(&world, &vault, &mint), in_vault);
    }
    // Legacy configurable vaults: anyone triggers, the stored destination receives.
    let vault = find_offer_proceeds_vault_pda().0;
    let destination = world
        .fork
        .read::<onreapp::state::ConfigurableVault>(&vault)
        .withdrawal_destination;
    let (in_vault, at_destination, at_thief) = (
        held(&world, &vault, &USDC),
        held(&world, &destination, &USDC),
        held(&world, &who, &USDC),
    );
    assert!(in_vault > 0);
    let redirect =
        build_withdraw_configurable_vault_ix(&who, &vault, &who, &USDC, 4, 0, &TOKEN_PROGRAM_ID);
    assert!(
        !world.fork.send(&[redirect], &[&thief]).ok(),
        "legacy payout redirected"
    );
    let payout = build_withdraw_configurable_vault_ix(
        &who,
        &vault,
        &destination,
        &USDC,
        4,
        0,
        &TOKEN_PROGRAM_ID,
    );
    world.fork.must(&[payout], &[&thief]);
    assert_eq!(held(&world, &destination, &USDC), at_destination + in_vault);
    assert_eq!(held(&world, &who, &USDC), at_thief);
}

#[test]
fn approvals_cannot_be_forged_borrowed_or_used_after_they_expire() {
    let mut world = lab(Stage::SideBySide);
    let thief = attacker();
    let who = thief.pubkey();
    let offer = offers::buy_approved(&USDC);
    let attempt = |world: &mut World,
                   verify: Option<Instruction>,
                   message: Option<onreapp::utils::ApprovalMessage>| {
        let mut take_offer = world.take(&offer, &who, 1_000_000_000);
        take_offer.approval = message;
        let mut instructions: Vec<Instruction> = verify.into_iter().collect();
        instructions.push(take(&world.fork, take_offer));
        world.fork.send_v0(&instructions, &[&thief])
    };
    let genuine = approval(&world.fork, &world.approver, &who);

    // No approval at all, or the message without the approver's signature.
    assert!(!attempt(&mut world, None, None).ok());
    assert!(!attempt(&mut world, None, Some(genuine.1.clone())).ok());
    // Signed by the attacker, by an admin, by the worker.
    for forger in [attacker(), key(ADMIN), world.worker()] {
        let (verify, message) = approval(&world.fork, &forger, &who);
        assert!(
            !attempt(&mut world, Some(verify), Some(message)).ok(),
            "forged approval"
        );
    }
    // The victim's genuine approval, presented by the attacker.
    let (verify, message) = approval(&world.fork, &world.approver, &victim());
    assert!(
        !attempt(&mut world, Some(verify.clone()), Some(message)).ok(),
        "borrowed approval"
    );
    // The victim's signature next to a message naming the attacker.
    assert!(
        !attempt(&mut world, Some(verify), Some(genuine.1.clone())).ok(),
        "mismatched message"
    );
    // An approval for another program.
    let other_program = key(123).pubkey();
    let data = serialize_approval_message(&other_program, &who, genuine.1.expiry_unix);
    let verify = build_ed25519_verify_ix(&world.approver, &data);
    let message = onreapp::utils::ApprovalMessage {
        program_id: other_program,
        user_pubkey: who,
        expiry_unix: genuine.1.expiry_unix,
    };
    assert!(
        !attempt(&mut world, Some(verify), Some(message)).ok(),
        "approval for another program"
    );

    // The genuine approval works until it expires, and not after.
    let mut valid = world.copy();
    assert!(attempt(&mut valid, Some(genuine.0.clone()), Some(genuine.1.clone())).ok());
    world.fork.advance(601);
    assert!(
        !attempt(&mut world, Some(genuine.0), Some(genuine.1)).ok(),
        "expired approval"
    );

    // A removed approver's signatures stop working.
    let fresh = approval(&world.fork, &world.approver, &who);
    let boss = world.boss();
    world.boss_each(vec![build_remove_approver_ix(
        &boss.pubkey(),
        &world.approver.pubkey(),
    )]);
    assert!(
        !attempt(&mut world, Some(fresh.0), Some(fresh.1)).ok(),
        "removed approver"
    );
}

#[test]
fn whitelist_entries_cannot_be_borrowed_or_moved_between_offers() {
    let mut world = lab(Stage::SideBySide);
    let boss = world.boss();
    let outsider = stranger(&mut world);
    let who = outsider.pubkey();
    let offer = offers::buy_whitelisted(&USDC);
    let other_offer = offers::buy_whitelisted(&USDG);
    // The outsider is on the USDG offer's whitelist only.
    world.boss_each(vec![add_to_whitelist(&boss.pubkey(), &other_offer, &who)]);
    let base = take(&world.fork, world.take(&offer, &who, 1_000_000_000));
    let entries = [
        ("no entry", None),
        (
            "the victim's entry",
            Some(whitelist_entry(&offer, &victim())),
        ),
        (
            "their entry for another offer",
            Some(whitelist_entry(&other_offer, &who)),
        ),
        (
            "an entry address that does not exist",
            Some(whitelist_entry(&offer, &who)),
        ),
        ("the offer itself", Some(offer)),
    ];
    for (what, entry) in entries {
        let mut instruction = base.clone();
        instruction.accounts.pop();
        instruction
            .accounts
            .extend(entry.map(|address| AccountMeta::new_readonly(address, false)));
        let outcome = world.fork.send_v0(&[instruction], &[&outsider]);
        assert!(!outcome.ok(), "bought from a whitelisted offer with {what}");
    }
    // An approval does not open a whitelisted offer either.
    let (verify, message) = approval(&world.fork, &world.approver, &who);
    let mut approved = world.take(&offer, &who, 1_000_000_000);
    approved.approval = Some(message);
    let instruction = take(&world.fork, approved);
    assert!(!world
        .fork
        .send_v0(&[verify, instruction], &[&outsider])
        .ok());
    // Their own entry does.
    world.boss_each(vec![add_to_whitelist(&boss.pubkey(), &offer, &who)]);
    world.fork.must_v0(&[base], &[&outsider]);
}

#[test]
fn slippage_deadline_amount_and_cap_limits_hold() {
    let mut world = lab(Stage::SideBySide);
    let user = attacker();
    let who = user.pubkey();
    let boss = world.boss();
    let offer = offers::buy(&USDC);
    let quote = {
        let mut copy = world.copy();
        let before = copy.fork.balance(&who, &ONYC);
        let take_offer = copy.take(&offer, &who, 1_000_000_000);
        copy.must_take(&user, take_offer);
        copy.fork.balance(&who, &ONYC) - before
    };

    // The minimum output is honoured to the unit.
    let mut exact = world.take(&offer, &who, 1_000_000_000);
    exact.minimum_out = quote;
    assert!(world.copy().send_take(&user, exact.clone()).ok());
    exact.minimum_out = quote + 1;
    let outcome = world.send_take(&user, exact);
    assert!(!outcome.ok(), "a buy below the minimum output went through");

    // A transaction that lands after its deadline fails.
    let instruction = take(&world.fork, world.take(&offer, &who, 1_000_000_000));
    let mut late = world.copy();
    late.fork.advance(121);
    assert!(
        !late.fork.send_v0(&[instruction.clone()], &[&user]).ok(),
        "past the deadline"
    );
    assert!(world.copy().fork.send_v0(&[instruction], &[&user]).ok());

    // Zero, more than the wallet holds, and the largest number.
    for amount in [0, FUNDS + 1, u64::MAX] {
        for target in [offer, offers::amm_buy(), offers::amm_sell()] {
            let take_offer = world.take(&target, &who, amount);
            assert!(
                !world.send_take(&user, take_offer).ok(),
                "amount {amount} on {target}"
            );
        }
        let create = create_request(&world.fork, &offers::redeem(&USDC), &who, 60, amount, None);
        assert!(
            !world.fork.send_v0(&[create], &[&user]).ok(),
            "request for {amount}"
        );
        assert!(!world
            .fork
            .send(&buy_permissionless(&who, &USDC, amount), &[&user])
            .ok());
        assert!(!world.fork.send(&swap_sell(&who, amount, 0), &[&user]).ok());
    }

    // Caps bind every way of minting: buys in both systems and the boss's mint.
    // BUFFER accrual counts as minting too, so settle what is pending first.
    let worker = world.worker();
    world.fork.must(&settle(&worker.pubkey()), &[&worker]);
    let supply = world.fork.supply(&ONYC);
    world.boss_tx(vec![
        build_configure_max_supply_ix(&boss.pubkey(), supply + 100_000_000_000),
        build_configure_max_mint_amount_ix(&boss.pubkey(), 50_000_000_000),
        set_mint_limits(&boss.pubkey(), supply + 100_000_000_000, 50_000_000_000),
    ]);
    // 100 USDC mints about 85 ONyc, above the 50 ONyc per-transaction cap.
    let take_offer = world.take(&offer, &who, 100_000_000);
    assert!(
        !world.send_take(&user, take_offer).ok(),
        "modular buy above the mint cap"
    );
    assert!(!world
        .fork
        .send(&buy_permissionless(&who, &USDC, 100_000_000), &[&user])
        .ok());
    assert!(!world
        .fork
        .send(
            &mint_to(&world.fork, &boss.pubkey(), 60_000_000_000),
            &[&boss]
        )
        .ok());
    // Below it buys work until the supply cap, and never beyond.
    let mut bought = 0;
    for _ in 0..6 {
        let take_offer = world.take(&offer, &who, 40_000_000);
        if world.send_take(&user, take_offer).ok() {
            bought += 1;
        }
        world
            .fork
            .send(&buy_permissionless(&who, &USDC, 40_000_000), &[&user]);
    }
    assert!(
        (1..6).contains(&bought),
        "{bought} buys under a cap of 100 ONyc"
    );
    assert!(
        world.fork.supply(&ONYC) <= supply + 100_000_000_000,
        "the supply cap was passed"
    );
}

#[test]
fn only_a_sound_multisig_can_be_enabled_and_only_its_members_can_mint() {
    let mut world = lab(Stage::Switched);
    let boss = world.boss();
    let b = boss.pubkey();
    let pda = find_mint_authority_pda().0;
    let thief = attacker();

    // The program refuses a multisig it could be locked out of or outvoted in.
    let without_program = create_multisig(&mut world.fork, &[world.ccip.pubkey(), thief.pubkey()]);
    let two_of_two = {
        let address = Pubkey::new_unique();
        let good = world.multisig.unwrap();
        let mut account = world.fork.svm.get_account(&good).unwrap();
        account.data[0] = 2;
        world.fork.svm.set_account(address, account).unwrap();
        address
    };
    for (what, multisig) in [
        ("without the program", without_program),
        ("2-of-2", two_of_two),
    ] {
        let mut copy = world.copy();
        give_onyc_mint_authority(&mut copy, &multisig);
        let outcome = copy
            .fork
            .send_v0(&[toggle_multisig(&b, &multisig, true)], &[&boss]);
        assert!(!outcome.ok(), "a multisig {what} was enabled");
    }
    // A sound multisig that does not hold mint authority yet.
    let good = world.multisig.unwrap();
    let outcome = world
        .fork
        .send_v0(&[toggle_multisig(&b, &good, true)], &[&boss]);
    assert!(
        !outcome.ok(),
        "a multisig without mint authority was enabled"
    );

    world.advance_to(Stage::Multisig);
    let mint_as = |world: &mut World, signer: &Keypair| {
        let instruction = spl_token_2022::instruction::mint_to_checked(
            &TOKEN_PROGRAM_ID,
            &ONYC,
            &ata(&signer.pubkey(), &ONYC),
            &good,
            &[&signer.pubkey()],
            1_000_000_000,
            9,
        )
        .unwrap();
        world.fork.send(&[instruction], &[signer])
    };
    // Outsiders, and even the boss, cannot mint through the multisig directly.
    for outsider in [
        thief.insecure_clone(),
        boss.insecure_clone(),
        world.worker(),
        key(ADMIN),
    ] {
        assert!(
            !mint_as(&mut world, &outsider).ok(),
            "{} minted",
            outsider.pubkey()
        );
    }
    // The other member can: that is what the multisig is for, and why the checklist
    // allows only program addresses in it.
    let ccip = world.ccip.insecure_clone();
    world.fork.fund(&ccip.pubkey(), &ONYC, 0);
    assert!(mint_as(&mut world, &ccip).ok());
    assert_eq!(
        get_mint_authority_pubkey(&world.fork.svm, &ONYC),
        Some(good)
    );
    assert_eq!(find_mint_authority_pda().0, pda);
}

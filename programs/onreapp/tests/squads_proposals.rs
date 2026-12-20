//! Every boss call as a Squads proposal, on a mainnet snapshot with the Squads
//! program that runs on mainnet and a copy of the production multisig.
//!
//! The Squads program and the multisig account are not committed. Fetch them, then
//! run the ignored tests:
//!
//!   scripts/mainnet-fork/fetch-squads.sh
//!   cargo test -p onreapp --test squads_proposals -- --ignored --nocapture
mod common;
#[path = "mainnet_fork/mod.rs"]
mod fork;

use common::*;
use fork::modular::*;
use fork::permissions::*;
use fork::squads::*;
use fork::*;
use onreapp::model::ManagedTokenSupplyExclusions;
use onreapp::state::{CirculatingSupplyExcludedBalance, MarketStats};
use solana_sdk::{
    instruction::{AccountMeta, Instruction},
    pubkey::Pubkey,
    signer::Signer,
};
use std::collections::BTreeMap;

const MINT_FIXED_ACCOUNTS: usize = 25;

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn the_boss_on_mainnet_is_the_vault_of_this_multisig() {
    assert_eq!(boss_vault(), MAINNET_BOSS);
    let snapshot = Fork::new(Binary::Mainnet);
    // `Fork::new` replaces the boss with a test key; the snapshot itself names the vault.
    let state = snapshot.svm.get_account(&find_state_pda().0).unwrap();
    assert!(state.data.len() > 40);
    let (threshold, time_lock, members) = production_settings();
    println!("production multisig: {threshold} of {members}, time lock {time_lock}s");
    assert!(threshold >= 2 && members >= threshold as u32);
}

fn print(name: &str, proposal: &Proposal, use_table: bool) {
    println!(
        "{:<44} {:>3} {:>5} {:>6} {:>7} {:>7} {:>6} {:>8} {:>10}  {}",
        name,
        proposal.accounts,
        proposal.message,
        proposal.create,
        proposal.create_bundled,
        proposal.execute,
        proposal.execute_with_table,
        proposal.compute_units,
        proposal.vault_paid,
        if !proposal.outcome.ok() {
            "EXECUTION FAILED"
        } else if use_table {
            "ok with lookup table"
        } else if proposal.create > PACKET {
            "PROPOSAL TOO BIG"
        } else if proposal.execute > PACKET {
            "needs a lookup table to execute"
        } else if proposal.create_bundled > PACKET {
            "create and approve separately"
        } else {
            "ok"
        }
    );
}

fn header() {
    println!(
        "{:<44} {:>3} {:>5} {:>6} {:>7} {:>7} {:>6} {:>8} {:>10}",
        "instruction", "acc", "msg", "create", "bundled", "execute", "w/ALT", "CU", "vault paid"
    );
}

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn every_boss_instruction_goes_through_a_squads_proposal() {
    let mut labs: BTreeMap<Stage, World> = BTreeMap::new();
    let mut failures = Vec::new();
    let mut seen = 0;
    header();
    for row in permission_table() {
        if row.authority != Authority::Boss || !row.repeatable {
            continue;
        }
        let base = labs.entry(row.stage).or_insert_with(|| lab(row.stage));
        let mut world = base.copy();
        build_for_boss(key(1).pubkey());
        if let Some(prepare) = row.prepare {
            prepare(&mut world);
        }
        let member = install(&mut world.fork);
        hand_over(&mut world.fork);
        build_for_boss(boss_vault());
        let instructions = (row.build)(&world);
        let proposal = propose_and_execute(&mut world.fork, &member, &instructions);
        print(&format!("{} ({:?})", row.name, row.stage), &proposal, false);
        seen += 1;
        if !proposal.outcome.ok() {
            failures.push(format!(
                "{} at {:?} failed when executed by the vault: {:?}\n  {}",
                row.name,
                row.stage,
                proposal.outcome.error,
                proposal
                    .logs
                    .iter()
                    .filter(|line| line.contains("Error") || line.contains("failed"))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n  ")
            ));
        } else if !proposal.fits() {
            failures.push(format!(
                "{} at {:?} does not fit: create {} bytes, execute {} bytes",
                row.name, row.stage, proposal.create, proposal.execute
            ));
        }
    }
    build_for_boss(key(1).pubkey());
    assert!(seen >= 65, "only {seen} boss instructions were sent");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn mint_to_uses_the_same_exclusions_on_both_sides_of_the_buffer_switch() {
    const MINT_AMOUNT: u64 = 1_000_000_000;
    let mut world = lab(Stage::SideBySide);
    let boss = world.boss().pubkey();
    let vault = boss_vault();
    let other = key(210).pubkey();
    let owners = [vault, other];
    let accounts = owners.map(|owner| ata(&owner, &ONYC));
    assert_eq!(legacy_excluded_token_accounts(&world.fork), accounts[..1]);

    world.fork.fund(&other, &ONYC, MINT_AMOUNT);
    world.boss_each(vec![
        build_set_circulating_supply_excluded_accounts_ix(&boss, &owners),
        set_exclusions(&boss, &accounts),
    ]);
    let member = install(&mut world.fork);
    hand_over(&mut world.fork);

    header();
    let submit = |fork: &mut Fork, label, instructions: &[Instruction]| {
        let [create, bundled, execute] = legacy_proposal_sizes(instructions, member.pubkey());
        println!("{label} without ALT: create {create}, bundled {bundled}, execute {execute}");
        let proposal = propose_and_execute_with(fork, &member, instructions, true);
        print(label, &proposal, true);
        assert!(
            proposal.outcome.ok(),
            "{label}: {:?}\n{}",
            proposal.outcome.error,
            proposal.logs.join("\n")
        );
    };

    for switched in [false, true] {
        let (label, reserve, instruction) = if switched {
            let switch = for_vault(&world, step_switch(&world.fork, world.multisig));
            submit(&mut world.fork, "BUFFER switch", &switch);
            assert_eq!(enabled_multisig(&world.fork), None);
            assert_eq!(selected_stats(&world.fork), legacy_stats());
            let mut instruction = mint_to_full(&world.fork, &vault, MINT_AMOUNT, None);
            // The client uses the program ID for the optional managed stats when
            // the singleton is selected. Its fixed writable stats meta is enough.
            instruction.accounts[22] = AccountMeta::new_readonly(PROGRAM_ID, false);
            ("mint_to after switch", buffer_tokens(&ONYC)[0], instruction)
        } else {
            (
                "mint_to before switch",
                legacy_buffer_tokens()[0],
                mint_to(&world.fork, &vault, MINT_AMOUNT).remove(0),
            )
        };
        assert_eq!(world.fork.state().onyc_per_mint_buffer_active, switched);
        assert_eq!(legacy_excluded_token_accounts(&world.fork), accounts);
        assert_eq!(
            world
                .fork
                .read::<ManagedTokenSupplyExclusions>(&exclusions(&ONYC))
                .active(),
            accounts
        );
        assert_eq!(
            instruction.accounts[MINT_FIXED_ACCOUNTS..],
            accounts.map(|account| AccountMeta::new_readonly(account, false))
        );

        // Make the cached total stale and accrue the active BUFFER on the mint.
        let boss_before = world.fork.balance(&vault, &ONYC);
        let reserve_before = world.fork.token_amount(&reserve);
        let other_balance = world.fork.balance(&other, &ONYC);
        world.fork.fund(&other, &ONYC, other_balance + 10_000_000);
        world.fork.advance(86_400);
        submit(&mut world.fork, label, &[instruction]);
        assert_eq!(world.fork.balance(&vault, &ONYC), boss_before + MINT_AMOUNT);
        assert!(
            world.fork.token_amount(&reserve) > reserve_before,
            "{label}"
        );

        let excluded: u64 = accounts
            .iter()
            .map(|ata| world.fork.token_amount(ata))
            .sum();
        let legacy: CirculatingSupplyExcludedBalance = world
            .fork
            .read(&find_circulating_supply_excluded_balance_pda().0);
        let per_mint: ManagedTokenSupplyExclusions = world.fork.read(&exclusions(&ONYC));
        assert_eq!(legacy_excluded_token_accounts(&world.fork), accounts);
        assert_eq!(per_mint.active(), accounts);
        assert_eq!(legacy.amount, excluded);
        assert_eq!(per_mint.excluded_amount, excluded);
        let stats = read_market_stats(&world.fork.svm);
        assert_eq!(
            stats.circulating_supply,
            world.fork.supply(&ONYC) - excluded
        );
        let now = world.fork.now();
        let executed_slot = world.fork.slot() - 1;
        for refreshed in [
            (legacy.last_updated_at, legacy.last_updated_slot),
            (per_mint.last_updated_at, per_mint.last_updated_slot),
            (stats.last_updated_at, stats.last_updated_slot),
        ] {
            assert_eq!(refreshed, (now, executed_slot), "{label}");
        }
    }
}

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn mint_to_with_twenty_exclusions_fits_and_executes_with_the_same_lookup_table() {
    const INITIAL_BALANCE: u64 = 1_000_000_000;
    const EXTRA_BALANCE: u64 = 700_000_000;
    const MINT_AMOUNT: u64 = 1_000_000_000;

    header();
    for stage in [
        Stage::Upgraded,
        Stage::SideBySide,
        Stage::Switched,
        Stage::Multisig,
    ] {
        let mut world = lab(stage);
        let boss = world.boss().pubkey();
        let owners = (210..230).map(|tag| key(tag).pubkey()).collect::<Vec<_>>();
        let accounts = owners
            .iter()
            .map(|owner| {
                world.fork.fund(owner, &ONYC, INITIAL_BALANCE);
                ata(owner, &ONYC)
            })
            .collect::<Vec<_>>();
        world.boss_each(vec![build_set_circulating_supply_excluded_accounts_ix(
            &boss, &owners,
        )]);
        if stage == Stage::Upgraded {
            world.boss_each(vec![build_update_circulating_supply_excluded_balance_ix(
                &boss,
                &ONYC,
                &accounts,
                &TOKEN_PROGRAM_ID,
            )]);
            assert!(!world.fork.exists(&exclusions(&ONYC)));
        } else {
            world.boss_each(vec![set_exclusions(&boss, &accounts)]);
        }
        if stage == Stage::Multisig {
            world.boss_each(vec![initialize_per_mint_stats(&boss)]);
            assert_eq!(selected_stats(&world.fork), per_mint_stats(&ONYC));
            assert_eq!(enabled_multisig(&world.fork), world.multisig);
        }

        // Make the cached total stale and give the mint an interval of BUFFER accrual.
        world
            .fork
            .fund(&owners[0], &ONYC, INITIAL_BALANCE + EXTRA_BALANCE);
        world.fork.advance(86_400);
        let member = install(&mut world.fork);
        hand_over(&mut world.fork);
        let vault = boss_vault();
        let boss_balance = world.fork.balance(&vault, &ONYC);
        let instructions = if stage < Stage::Switched {
            mint_to(&world.fork, &vault, MINT_AMOUNT)
        } else {
            vec![mint_to_full(
                &world.fork,
                &vault,
                MINT_AMOUNT,
                enabled_multisig(&world.fork),
            )]
        };
        let [instruction] = instructions.as_slice() else {
            panic!("expected one mint_to instruction");
        };
        let (fixed, remaining) = instruction.accounts.split_at(MINT_FIXED_ACCOUNTS);
        let expected = accounts
            .iter()
            .map(|account| AccountMeta::new_readonly(*account, false))
            .collect::<Vec<_>>();
        assert_eq!(remaining, expected);
        assert!(fixed.iter().all(|meta| !accounts.contains(&meta.pubkey)));

        let label = format!("mint_to x20 ({stage:?})");
        let [create, bundled, execute] = legacy_proposal_sizes(&instructions, member.pubkey());
        println!("{label} without ALT: create {create}, bundled {bundled}, execute {execute}");
        assert!(create > PACKET && execute > PACKET, "{label}");
        let proposal = propose_and_execute_with(&mut world.fork, &member, &instructions, true);
        print(&label, &proposal, true);
        assert!(proposal.fits_with_table(), "{label}: {proposal:?}");
        assert!(
            proposal.outcome.ok(),
            "{label}: {:?}\n{}",
            proposal.outcome.error,
            proposal.logs.join("\n")
        );
        assert_eq!(
            world.fork.balance(&vault, &ONYC),
            boss_balance + MINT_AMOUNT
        );
        let expected_excluded = INITIAL_BALANCE * accounts.len() as u64 + EXTRA_BALANCE;
        let legacy = world.fork.read::<CirculatingSupplyExcludedBalance>(
            &find_circulating_supply_excluded_balance_pda().0,
        );
        assert_eq!(legacy.amount, expected_excluded, "{label}");
        assert_eq!(legacy_excluded_token_accounts(&world.fork), accounts);
        if stage > Stage::Upgraded {
            let per_mint: ManagedTokenSupplyExclusions = world.fork.read(&exclusions(&ONYC));
            assert_eq!(per_mint.active(), accounts);
            assert_eq!(per_mint.excluded_amount, expected_excluded, "{label}");
        }
        let expected_circulating = world.fork.supply(&ONYC) - expected_excluded;
        assert_eq!(
            read_market_stats(&world.fork.svm).circulating_supply,
            expected_circulating
        );
        if stage == Stage::Multisig {
            let stats: MarketStats = world.fork.read(&per_mint_stats(&ONYC));
            assert_eq!(stats.circulating_supply, expected_circulating);
        }
    }
}

/// The instructions built for the test boss, addressed to the vault instead.
fn for_vault(world: &World, instructions: Vec<Instruction>) -> Vec<Instruction> {
    as_signer(&instructions, &world.fork.boss.pubkey(), &boss_vault())
}

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn the_checklist_transactions_go_through_squads() {
    header();
    let mut results: Vec<(&str, Proposal)> = Vec::new();
    let mut run_with = |name: &'static str,
                        stage: Stage,
                        use_table: bool,
                        build: &dyn Fn(&World) -> Vec<Instruction>| {
        let mut world = lab(stage);
        let member = install(&mut world.fork);
        hand_over(&mut world.fork);
        let instructions = for_vault(&world, build(&world));
        let proposal = propose_and_execute_with(&mut world.fork, &member, &instructions, use_table);
        print(name, &proposal, use_table);
        results.push((name, proposal));
    };
    let mut run = |name: &'static str, stage: Stage, build: &dyn Fn(&World) -> Vec<Instruction>| {
        run_with(name, stage, false, build)
    };
    let boss = key(1).pubkey();

    // Step 18: the switch, the vector deletions and the disables, as one transaction.
    let switch_and_delete = |w: &World, assets: &[Pubkey]| {
        let mut instructions = vec![switch_buffer(&boss, w.multisig)];
        for asset in assets {
            instructions.push(build_delete_all_offer_vectors_ix(&boss, asset, &ONYC));
        }
        instructions
    };
    run(
        "step 18: switch + delete + disable",
        Stage::SideBySide,
        &|w| step_switch(&w.fork, w.multisig),
    );
    // What must stay atomic is the switch and the deletion on the offers that have
    // vectors (USDC and USDG on mainnet); the disables can follow.
    run(
        "step 18: switch + delete USDC, USDG",
        Stage::SideBySide,
        &|w| switch_and_delete(w, &[USDC, USDG]),
    );
    run(
        "step 18: switch + delete USDC only",
        Stage::SideBySide,
        &|w| switch_and_delete(w, &[USDC]),
    );
    run("step 18: the disables alone", Stage::Switched, &|w| {
        step_switch(&w.fork, w.multisig)
            .into_iter()
            .filter(|instruction| instruction.accounts.len() == 3)
            .collect()
    });
    // Step 27: PDA → boss → multisig → enable.
    run("step 27: mint multisig flip", Stage::Switched, &|w| {
        multisig_flip(&boss, &w.multisig.unwrap())
    });
    // Step 15: one price on every legacy offer and the copy.
    run(
        "step 15: price on 2 offers + copy",
        Stage::SideBySide,
        &|w| {
            let start = w.fork.now() as u64 + 500;
            let vector = |asset: &Pubkey| {
                build_add_offer_vector_ix(
                    &boss,
                    asset,
                    &ONYC,
                    Some(start),
                    start,
                    1_250_000_000,
                    100_000,
                    86_400,
                )
            };
            vec![vector(&USDC), vector(&USDG), sync_pricer(&boss)]
        },
    );
    run(
        "step 15: fee on legacy + modular",
        Stage::SideBySide,
        &|_| {
            vec![
                build_update_offer_permissionless_fee_ix(&boss, &USDC, &ONYC, 35),
                update_fee_config(&boss, &fee_config(fee_instance(6, 0)), 35, 0),
            ]
        },
    );
    run(
        "step 15: caps on legacy + modular",
        Stage::SideBySide,
        &|_| {
            vec![
                build_configure_max_supply_ix(&boss, u64::MAX / 2),
                build_configure_max_mint_amount_ix(&boss, 1_000_000_000_000),
                set_mint_limits(&boss, u64::MAX / 2, 1_000_000_000_000),
            ]
        },
    );
    // Step 23: move a legacy vault's balance into the modular vault, per asset.
    run(
        "step 23: redemption vault → liquidity",
        Stage::Switched,
        &|w| {
            let held = w
                .fork
                .balance(&find_redemption_vault_authority_pda().0, &USDG);
            vec![
                build_redemption_vault_withdraw_ix(
                    &boss_vault(),
                    &USDG,
                    held,
                    &TOKEN_2022_PROGRAM_ID,
                ),
                deposit_vault(&boss_vault(), &liquidity_vault(&USDG), &USDG, held),
            ]
        },
    );

    // The same full transaction with its accounts in a lookup table.
    drop(run);
    run_with(
        "step 18, all of it, with a lookup table",
        Stage::SideBySide,
        true,
        &|w| step_switch(&w.fork, w.multisig),
    );

    let failed: Vec<_> = results
        .iter()
        .filter(|(_, proposal)| !proposal.outcome.ok())
        .map(|(name, proposal)| {
            format!(
                "{name}: {:?}\n  {}",
                proposal.outcome.error,
                proposal.logs.join("\n  ")
            )
        })
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));

    let of = |name: &str| &results.iter().find(|(n, _)| *n == name).unwrap().1;
    // The whole of step 18 does not fit a plain proposal, and neither does the
    // switch with both deletions.
    assert!(of("step 18: switch + delete + disable").create > PACKET);
    assert!(of("step 18: switch + delete USDC, USDG").create > PACKET);
    // Two ways that work: the switch with the main offer's deletion alone (the
    // other offers' vectors deleted in a transaction before it), or the whole
    // step with its accounts in a lookup table.
    assert!(of("step 18: switch + delete USDC only").fits());
    let with_table = of("step 18, all of it, with a lookup table");
    assert!(with_table.create_bundled <= PACKET && with_table.execute_with_table <= PACKET);
    // Everything else in the checklist fits as it is.
    for (name, proposal) in &results {
        if !name.starts_with("step 18") || name.ends_with("alone") {
            assert!(
                proposal.fits() && proposal.create_bundled <= PACKET,
                "{name}"
            );
        }
    }
}

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn supply_exclusions_fit_a_proposal_up_to_a_known_size() {
    // The exclusion list travels as accounts, 32 bytes each in the proposal. Find
    // how many fit one proposal, and one execution.
    header();
    let boss = key(1).pubkey();
    let mut largest = (0, 0);
    for count in [1_usize, 5, 10, 15, 18, 19, 20] {
        let mut world = lab(Stage::SideBySide);
        let member = install(&mut world.fork);
        hand_over(&mut world.fork);
        // Distinct ONyc token accounts to exclude.
        let accounts: Vec<Pubkey> = (0..count)
            .map(|index| {
                let owner = key(210 + index as u8).pubkey();
                world.fork.fund(&owner, &ONYC, 1_000_000_000);
                ata(&owner, &ONYC)
            })
            .collect();
        let instructions = for_vault(&world, vec![set_exclusions(&boss, &accounts)]);
        let proposal = propose_and_execute(&mut world.fork, &member, &instructions);
        print(
            &format!("set_managed_token_supply_exclusions x{count}"),
            &proposal,
            false,
        );
        assert!(
            proposal.outcome.ok(),
            "{count} accounts: {:?}",
            proposal.outcome.error
        );
        if proposal.create <= PACKET {
            largest.0 = count;
        }
        if proposal.execute <= PACKET {
            largest.1 = count;
        }
    }
    println!(
        "largest list in one proposal: {} accounts; executable without a lookup table: {}",
        largest.0, largest.1
    );

    // A full list fits when the proposal names its accounts through a lookup table.
    let mut world = lab(Stage::SideBySide);
    let member = install(&mut world.fork);
    hand_over(&mut world.fork);
    let accounts: Vec<Pubkey> = (0..20_u8)
        .map(|index| {
            let owner = key(210 + index).pubkey();
            world.fork.fund(&owner, &ONYC, 1_000_000_000);
            ata(&owner, &ONYC)
        })
        .collect();
    let instructions = for_vault(&world, vec![set_exclusions(&boss, &accounts)]);
    let proposal = propose_and_execute_with(&mut world.fork, &member, &instructions, true);
    print("... x20 with a lookup table", &proposal, true);
    assert!(proposal.outcome.ok(), "{:?}", proposal.outcome.error);
    assert!(proposal.create_bundled <= PACKET && proposal.execute_with_table <= PACKET);
    // Without a table the limit is what it is; this fails if the instruction changes.
    assert_eq!(largest, (18, 19));
}

#[test]
#[ignore = "needs the Squads fixtures: run scripts/mainnet-fork/fetch-squads.sh"]
fn the_vault_needs_sol_for_the_accounts_the_transition_creates() {
    // Every account the checklist creates is paid for by the boss, so by the vault.
    let mut world = World::at(Stage::Upgraded);
    let member = install(&mut world.fork);
    hand_over(&mut world.fork);
    let mut total = 0;
    let mut created = 0;
    let steps: [(&str, fn(&Fork) -> Vec<Instruction>); 6] = [
        ("3-4 register", step_register),
        ("5 pricer", step_pricer),
        ("6 exclusions", step_exclusions),
        ("7 market stats", step_stats),
        ("8 per-mint BUFFER", step_buffer),
        ("10 components and offers", step_components),
    ];
    for (name, step) in steps {
        let mut paid = 0;
        for instruction in for_vault(&world, step(&world.fork)) {
            let proposal = propose_and_execute(&mut world.fork, &member, &[instruction]);
            assert!(
                proposal.outcome.ok(),
                "step {name}: {:?}\n{}",
                proposal.outcome.error,
                proposal.logs.join("\n")
            );
            paid += proposal.vault_paid;
            created += (proposal.vault_paid > 0) as u32;
        }
        println!("step {name}: {:.4} SOL", paid as f64 / 1e9);
        total += paid;
    }
    let multisig = create_multisig(
        &mut world.fork,
        &[find_mint_authority_pda().0, world.ccip.pubkey()],
    );
    let switch = for_vault(&world, step_switch(&world.fork, Some(multisig)));
    let proposal = propose_and_execute(&mut world.fork, &member, &switch);
    assert!(
        proposal.outcome.ok(),
        "{:?}\n{}",
        proposal.outcome.error,
        proposal.logs.join("\n")
    );
    println!(
        "step 18 switch: {:.4} SOL",
        proposal.vault_paid as f64 / 1e9
    );
    total += proposal.vault_paid;
    println!(
        "the vault pays {:.4} SOL in rent for {created} account-creating calls plus the switch",
        total as f64 / 1e9
    );
    assert!(total > 0);
}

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
use solana_sdk::{instruction::Instruction, pubkey::Pubkey, signer::Signer};
use std::collections::BTreeMap;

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

fn print(name: &str, proposal: &Proposal) {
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
        print(&format!("{} ({:?})", row.name, row.stage), &proposal);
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
        print(name, &proposal);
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
    print("... x20 with a lookup table", &proposal);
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

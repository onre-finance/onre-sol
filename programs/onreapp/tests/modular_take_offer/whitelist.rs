use super::mint_multisig::expect_error;
use super::*;
use onreapp::instructions::configuration::{WhitelistEntryAddedEvent, WhitelistEntryRemovedEvent};

fn entry(offer: Pubkey, user: Pubkey) -> Pubkey {
    pda(&[b"whitelist", offer.as_ref(), user.as_ref()])
}

fn add(
    f: &mut Fixture,
    offer: Pubkey,
    user: Pubkey,
    signer: &Keypair,
) -> Result<TransactionMetadata, FailedTransactionMetadata> {
    let instruction = ix(
        accounts::AddToWhitelist {
            offer_config: offer,
            whitelist_entry: entry(offer, user),
            state: find_state_pda().0,
            boss: signer.pubkey(),
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::AddToWhitelist { user },
    );
    send_tx(&mut f.svm, &[instruction], &[signer])
}

/// `take_offer` on the selected offer, with `entry` as the remaining account.
fn take(f: &Fixture, entry: Option<Pubkey>) -> Instruction {
    let direction = read::<OfferConfig>(&f.svm, f.offer).direction;
    let mut instruction = f.take(gross(direction), 0);
    instruction
        .accounts
        .extend(entry.map(|key| AccountMeta::new_readonly(key, false)));
    instruction
}

/// Fails `NotWhitelisted` at `take_offer`, which follows the compute budget.
fn assert_denied(result: Result<TransactionMetadata, FailedTransactionMetadata>) {
    let failure = result.unwrap_err();
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(
            1,
            InstructionError::Custom(6000 + OnreError::NotWhitelisted as u32)
        ),
        "{:?}",
        failure.meta.logs
    );
}

const GROSS: u64 = 100_000_000;

/// Gross input per trade: 100 ONyc on sells, 2 USDG on buys.
fn gross(direction: OfferDirection) -> u64 {
    match direction {
        OfferDirection::AssetToManaged => 2_000_000,
        OfferDirection::ManagedToAsset => GROSS,
    }
}

/// Creates a Whitelisted offer with `source`'s Pricer, quoter, fee and custody.
fn whitelisted_copy(f: &mut Fixture, source: Pubkey, instance_id: u64) -> Pubkey {
    let config: OfferConfig = read(&f.svm, source);
    let (token_in, token_out, _, _) = f.pair(config.direction);
    let offer = offer_pda(token_in, token_out, instance_id);
    let instruction = ix(
        accounts::CreateOfferConfig {
            token_in_mint: token_in,
            token_out_mint: token_out,
            managed_token: managed(f.mint),
            asset_managed_registration: managed(f.asset),
            pricer: config.pricer,
            quoter: config.quoter,
            prop_amm_state: None,
            fee_config: config.fee_config,
            proceeds_vault: config.proceeds_vault,
            source_vault: config.source_vault(),
            destination_vault: config.destination_vault(),
            haircut_vault: config.haircut_vault(),
            offer_config: offer,
            state: find_state_pda().0,
            boss: f.boss.pubkey(),
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CreateOfferConfig {
            instance_id,
            access: OfferAccess::Whitelisted,
            execution: OfferExecution::Instant,
        },
    );
    let boss = f.boss.insecure_clone();
    send_tx(&mut f.svm, &[instruction], &[&boss]).unwrap();
    offer
}

/// A NAV offer behind approvals in `direction`, its reference execution for
/// `f.user`, and a whitelisted twin with the same Pricer, quoter, fee and custody,
/// selected as `f.offer`. Returns `(permissioned, whitelisted, reference)`.
fn whitelisted_twin(
    f: &mut Fixture,
    direction: OfferDirection,
) -> (Pubkey, Pubkey, OfferExecutedEvent) {
    // The fixture starts on a permissioned NAV buy; a sell needs its own route,
    // ONyc for the user and asset liquidity.
    if direction == OfferDirection::ManagedToAsset {
        let instruction = f.take(2_000_000, 990_000_000);
        f.send(instruction).unwrap();
        f.create_route(
            OfferDirection::ManagedToAsset,
            OfferMode::Permissioned,
            QuoterKind::Nav,
            true,
        );
        f.seed_tokens(f.asset, vault(VaultKind::Liquidity), 2_000_000);
    }
    let permissioned = f.offer;

    // Reference: the same NAV trade through today's approval-gated offer.
    let instruction = f.take(gross(direction), 0);
    let reference_event = executed_event(&f.send(instruction).unwrap());

    // A whitelisted twin of that offer: same Pricer, quoter, fee and custody.
    let offer = whitelisted_copy(f, permissioned, 9);
    f.offer = offer;
    (permissioned, offer, reference_event)
}

#[test]
fn whitelisted_offer_requires_the_users_whitelist_entry_and_charges_only_the_base_fee() {
    let mut f = Fixture::new(false, false);
    let (permissioned, offer, reference_event) =
        whitelisted_twin(&mut f, OfferDirection::ManagedToAsset);
    let boss = f.boss.insecure_clone();
    let user = f.user.pubkey();
    let own = entry(offer, user);

    // Without the whitelist entry.
    let instruction = take(&f, None);
    assert_denied(f.send_without_approval(instruction));

    // A valid KYC approval does not open a whitelisted offer.
    let mut instruction = take(&f, None);
    instruction.data = instruction::TakeOffer {
        gross_input_amount: GROSS,
        minimum_amount_out: 0,
        deadline: get_clock_time(&f.svm) + 100,
        approval_message: Some(f.approval()),
    }
    .data();
    assert_error(f.send(instruction), OnreError::NotWhitelisted);

    // The canonical address before the user is added.
    let instruction = take(&f, Some(own));
    assert_denied(f.send_without_approval(instruction));

    // Only the boss adds users.
    let stranger = f.user.insecure_clone();
    assert!(add(&mut f, offer, user, &stranger).is_err());
    assert!(f.svm.get_account(&own).is_none());

    // Another user's entry, and this user's entry for another whitelisted offer.
    let other_offer = whitelisted_copy(&mut f, permissioned, 10);
    add(&mut f, offer, boss.pubkey(), &boss).unwrap();
    add(&mut f, other_offer, user, &boss).unwrap();
    for other in [entry(offer, boss.pubkey()), entry(other_offer, user)] {
        let instruction = take(&f, Some(other));
        assert_denied(f.send_without_approval(instruction));
    }

    // Whitelisted: executes with no approval and no web2 call, at NAV less the base fee.
    let added: WhitelistEntryAddedEvent = emitted(&add(&mut f, offer, user, &boss).unwrap());
    assert_eq!(
        (
            added.boss,
            added.offer_config,
            added.user,
            added.whitelist_entry
        ),
        (boss.pubkey(), offer, user, own)
    );
    let instruction = take(&f, Some(own));
    let result = f.send_without_approval(instruction).unwrap();
    let event = executed_event(&result);
    assert_eq!(event.access, OfferAccess::Whitelisted);
    assert_eq!(event.fee_amount, GROSS / 100);
    assert_eq!(event.fee_amount, reference_event.fee_amount);
    assert_eq!(event.amount_out, reference_event.amount_out);
    assert_eq!(event.haircut_amount, 0);
    // Removed by closing the entry: the same instruction fails again.
    let instruction = ix(
        accounts::RemoveFromWhitelist {
            whitelist_entry: own,
            state: find_state_pda().0,
            boss: boss.pubkey(),
        },
        instruction::RemoveFromWhitelist {},
    );
    let removed: WhitelistEntryRemovedEvent =
        emitted(&send_tx(&mut f.svm, &[instruction], &[&boss]).unwrap());
    assert_eq!(
        (
            removed.boss,
            removed.offer_config,
            removed.user,
            removed.whitelist_entry
        ),
        (boss.pubkey(), offer, user, own)
    );
    assert!(f.svm.get_account(&own).is_none());
    let instruction = take(&f, Some(own));
    assert_denied(f.send_without_approval(instruction));

    // Existing integrations are untouched: the unchanged account list still
    // executes the approval-gated offer.
    f.offer = permissioned;
    let instruction = take(&f, None);
    let approved = f.send(instruction).unwrap();
    // Both ran with every token account already created.
    println!(
        "compute units: approval {} / whitelist {}",
        approved.compute_units_consumed, result.compute_units_consumed
    );
}

/// Stand-in for an aggregator router (Titan's is `T1TAN…`): executes an
/// instruction built off-chain by CPI, signing for its PDA `["router"]`.
const ROUTER: Pubkey = Pubkey::new_from_array([7; 32]);

#[test]
fn a_whitelisted_router_pda_buys_for_its_users_through_cpi() {
    trade_through_router(OfferDirection::AssetToManaged);
}

#[test]
fn a_whitelisted_router_pda_sells_for_its_users_through_cpi() {
    trade_through_router(OfferDirection::ManagedToAsset);
}

/// The router PDA, whitelisted on the offer, trades for an end user who only signs
/// the transaction; our program sees the PDA as `user`, with its ATAs and entry.
fn trade_through_router(direction: OfferDirection) {
    let mut f = Fixture::new(false, false);
    let (_, offer, reference) = whitelisted_twin(&mut f, direction);
    let (token_in, token_out, in_program, out_program) = f.pair(direction);
    let boss = f.boss.insecure_clone();
    f.svm
        .add_program(ROUTER, include_bytes!("../fixtures/pda_router.so"))
        .unwrap();
    let router = Pubkey::find_program_address(&[b"router"], &ROUTER).0;
    // Like Titan's `D5YqVMo…`: a data account owned by the router program, so it
    // cannot pay for account creation. Its canonical ATAs already exist.
    f.svm
        .set_account(
            router,
            Account {
                lamports: INITIAL_LAMPORTS,
                data: vec![0; 8],
                owner: ROUTER,
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();
    f.seed_tokens(token_in, router, gross(direction));
    f.seed_tokens(token_out, router, 0);

    let end_user = f.user.insecure_clone();
    let through_router = |f: &Fixture| {
        let mut inner = take(f, Some(entry(offer, router)));
        let user = f.user.pubkey();
        for (mint, program) in [(f.mint, f.token_program), (f.asset, f.asset_program)] {
            let (from, to) = (
                derive_ata(&user, &mint, &program),
                derive_ata(&router, &mint, &program),
            );
            for meta in &mut inner.accounts {
                if meta.pubkey == from {
                    meta.pubkey = to;
                }
            }
        }
        for meta in &mut inner.accounts {
            if meta.pubkey == user {
                meta.pubkey = router;
                meta.is_signer = false;
            }
        }
        let mut accounts = vec![AccountMeta::new_readonly(PROGRAM_ID, false)];
        accounts.extend(inner.accounts);
        Instruction {
            program_id: ROUTER,
            accounts,
            data: inner.data,
        }
    };

    // Before the router PDA is whitelisted, its users are denied.
    let instruction = through_router(&f);
    assert_denied(f.send_v0_signed(instruction, None, &end_user));

    add(&mut f, offer, router, &boss).unwrap();
    // `user` pays for any missing account, and a program-owned PDA cannot pay:
    // the router's output ATA must exist before it trades.
    let output_ata = derive_ata(&router, &token_out, &out_program);
    let ata = f.svm.get_account(&output_ata).unwrap();
    f.svm.set_account(output_ata, Account::default()).unwrap();
    let instruction = through_router(&f);
    let failure = f.send_v0_signed(instruction, None, &end_user).unwrap_err();
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(1, InstructionError::InvalidArgument)
    );
    assert!(failure
        .meta
        .logs
        .iter()
        .any(|log| log == &format!("Program {ATA_PROGRAM_ID} failed: invalid program argument")));
    f.svm.set_account(output_ata, ata).unwrap();

    // Whitelisted: the trade goes through at the approval-gated offer's price.
    let end_user_before = (
        f.balance(token_in, end_user.pubkey(), in_program),
        f.balance(token_out, end_user.pubkey(), out_program),
    );
    let instruction = through_router(&f);
    let event = executed_event(&f.send_v0_signed(instruction, None, &end_user).unwrap());
    assert_eq!(
        (event.user, event.access, event.direction),
        (router, OfferAccess::Whitelisted, direction)
    );
    assert_eq!(
        (event.gross_input_amount, event.fee_amount, event.amount_out),
        (gross(direction), reference.fee_amount, reference.amount_out)
    );
    assert!(event.amount_out > 0);
    // Settled directly with the router PDA's ATAs: its whole input is spent and it
    // holds exactly the output, which the router forwards itself. The end user's
    // own accounts are untouched.
    assert_eq!(f.balance(token_in, router, in_program), 0);
    assert_eq!(f.balance(token_out, router, out_program), event.amount_out);
    assert_eq!(
        (
            f.balance(token_in, end_user.pubkey(), in_program),
            f.balance(token_out, end_user.pubkey(), out_program),
        ),
        end_user_before
    );

    // The router's entry does not open the offer to anyone calling directly.
    let instruction = take(&f, Some(entry(offer, router)));
    assert_denied(f.send_without_approval(instruction));
}

#[test]
fn a_whitelisted_offer_cannot_use_worker_execution() {
    let mut f = Fixture::new(false, false);
    let config: OfferConfig = read(&f.svm, f.offer);
    let create = |f: &Fixture, instance_id: u64, execution: OfferExecution| {
        ix(
            accounts::CreateOfferConfig {
                token_in_mint: f.asset,
                token_out_mint: f.mint,
                managed_token: managed(f.mint),
                asset_managed_registration: managed(f.asset),
                pricer: config.pricer,
                quoter: config.quoter,
                prop_amm_state: None,
                fee_config: config.fee_config,
                proceeds_vault: config.proceeds_vault,
                source_vault: config.source_vault(),
                destination_vault: config.destination_vault(),
                haircut_vault: config.haircut_vault(),
                offer_config: offer_pda(f.asset, f.mint, instance_id),
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
                system_program: SYSTEM_PROGRAM_ID,
            },
            instruction::CreateOfferConfig {
                instance_id,
                access: OfferAccess::Whitelisted,
                execution,
            },
        )
    };
    let boss = f.boss.insecure_clone();
    let instruction = create(&f, 9, OfferExecution::Worker);
    expect_error(
        send_tx(&mut f.svm, &[instruction], &[&boss]),
        OnreError::UnsupportedOfferExecution,
    );
    assert!(f.svm.get_account(&offer_pda(f.asset, f.mint, 9)).is_none());
    let instruction = create(&f, 9, OfferExecution::Instant);
    send_tx(&mut f.svm, &[instruction], &[&boss]).unwrap();
}

#[test]
fn only_whitelisted_offers_have_a_whitelist() {
    let mut f = Fixture::new(false, false);
    let boss = f.boss.insecure_clone();
    let user = f.user.pubkey();
    // The fixture's offer is Permissioned: an entry on it would never be read.
    let permissioned = f.offer;
    expect_error(
        add(&mut f, permissioned, user, &boss),
        OnreError::OfferNotWhitelisted,
    );
    assert!(f.svm.get_account(&entry(permissioned, user)).is_none());

    f.create_route(
        OfferDirection::AssetToManaged,
        OfferMode::Permissionless,
        QuoterKind::Nav,
        false,
    );
    let permissionless = f.offer;
    expect_error(
        add(&mut f, permissionless, user, &boss),
        OnreError::OfferNotWhitelisted,
    );

    let (_, whitelisted, _) = whitelisted_twin(&mut f, OfferDirection::AssetToManaged);
    add(&mut f, whitelisted, user, &boss).unwrap();
}

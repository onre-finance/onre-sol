//! Escrowed fulfillment requests against Worker-execution offers.
use super::mint_multisig::{expect_error, send};
use super::*;
use onreapp::instructions::{
    FulfillmentRequestCancelledEvent, FulfillmentRequestFilledEvent, FulfillmentRequestedEvent,
};

/// A user holding 990_000_000 managed tokens (bought at NAV 2.0), a Worker sell
/// offer in `mode` paying from a Liquidity vault funded with 5 asset tokens, and a
/// configured worker.
fn worker_fixture(token_2022: bool, mode: OfferMode) -> (Fixture, Keypair) {
    let mut f = Fixture::new(false, token_2022);
    let instruction = f.take(2_000_000, 990_000_000);
    f.send(instruction).unwrap();
    f.create_route(OfferDirection::ManagedToAsset, mode, QuoterKind::Nav, true);
    f.seed_tokens(f.asset, vault(VaultKind::Liquidity), 5_000_000);
    let worker = Keypair::new();
    f.svm.airdrop(&worker.pubkey(), INITIAL_LAMPORTS).unwrap();
    let instruction = build_set_worker_ix(&f.boss.pubkey(), &worker.pubkey());
    send(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
    (f, worker)
}

fn request_pda(f: &Fixture, request_id: u64) -> Pubkey {
    pda(&[
        b"fulfillment_request",
        f.offer.as_ref(),
        f.user.pubkey().as_ref(),
        &request_id.to_le_bytes(),
    ])
}

/// The offer's input mint and its token program.
fn input(f: &Fixture) -> (Pubkey, Pubkey) {
    let (token_in, _, program, _) = f.pair(read::<OfferConfig>(&f.svm, f.offer).direction);
    (token_in, program)
}

fn escrow(f: &Fixture, request: Pubkey) -> Pubkey {
    let (mint, program) = input(f);
    derive_ata(&request, &mint, &program)
}

fn create_ix(
    f: &Fixture,
    request_id: u64,
    input_amount: u64,
    approval: Option<ApprovalMessage>,
) -> Instruction {
    let request = request_pda(f, request_id);
    let (mint, program) = input(f);
    let (_, out_mint, _, out_program) = f.pair(read::<OfferConfig>(&f.svm, f.offer).direction);
    ix(
        accounts::CreateFulfillmentRequest {
            config: f.config_accounts(),
            token_in_mint: mint,
            user_token_in: derive_ata(&f.user.pubkey(), &mint, &program),
            fulfillment_request: request,
            escrow_token_in: escrow(f, request),
            token_out_mint: out_mint,
            user_token_out: derive_ata(&f.user.pubkey(), &out_mint, &out_program),
            state: find_state_pda().0,
            instructions_sysvar: SYSVAR_INSTRUCTIONS_ID,
            user: f.user.pubkey(),
            token_in_program: program,
            token_out_program: out_program,
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
            fee_token_in: derive_ata(&vault(VaultKind::Fee), &mint, &program),
        },
        instruction::CreateFulfillmentRequest {
            request_id,
            input_amount,
            approval_message: approval,
        },
    )
}

/// Creates a request on a permissioned Worker offer, with the approval.
fn create(f: &mut Fixture, request_id: u64, input_amount: u64) -> Pubkey {
    let instruction = create_ix(f, request_id, input_amount, Some(f.approval()));
    f.send(instruction).unwrap();
    request_pda(f, request_id)
}

fn fill_ix(f: &Fixture, worker: Pubkey, request: Pubkey, input_amount: u64) -> Instruction {
    let direction = read::<OfferConfig>(&f.svm, f.offer).direction;
    let (token_in, token_out, in_program, out_program) = f.pair(direction);
    ix(
        accounts::FulfillFulfillmentRequest {
            config: f.config_accounts(),
            fulfillment_request: request,
            user: f.user.pubkey(),
            escrow_token_in: escrow(f, request),
            token_in_mint: token_in,
            token_out_mint: token_out,
            user_token_out: derive_ata(&f.user.pubkey(), &token_out, &out_program),
            proceeds_token_in: (direction == OfferDirection::AssetToManaged)
                .then(|| derive_ata(&vault(VaultKind::Proceeds), &token_in, &in_program)),
            fee_token_in: derive_ata(&vault(VaultKind::Fee), &token_in, &in_program),
            mint_authority: find_mint_authority_pda().0,
            state: find_state_pda().0,
            buffer: f.buffer_accounts(f.mint_multisig()),
            worker,
            token_in_program: in_program,
            token_out_program: out_program,
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
            custody: f.custody_accounts(),
        },
        instruction::FulfillFulfillmentRequest { input_amount },
    )
}

fn fill(
    f: &mut Fixture,
    worker: &Keypair,
    request: Pubkey,
    input_amount: u64,
) -> Result<TransactionMetadata, FailedTransactionMetadata> {
    let instruction = fill_ix(f, worker.pubkey(), request, input_amount);
    f.send_v0_signed(instruction, None, worker)
}

fn cancel_ix(f: &Fixture, signer: Pubkey, request: Pubkey) -> Instruction {
    let (mint, program) = input(f);
    ix(
        accounts::CancelFulfillmentRequest {
            fulfillment_request: request,
            offer_config: f.offer,
            user: f.user.pubkey(),
            signer,
            state: find_state_pda().0,
            token_in_mint: mint,
            escrow_token_in: escrow(f, request),
            user_token_in: derive_ata(&f.user.pubkey(), &mint, &program),
            token_in_program: program,
            associated_token_program: ATA_PROGRAM_ID,
            system_program: SYSTEM_PROGRAM_ID,
        },
        instruction::CancelFulfillmentRequest {},
    )
}

fn lamports(f: &Fixture, key: Pubkey) -> u64 {
    f.svm.get_account(&key).map_or(0, |a| a.lamports)
}

#[test]
fn worker_fills_partially_at_each_fills_price_and_a_full_fill_closes_the_request() {
    for token_2022 in [false, true] {
        let (mut f, worker) = worker_fixture(token_2022, OfferMode::Worker);
        let set_minimum_fee = |f: &mut Fixture, minimum_fee_amount| {
            let instruction = ix(
                accounts::UpdateFeeConfig {
                    fee_config: f.fee,
                    fee_vault: vault(VaultKind::Fee),
                    state: find_state_pda().0,
                    boss: f.boss.pubkey(),
                },
                instruction::UpdateFeeConfig {
                    basis_points: 100,
                    minimum_fee_amount,
                },
            );
            send(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
        };
        // The configured minimum exceeds the 1% fee on this request.
        set_minimum_fee(&mut f, 12_000_000);
        let invalid = create_ix(&f, 1, 12_000_000, Some(f.approval()));
        expect_error(f.send(invalid), OnreError::InvalidAmount);
        let instruction = create_ix(&f, 1, 900_000_000, Some(f.approval()));
        let result = f.send(instruction).unwrap();
        let request = request_pda(&f, 1);
        let created: FulfillmentRequestedEvent = emitted(&result);
        assert_eq!(
            (
                created.input_amount,
                created.fee_amount,
                created.net_input_amount
            ),
            (900_000_000, 12_000_000, 888_000_000)
        );
        assert_eq!(
            f.balance(f.mint, vault(VaultKind::Fee), f.token_program),
            12_000_000
        );
        let stored: FulfillmentRequest = read(&f.svm, request);
        assert_eq!(
            (stored.offer_config, stored.user, stored.request_id),
            (f.offer, f.user.pubkey(), 1)
        );
        assert_eq!(
            (stored.input_amount, stored.fulfilled_input_amount),
            (888_000_000, 0)
        );
        assert_eq!(
            f.balance(f.mint, f.user.pubkey(), f.token_program),
            90_000_000
        );
        assert_eq!(get_token_balance(&f.svm, &escrow(&f, request)), 888_000_000);

        // The entire fill input is burned and paid at NAV 2.0.
        let result = fill(&mut f, &worker, request, 400_000_000).unwrap();
        let executed = executed_event(&result);
        assert_eq!(executed.user, f.user.pubkey());
        assert_eq!(
            (executed.access, executed.execution),
            (OfferAccess::Permissioned, OfferExecution::Worker)
        );
        assert_eq!(
            (executed.gross_input_amount, executed.fee_amount),
            (400_000_000, 0)
        );
        let filled: FulfillmentRequestFilledEvent = emitted(&result);
        assert_eq!(
            (filled.input_amount, filled.fulfilled_input_amount),
            (400_000_000, 400_000_000)
        );
        assert_eq!((filled.amount_out, filled.price), (800_000, 2_000_000_000));
        assert!(!filled.fully_fulfilled);
        assert_eq!(
            f.balance(f.asset, f.user.pubkey(), f.asset_program),
            8_800_000
        );
        assert_eq!(get_token_balance(&f.svm, &escrow(&f, request)), 488_000_000);
        assert_eq!(get_mint_supply(&f.svm, &f.mint), 590_000_000);
        let stored: FulfillmentRequest = read(&f.svm, request);
        assert_eq!(stored.fulfilled_input_amount, 400_000_000);

        // A fee update exceeding the remaining input cannot affect this request.
        set_minimum_fee(&mut f, 500_000_000);
        // The next fill uses the price current at that time.
        let now = get_clock_time(&f.svm);
        let instruction = ix(
            accounts::AddPricerVector {
                pricer: price(f.mint, 0),
                state: find_state_pda().0,
                boss: f.boss.pubkey(),
            },
            instruction::AddPricerVector {
                vector: PricingVector {
                    start_time: now + 100,
                    base_time: now + 100,
                    base_price: 3_000_000_000,
                    apr: 0,
                    price_fix_duration: 86_400,
                },
            },
        );
        send(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
        advance_clock_by(&mut f.svm, 100);
        let rent = lamports(&f, request) + lamports(&f, escrow(&f, request));
        let user_lamports = lamports(&f, f.user.pubkey());
        let result = fill(&mut f, &worker, request, 488_000_000).unwrap();
        let filled: FulfillmentRequestFilledEvent = emitted(&result);
        assert_eq!(
            (filled.fulfilled_input_amount, filled.fee_amount),
            (888_000_000, 0)
        );
        assert_eq!(
            (filled.amount_out, filled.price),
            (1_464_000, 3_000_000_000)
        );
        assert!(filled.fully_fulfilled);
        assert_eq!(
            f.balance(f.asset, f.user.pubkey(), f.asset_program),
            10_264_000
        );
        assert_eq!(
            f.balance(f.mint, vault(VaultKind::Fee), f.token_program),
            12_000_000
        );
        assert_eq!(get_mint_supply(&f.svm, &f.mint), 102_000_000);
        // Request and escrow are closed; the user, who paid their rent, gets it back.
        assert!(f.svm.get_account(&request).is_none());
        assert!(f.svm.get_account(&escrow(&f, request)).is_none());
        assert_eq!(lamports(&f, f.user.pubkey()), user_lamports + rent);
        // The request ID is free again.
        set_minimum_fee(&mut f, 5);
        create(&mut f, 1, 1_000_000);
    }
}

#[test]
fn request_creation_rejects_an_output_transfer_fee_before_charging_input() {
    let (mut f, _) = worker_fixture(true, OfferMode::Worker);
    let fee_mint =
        create_mint_2022_with_transfer_fee(&mut f.svm, &f.boss, 6, &f.boss.pubkey(), 100, 1000);
    let mut asset = f.svm.get_account(&fee_mint).unwrap();
    let supply = get_mint_supply(&f.svm, &f.asset);
    asset.data[36..44].copy_from_slice(&supply.to_le_bytes());
    f.svm.set_account(f.asset, asset).unwrap();

    let user_before = f.balance(f.mint, f.user.pubkey(), f.token_program);
    let fee_ata = derive_ata(&vault(VaultKind::Fee), &f.mint, &f.token_program);
    let fee_ata_before = f.svm.get_account(&fee_ata);
    let request = request_pda(&f, 1);
    let instruction = create_ix(&f, 1, 100_000_000, Some(f.approval()));

    expect_error(f.send(instruction), OnreError::TransferFeeNotSupported);
    assert_eq!(
        f.balance(f.mint, f.user.pubkey(), f.token_program),
        user_before
    );
    assert_eq!(f.svm.get_account(&fee_ata), fee_ata_before);
    assert!(f.svm.get_account(&request).is_none());
    assert!(f.svm.get_account(&escrow(&f, request)).is_none());
}

#[test]
fn request_creation_rejects_a_transfer_fee_scheduled_for_a_future_epoch() {
    use spl_token_2022::extension::transfer_fee::instruction::set_transfer_fee;

    for on_input in [true, false] {
        let (mut f, _) = worker_fixture(true, OfferMode::Worker);
        let mint = if on_input { f.mint } else { f.asset };
        let fee_mint =
            create_mint_2022_with_transfer_fee(&mut f.svm, &f.boss, 6, &f.boss.pubkey(), 0, 0);
        let mut mint_account = f.svm.get_account(&mint).unwrap();
        let fee_account = f.svm.get_account(&fee_mint).unwrap();
        let mut data = fee_account.data;
        // Preserve the real mint's base metadata, including its decimals and supply.
        data[..82].copy_from_slice(&mint_account.data[..82]);
        mint_account.data = data;
        f.svm.set_account(mint, mint_account).unwrap();

        // Token-2022 schedules the new fee for a later epoch. The current fee is zero.
        let schedule = set_transfer_fee(
            &TOKEN_2022_PROGRAM_ID,
            &mint,
            &f.boss.pubkey(),
            &[],
            100,
            1_000,
        )
        .unwrap();
        send(&mut f.svm, &[schedule], &[&f.boss]).unwrap();

        let user_before = f.balance(f.mint, f.user.pubkey(), f.token_program);
        let fee_ata = derive_ata(&vault(VaultKind::Fee), &f.mint, &f.token_program);
        let fee_ata_before = f.svm.get_account(&fee_ata);
        let request = request_pda(&f, 1);
        let instruction = create_ix(&f, 1, 100_000_000, Some(f.approval()));
        expect_error(f.send(instruction), OnreError::TransferFeeNotSupported);
        assert_eq!(
            f.balance(f.mint, f.user.pubkey(), f.token_program),
            user_before
        );
        assert_eq!(f.svm.get_account(&fee_ata), fee_ata_before);
        assert!(f.svm.get_account(&request).is_none());
    }
}

#[test]
fn request_access_follows_the_offer_and_ids_are_unique_per_open_request() {
    let (mut f, _) = worker_fixture(false, OfferMode::Worker);
    let instruction = create_ix(&f, 1, 1_000_000, None);
    expect_error(
        f.send_without_approval(instruction),
        OnreError::ApprovalRequired,
    );
    create(&mut f, 1, 1_000_000);
    let instruction = create_ix(&f, 1, 1_000_000, Some(f.approval()));
    assert!(f.send(instruction).is_err());
    let instruction = create_ix(&f, 2, 0, Some(f.approval()));
    expect_error(f.send(instruction), OnreError::InvalidAmount);
    // take_offer cannot execute a Worker offer.
    let instruction = f.take(1_000_000, 0);
    expect_error(f.send(instruction), OnreError::UnsupportedOfferExecution);

    // Permissionless Worker offers take requests without, and never with, approval.
    f.create_route(
        OfferDirection::ManagedToAsset,
        OfferMode::WorkerPermissionless,
        QuoterKind::Nav,
        true,
    );
    let instruction = create_ix(&f, 1, 1_000_000, Some(f.approval()));
    expect_error(f.send(instruction), OnreError::UnexpectedApproval);
    let instruction = create_ix(&f, 1, 1_000_000, None);
    f.send_without_approval(instruction).unwrap();
    assert_eq!(
        read::<FulfillmentRequest>(&f.svm, request_pda(&f, 1)).input_amount,
        990_000
    );

    // Instant offers do not take requests.
    f.create_route(
        OfferDirection::ManagedToAsset,
        OfferMode::Permissioned,
        QuoterKind::Nav,
        true,
    );
    let instruction = create_ix(&f, 1, 1_000_000, Some(f.approval()));
    expect_error(f.send(instruction), OnreError::UnsupportedOfferExecution);
}

#[test]
fn fills_are_worker_only_and_bounded_and_the_kill_switch_stops_them_but_not_cancels() {
    let (mut f, worker) = worker_fixture(false, OfferMode::Worker);
    let request = create(&mut f, 1, 900_000_000);
    let user = f.user.insecure_clone();
    expect_error(fill(&mut f, &user, request, 1), OnreError::InvalidWorker);
    expect_error(fill(&mut f, &worker, request, 0), OnreError::InvalidAmount);
    expect_error(
        fill(&mut f, &worker, request, 891_000_001),
        OnreError::FulfillmentAmountExceedsRemaining,
    );
    fill(&mut f, &worker, request, 400_000_000).unwrap();

    let stranger = Keypair::new();
    f.svm.airdrop(&stranger.pubkey(), INITIAL_LAMPORTS).unwrap();
    let instruction = cancel_ix(&f, stranger.pubkey(), request);
    expect_error(
        send(&mut f.svm, &[instruction], &[&stranger]),
        OnreError::Unauthorized,
    );

    let instruction = build_set_kill_switch_ix(&f.boss.pubkey(), true);
    send(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
    expect_error(
        fill(&mut f, &worker, request, 1),
        OnreError::KillSwitchActivated,
    );
    let instruction = create_ix(&f, 2, 1, Some(f.approval()));
    expect_error(f.send(instruction), OnreError::KillSwitchActivated);

    // The worker cancels the unfilled remainder back to the user.
    let rent = lamports(&f, request) + lamports(&f, escrow(&f, request));
    let user_lamports = lamports(&f, f.user.pubkey());
    let instruction = cancel_ix(&f, worker.pubkey(), request);
    let result = send(&mut f.svm, &[instruction], &[&worker]).unwrap();
    let cancelled: FulfillmentRequestCancelledEvent = emitted(&result);
    assert_eq!(
        (cancelled.returned_amount, cancelled.cancelled_by),
        (491_000_000, worker.pubkey())
    );
    assert_eq!(
        f.balance(f.mint, f.user.pubkey(), f.token_program),
        581_000_000
    );
    assert!(f.svm.get_account(&request).is_none());
    assert!(f.svm.get_account(&escrow(&f, request)).is_none());
    assert_eq!(lamports(&f, f.user.pubkey()), user_lamports + rent);
}

#[test]
fn the_user_cancels_and_a_full_fill_sweeps_unsolicited_escrow_surplus_to_the_fee_vault() {
    let (mut f, worker) = worker_fixture(false, OfferMode::Worker);
    let request = create(&mut f, 1, 100_000_000);
    let user = f.user.insecure_clone();
    let instruction = cancel_ix(&f, user.pubkey(), request);
    send(&mut f.svm, &[instruction], &[&user]).unwrap();
    assert!(f.svm.get_account(&request).is_none());
    assert_eq!(
        f.balance(f.mint, f.user.pubkey(), f.token_program),
        989_000_000
    );

    // A donation to the escrow would otherwise block closing it on the final fill.
    let request = create(&mut f, 2, 100_000_000);
    f.seed_tokens(f.mint, request, 99_001_000);
    let result = fill(&mut f, &worker, request, 99_000_000).unwrap();
    let filled: FulfillmentRequestFilledEvent = emitted(&result);
    assert_eq!(filled.surplus_amount, 1_000);
    assert!(f.svm.get_account(&request).is_none());
    assert!(f.svm.get_account(&escrow(&f, request)).is_none());
    assert_eq!(
        f.balance(f.mint, vault(VaultKind::Fee), f.token_program),
        2_000_000 + 1_000
    );
}

#[test]
fn worker_recreates_a_missing_output_account_when_filling() {
    let (mut f, worker) = worker_fixture(false, OfferMode::Worker);
    let user_out = derive_ata(&f.user.pubkey(), &f.asset, &f.asset_program);

    // Creating the request creates the missing output account at the user's expense.
    f.svm.set_account(user_out, Account::default()).unwrap();
    let request = create(&mut f, 1, 100_000_000);
    assert_eq!(f.svm.get_account(&user_out).unwrap().owner, f.asset_program);

    // If the user closes it, the worker pays the rent to recreate it.
    f.svm.set_account(user_out, Account::default()).unwrap();
    let worker_lamports = lamports(&f, worker.pubkey());
    let user_lamports = lamports(&f, f.user.pubkey());
    fill(&mut f, &worker, request, 50_000_000).unwrap();
    assert_eq!(f.svm.get_account(&user_out).unwrap().owner, f.asset_program);
    assert!(worker_lamports - lamports(&f, worker.pubkey()) >= lamports(&f, user_out));
    assert_eq!(lamports(&f, f.user.pubkey()), user_lamports);
}

/// Idempotent ATA program `Create` of `owner`'s `mint` account, paid by `payer`.
fn create_ata_ix(payer: Pubkey, owner: Pubkey, mint: Pubkey, program: Pubkey) -> Instruction {
    Instruction {
        program_id: ATA_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(derive_ata(&owner, &mint, &program), false),
            AccountMeta::new_readonly(owner, false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
            AccountMeta::new_readonly(program, false),
        ],
        data: vec![1],
    }
}

#[test]
fn a_precreated_escrow_account_cannot_block_a_request_id() {
    let (mut f, worker) = worker_fixture(false, OfferMode::Worker);
    // Someone creating a request's escrow account first does not block its ID.
    let stranger = Keypair::new();
    f.svm.airdrop(&stranger.pubkey(), INITIAL_LAMPORTS).unwrap();
    let (mint, program) = input(&f);
    let instruction = create_ata_ix(stranger.pubkey(), request_pda(&f, 1), mint, program);
    send(&mut f.svm, &[instruction], &[&stranger]).unwrap();
    let request = create(&mut f, 1, 100_000_000);
    assert_eq!(get_token_balance(&f.svm, &escrow(&f, request)), 99_000_000);
    fill(&mut f, &worker, request, 99_000_000).unwrap();
    assert!(f.svm.get_account(&request).is_none());
}

/// Balances and accounting after one execution of `gross` against a fresh offer.
#[derive(Debug, PartialEq)]
struct Outcome {
    direction: OfferDirection,
    access: OfferAccess,
    accounting: [u64; 10],
    balances: [u64; 5],
}

fn execute_once(mode: OfferMode, direction: OfferDirection, kind: QuoterKind) -> Outcome {
    let mut f = Fixture::new(false, false);
    f.seed_tokens(f.mint, f.user.pubkey(), 1_000_000_000);
    f.create_route(direction, mode, kind, true);
    let offer: OfferConfig = read(&f.svm, f.offer);
    assert_eq!(
        (offer.quoter, offer.access, offer.execution),
        (
            pda(&[b"quoter", &[kind as u8], &0_u64.to_le_bytes()]),
            mode.access(),
            mode.execution()
        )
    );
    f.seed_tokens(f.asset, vault(VaultKind::Liquidity), 10_000_000);
    let gross = match direction {
        OfferDirection::AssetToManaged => 2_000_000,
        OfferDirection::ManagedToAsset => 500_000_000,
    };
    let permissioned = mode.access() == OfferAccess::Permissioned;
    let result = if mode.execution() == OfferExecution::Worker {
        let worker = Keypair::new();
        f.svm.airdrop(&worker.pubkey(), INITIAL_LAMPORTS).unwrap();
        let instruction = build_set_worker_ix(&f.boss.pubkey(), &worker.pubkey());
        send(&mut f.svm, &[instruction], &[&f.boss]).unwrap();
        let instruction = create_ix(&f, 1, gross, permissioned.then(|| f.approval()));
        if permissioned {
            f.send(instruction)
        } else {
            f.send_without_approval(instruction)
        }
        .unwrap();
        let request = request_pda(&f, 1);
        let net = read::<FulfillmentRequest>(&f.svm, request).input_amount;
        fill(&mut f, &worker, request, net).unwrap()
    } else {
        let instruction = f.take(gross, 0);
        if permissioned {
            f.send(instruction)
        } else {
            f.send_without_approval(instruction)
        }
        .unwrap()
    };
    let e = executed_event(&result);
    let (token_in, token_out, in_program, out_program) = f.pair(direction);
    let balance = |mint: Pubkey, owner: Pubkey, program: Pubkey| {
        let account = derive_ata(&owner, &mint, &program);
        f.svm
            .get_account(&account)
            .map_or(0, |_| get_token_balance(&f.svm, &account))
    };
    Outcome {
        direction: e.direction,
        access: e.access,
        accounting: [
            e.gross_input_amount,
            e.fee_amount,
            e.net_input_amount,
            e.amount_out,
            e.price,
            e.liquidity_refill_amount,
            e.proceeds_amount,
            e.source_amount,
            e.destination_amount,
            e.haircut_amount,
        ],
        balances: [
            balance(token_out, f.user.pubkey(), out_program),
            balance(token_in, vault(VaultKind::Fee), in_program),
            balance(f.asset, vault(VaultKind::Liquidity), f.asset_program),
            balance(f.mint, vault(VaultKind::Haircut), f.token_program),
            get_mint_supply(&f.svm, &f.mint),
        ],
    }
}

#[test]
fn a_full_fill_matches_instant_custody_and_pricing_with_the_fee_paid_upfront() {
    for (instant, worker) in [
        (OfferMode::Permissioned, OfferMode::Worker),
        (OfferMode::Permissionless, OfferMode::WorkerPermissionless),
    ] {
        // Access and quoter are independent: both modes quote NAV and Prop AMM.
        for kind in [QuoterKind::Nav, QuoterKind::PropAmm] {
            for direction in [
                OfferDirection::AssetToManaged,
                OfferDirection::ManagedToAsset,
            ] {
                let mut expected = execute_once(instant, direction, kind);
                assert!(expected.accounting[3] > 0);
                // The worker fill logs escrowed input and no additional fee.
                expected.accounting[0] = expected.accounting[2];
                expected.accounting[1] = 0;
                assert_eq!(
                    execute_once(worker, direction, kind),
                    expected,
                    "{worker:?} {kind:?} {direction:?}"
                );
            }
        }
    }
}

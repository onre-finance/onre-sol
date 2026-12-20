//! The boss as it is on mainnet: a Squads v4 vault. The fork runs the Squads program
//! deployed on mainnet with a copy of the production multisig (both downloaded, see
//! `fixture`), reduced to one test
//! member and a threshold of one, so a boss call can be sent the way it will be:
//! create the vault transaction, create the proposal, approve, execute.
use super::*;
use solana_sdk::message::{v0, AddressLookupTableAccount, Message};
use solana_sdk::transaction::Transaction;

pub const SQUADS: Pubkey = solana_sdk::pubkey!("SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf");
pub const MULTISIG: Pubkey = solana_sdk::pubkey!("922xY8imV8NC1FXbaR9VFtNZV7RxQiq19gC42fQG5AfR");
/// `State::boss` on mainnet.
pub const MAINNET_BOSS: Pubkey =
    solana_sdk::pubkey!("45YnzauhsBM8CpUz96Djf8UG5vqq2Dua62wuW9H3jaJ5");

/// The Squads program and the production multisig account are not in the repository.
/// `scripts/mainnet-fork/fetch-squads.sh` downloads them from mainnet into
/// `tests/fixtures/squads/`, which git ignores.
fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/squads/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|_| {
        panic!("{path} is missing: run scripts/mainnet-fork/fetch-squads.sh first")
    })
}

/// The largest transaction the network accepts, signatures included.
pub const PACKET: usize = 1232;
/// Key tag of the multisig's only member in the fork.
pub const MEMBER: u8 = 200;

// Multisig account layout: discriminator, create key, config authority, then these.
const THRESHOLD: usize = 72;
const TIME_LOCK: usize = 74;
const TRANSACTION_INDEX: usize = 78;
const RENT_COLLECTOR: usize = 94;

fn squads_pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &SQUADS).0
}

/// The multisig's default vault, which signs for the boss.
pub fn boss_vault() -> Pubkey {
    squads_pda(&[b"multisig", MULTISIG.as_ref(), b"vault", &[0]])
}

fn transaction_address(index: u64) -> Pubkey {
    squads_pda(&[
        b"multisig",
        MULTISIG.as_ref(),
        b"transaction",
        &index.to_le_bytes(),
    ])
}

fn proposal_address(index: u64) -> Pubkey {
    squads_pda(&[
        b"multisig",
        MULTISIG.as_ref(),
        b"transaction",
        &index.to_le_bytes(),
        b"proposal",
    ])
}

/// Threshold, time lock in seconds and member count of the production multisig.
pub fn production_settings() -> (u16, u32, u32) {
    let data = fixture("multisig.bin");
    assert_eq!(
        data[RENT_COLLECTOR], 0,
        "the layout below assumes no rent collector"
    );
    let members = RENT_COLLECTOR + 2;
    (
        u16::from_le_bytes(data[THRESHOLD..THRESHOLD + 2].try_into().unwrap()),
        u32::from_le_bytes(data[TIME_LOCK..TIME_LOCK + 4].try_into().unwrap()),
        u32::from_le_bytes(data[members..members + 4].try_into().unwrap()),
    )
}

/// Installs the Squads program and the multisig, with `MEMBER` as its only member.
pub fn install(fork: &mut Fork) -> Keypair {
    fork.svm
        .add_program(SQUADS, &fixture("squads_v4.so"))
        .unwrap();
    let member = fork.actor(MEMBER);
    let mut data = fixture("multisig.bin");
    data[THRESHOLD..THRESHOLD + 2].copy_from_slice(&1_u16.to_le_bytes());
    data[TIME_LOCK..TIME_LOCK + 4].copy_from_slice(&0_u32.to_le_bytes());
    let members = RENT_COLLECTOR + 2;
    data[members..].fill(0);
    data[members..members + 4].copy_from_slice(&1_u32.to_le_bytes());
    data[members + 4..members + 36].copy_from_slice(member.pubkey().as_ref());
    // Initiate, vote and execute.
    data[members + 36] = 7;
    fork.svm
        .set_account(
            MULTISIG,
            Account {
                lamports: INITIAL_LAMPORTS,
                data,
                owner: SQUADS,
                executable: false,
                rent_epoch: u64::MAX,
            },
        )
        .unwrap();
    member
}

/// Makes the vault the boss of a fork that was set up with the test boss key: every
/// place a program or token account names the test boss now names the vault, and the
/// test boss's token accounts become the vault's.
pub fn hand_over(fork: &mut Fork) {
    let (old, new) = (fork.boss.pubkey(), boss_vault());
    for program in [PROGRAM_ID, TOKEN_PROGRAM_ID, TOKEN_2022_PROGRAM_ID] {
        for (address, mut account) in fork.svm.get_program_accounts(&program) {
            let mut changed = false;
            let mut at = 0;
            while at + 32 <= account.data.len() {
                if account.data[at..at + 32] == old.to_bytes() {
                    account.data[at..at + 32].copy_from_slice(new.as_ref());
                    changed = true;
                    at += 32;
                } else {
                    at += 1;
                }
            }
            if !changed {
                continue;
            }
            // A token account of the old boss moves to the vault's address.
            let is_token_account = program != PROGRAM_ID && account.data.len() >= 165;
            let mint = Pubkey::new_from_array(account.data[0..32].try_into().unwrap());
            if is_token_account && address == ata(&old, &mint) {
                fork.svm.set_account(ata(&new, &mint), account).unwrap();
            } else {
                fork.svm.set_account(address, account).unwrap();
            }
        }
    }
    fork.svm.airdrop(&new, 1_000 * INITIAL_LAMPORTS).unwrap();
    assert_eq!(fork.state().boss, new);
}

/// `instructions` in the Squads vault-transaction message format, with the vault as
/// the only signer, and the accounts the execution must pass after its own. With a
/// lookup `table`, every account that is neither a signer nor a program is named by
/// its one-byte index in the table instead of its 32-byte address. Panics if an
/// instruction needs another signature, because a vault transaction cannot give one.
fn vault_message(
    instructions: &[Instruction],
    table: Option<&AddressLookupTableAccount>,
) -> (Vec<u8>, Vec<AccountMeta>, usize) {
    let tables: Vec<AddressLookupTableAccount> = table.cloned().into_iter().collect();
    let message = v0::Message::try_compile(
        &boss_vault(),
        instructions,
        &tables,
        solana_sdk::hash::Hash::default(),
    )
    .unwrap();
    let header = message.header;
    assert_eq!(
        header.num_required_signatures, 1,
        "the transaction needs a signer besides the vault"
    );
    let keys = &message.account_keys;
    let signers = header.num_required_signatures as usize;
    let writable_signers = signers - header.num_readonly_signed_accounts as usize;
    let writable_non_signers =
        keys.len() - signers - header.num_readonly_unsigned_accounts as usize;
    let mut bytes = vec![
        signers as u8,
        writable_signers as u8,
        writable_non_signers as u8,
        keys.len() as u8,
    ];
    for key in keys {
        bytes.extend_from_slice(key.as_ref());
    }
    bytes.push(message.instructions.len() as u8);
    for instruction in &message.instructions {
        bytes.push(instruction.program_id_index);
        bytes.push(instruction.accounts.len() as u8);
        bytes.extend_from_slice(&instruction.accounts);
        bytes.extend_from_slice(&(instruction.data.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&instruction.data);
    }
    bytes.push(message.address_table_lookups.len() as u8);
    for lookup in &message.address_table_lookups {
        bytes.extend_from_slice(lookup.account_key.as_ref());
        bytes.push(lookup.writable_indexes.len() as u8);
        bytes.extend_from_slice(&lookup.writable_indexes);
        bytes.push(lookup.readonly_indexes.len() as u8);
        bytes.extend_from_slice(&lookup.readonly_indexes);
    }

    // The execution passes the tables first, then every account in message order:
    // the listed keys, then the looked-up writable ones, then the read-only ones.
    let mut metas: Vec<AccountMeta> = message
        .address_table_lookups
        .iter()
        .map(|lookup| AccountMeta::new_readonly(lookup.account_key, false))
        .collect();
    metas.extend(keys.iter().enumerate().map(|(index, key)| AccountMeta {
        pubkey: *key,
        is_signer: false,
        is_writable: index < writable_signers
            || (index >= signers && index < signers + writable_non_signers),
    }));
    for (lookup, table) in message.address_table_lookups.iter().zip(&tables) {
        let address = |index: &u8| table.addresses[*index as usize];
        metas.extend(
            lookup
                .writable_indexes
                .iter()
                .map(|i| AccountMeta::new(address(i), false)),
        );
    }
    for (lookup, table) in message.address_table_lookups.iter().zip(&tables) {
        let address = |index: &u8| table.addresses[*index as usize];
        metas.extend(
            lookup
                .readonly_indexes
                .iter()
                .map(|i| AccountMeta::new_readonly(address(i), false)),
        );
    }
    let accounts = metas.len() - message.address_table_lookups.len();
    (bytes, metas, accounts)
}

fn squads_instruction(name: &str, arguments: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
    let mut data = ix_discriminator(name).to_vec();
    data.extend_from_slice(arguments);
    Instruction {
        program_id: SQUADS,
        accounts,
        data,
    }
}

fn with_compute_budget(instructions: &[Instruction]) -> Vec<Instruction> {
    use solana_compute_budget_interface::ComputeBudgetInstruction;
    let mut all = vec![
        ComputeBudgetInstruction::set_compute_unit_limit(400_000),
        ComputeBudgetInstruction::set_compute_unit_price(1),
    ];
    all.extend_from_slice(instructions);
    all
}

/// Size of a legacy transaction, with the priority-fee instructions wallets add.
fn legacy_size(instructions: &[Instruction], payer: &Pubkey) -> usize {
    let message = Message::new(&with_compute_budget(instructions), Some(payer));
    1 + 64 * message.header.num_required_signatures as usize + message.serialize().len()
}

/// What sending a boss transaction through Squads took.
#[derive(Clone, Debug)]
pub struct Proposal {
    /// Distinct accounts in the vault transaction, programs included.
    pub accounts: usize,
    /// Bytes of the vault transaction message stored in the proposal.
    pub message: usize,
    /// Bytes of the transaction that creates the vault transaction, alone.
    pub create: usize,
    /// The same with the proposal creation and the first approval in it.
    pub create_bundled: usize,
    /// Bytes of the execution as a legacy transaction.
    pub execute: usize,
    /// Bytes of the execution with the vault message's lookup table, or an
    /// execution-only lookup table if the vault message uses none.
    pub execute_with_table: usize,
    pub compute_units: u64,
    /// SOL the vault paid, in lamports: rent of the accounts the call created.
    pub vault_paid: u64,
    pub outcome: Outcome,
    pub logs: Vec<String>,
}

impl Proposal {
    /// Both the proposal and its execution fit one transaction each, without help
    /// from lookup tables.
    pub fn fits(&self) -> bool {
        self.create <= PACKET && self.execute <= PACKET
    }

    pub fn fits_with_table(&self) -> bool {
        self.create_bundled <= PACKET && self.execute_with_table <= PACKET
    }
}

/// Sends `instructions` as one vault transaction: create, propose, approve, execute.
pub fn propose_and_execute(
    fork: &mut Fork,
    member: &Keypair,
    instructions: &[Instruction],
) -> Proposal {
    propose_and_execute_with(fork, member, instructions, false)
}

fn proposal_instructions(
    instructions: &[Instruction],
    table: Option<&AddressLookupTableAccount>,
    who: Pubkey,
    index: u64,
) -> ([Instruction; 3], Instruction, usize, usize) {
    let (transaction, proposal) = (transaction_address(index), proposal_address(index));
    let (message, message_accounts, accounts) = vault_message(instructions, table);

    // vault_index 0, no ephemeral signers, the message, no memo.
    let mut arguments = vec![0, 0];
    arguments.extend_from_slice(&(message.len() as u32).to_le_bytes());
    arguments.extend_from_slice(&message);
    arguments.push(0);
    let create = squads_instruction(
        "vault_transaction_create",
        &arguments,
        vec![
            AccountMeta::new(MULTISIG, false),
            AccountMeta::new(transaction, false),
            AccountMeta::new_readonly(who, true),
            AccountMeta::new(who, true),
            AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
        ],
    );
    // transaction index, not a draft.
    let mut arguments = index.to_le_bytes().to_vec();
    arguments.push(0);
    let propose = squads_instruction(
        "proposal_create",
        &arguments,
        vec![
            AccountMeta::new_readonly(MULTISIG, false),
            AccountMeta::new(proposal, false),
            AccountMeta::new_readonly(who, true),
            AccountMeta::new(who, true),
            AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
        ],
    );
    let approve = squads_instruction(
        "proposal_approve",
        &[0],
        vec![
            AccountMeta::new_readonly(MULTISIG, false),
            AccountMeta::new(who, true),
            AccountMeta::new(proposal, false),
        ],
    );
    let mut execute_accounts = vec![
        AccountMeta::new_readonly(MULTISIG, false),
        AccountMeta::new(proposal, false),
        AccountMeta::new_readonly(transaction, false),
        AccountMeta::new_readonly(who, true),
    ];
    execute_accounts.extend(message_accounts);
    let execute = squads_instruction("vault_transaction_execute", &[], execute_accounts);

    ([create, propose, approve], execute, accounts, message.len())
}

/// Create, bundled create and approval, and execute sizes with no lookup table.
pub fn legacy_proposal_sizes(instructions: &[Instruction], who: Pubkey) -> [usize; 3] {
    let (bundle, execute, _, _) = proposal_instructions(instructions, None, who, 1);
    [
        legacy_size(&bundle[..1], &who),
        legacy_size(&bundle, &who),
        legacy_size(&[execute], &who),
    ]
}

/// With `use_table`, bundle creation and approval and execute using the same
/// lookup table as the vault message. Enforce the packet limit on both sends.
pub fn propose_and_execute_with(
    fork: &mut Fork,
    member: &Keypair,
    instructions: &[Instruction],
    use_table: bool,
) -> Proposal {
    let who = member.pubkey();
    let multisig = fork.svm.get_account(&MULTISIG).unwrap();
    let index = 1 + u64::from_le_bytes(
        multisig.data[TRANSACTION_INDEX..TRANSACTION_INDEX + 8]
            .try_into()
            .unwrap(),
    );
    let table = use_table.then(|| {
        let addresses: std::collections::BTreeSet<Pubkey> = instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .filter(|meta| !meta.is_signer)
            .map(|meta| meta.pubkey)
            .collect();
        fork.lookup_table(addresses.into_iter().collect())
    });
    let (bundle, execute, accounts, message) =
        proposal_instructions(instructions, table.as_ref(), who, index);
    let exec_v0 = table.map(|table| {
        let message = v0::Message::try_compile(
            &who,
            &with_compute_budget(std::slice::from_ref(&execute)),
            &[table],
            fork.svm.latest_blockhash(),
        )
        .unwrap();
        message
    });
    let mut result = Proposal {
        accounts,
        message,
        create: legacy_size(&bundle[..1], &who),
        create_bundled: legacy_size(&bundle, &who),
        execute: legacy_size(std::slice::from_ref(&execute), &who),
        execute_with_table: match &exec_v0 {
            Some(_) => 0,
            None => fork.v0_size(std::slice::from_ref(&execute), &[member]),
        },
        compute_units: 0,
        vault_paid: 0,
        outcome: Outcome {
            error: None,
            events: Vec::new(),
        },
        logs: Vec::new(),
    };
    let before = fork.svm.get_balance(&boss_vault()).unwrap_or(0);
    if let Some(mut message) = exec_v0 {
        assert!(result.create_bundled <= PACKET, "{result:?}");
        let creation = Transaction::new_signed_with_payer(
            &with_compute_budget(&bundle),
            Some(&who),
            &[member],
            fork.svm.latest_blockhash(),
        );
        fork.svm.send_transaction(creation).unwrap_or_else(|error| {
            panic!(
                "Squads rejected the bundled proposal: {:?}\n{}",
                error.err,
                error.meta.logs.join("\n")
            )
        });
        advance_slot(&mut fork.svm);
        message.recent_blockhash = fork.svm.latest_blockhash();
        let execute =
            VersionedTransaction::try_new(VersionedMessage::V0(message), &[member]).unwrap();
        result.execute_with_table =
            1 + 64 * execute.signatures.len() + execute.message.serialize().len();
        assert!(result.execute_with_table <= PACKET, "{result:?}");
        let executed = fork.svm.send_transaction(execute);
        advance_slot(&mut fork.svm);
        let meta = match &executed {
            Ok(meta) => meta,
            Err(error) => &error.meta,
        };
        result.logs = meta.logs.clone();
        result.compute_units = meta.compute_units_consumed;
        result.outcome = outcome(executed, &mut fork.last_compute_units);
    } else {
        // LiteSVM can execute oversized packets. Keep this route to measure the
        // practical limits of plain proposals independently of program success.
        for step in [&bundle[..1], &bundle[1..]] {
            fork.must_v0(step, &[member]);
        }
        result.outcome = fork.send_v0(&[execute], &[member]);
        result.logs = fork.last_logs.clone();
        result.compute_units = fork.last_compute_units;
    }
    result.vault_paid = before.saturating_sub(fork.svm.get_balance(&boss_vault()).unwrap_or(0));
    result
}

/// A legacy transaction for `instructions` with `payer`, to measure what a script
/// hands to the Squads app.
pub fn unsigned_size(instructions: &[Instruction], payer: &Pubkey) -> usize {
    let message = Message::new(instructions, Some(payer));
    let transaction = Transaction::new_unsigned(message);
    1 + 64 * transaction.signatures.len() + transaction.message.serialize().len()
}

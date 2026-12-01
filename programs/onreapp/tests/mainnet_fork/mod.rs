//! A copy of mainnet in LiteSVM: the accounts and program binary captured by
//! `scripts/mainnet-fork/snapshot.ts` (see `fixtures/mainnet/README.md`), with either
//! the deployed binary or the one built from this tree.
//!
//! Only two things differ from mainnet: `State::boss` and `State::worker` point at
//! test keys, and test users are funded. Everything else is the captured state.
#![allow(dead_code)]

pub mod legacy;
pub mod modular;
pub mod permissions;
pub mod squads;
pub use legacy::*;

use crate::common::*;
use anchor_lang::{AccountDeserialize, AccountSerialize};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use onreapp::state::State;
use solana_sdk::{
    account::Account,
    clock::Clock,
    instruction::{AccountMeta, Instruction},
    message::{v0, AddressLookupTableAccount, VersionedMessage},
    pubkey::Pubkey,
    signature::Keypair,
    signer::Signer,
    transaction::VersionedTransaction,
};
use std::collections::BTreeMap;

const SNAPSHOT: &[u8] = include_bytes!("../fixtures/mainnet/snapshot.bin");
const MAINNET_SO: &[u8] = include_bytes!("../fixtures/mainnet/onreapp_mainnet.so");
const CURRENT_SO: &[u8] = include_bytes!("../../../../target/deploy/onreapp.so");

pub const ONYC: Pubkey = solana_sdk::pubkey!("5Y8NV33Vv7WbnLfq3zBcKSdYPrk7g2KoiQoe7M2tcxp5");
pub const USDC: Pubkey = solana_sdk::pubkey!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
pub const USDG: Pubkey = solana_sdk::pubkey!("2u1tszSeqZ3qBWF3uNGPFc8TzMk2tdiwknnRMWGWjGWH");
pub const USDT: Pubkey = solana_sdk::pubkey!("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB");

/// Which program runs at the mainnet program address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    /// The binary deployed on mainnet when the snapshot was taken.
    Mainnet,
    /// `target/deploy/onreapp.so`, built from this tree.
    Current,
}

/// What a transaction did, in a form two runs can be compared by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// `None` on success, otherwise the transaction error.
    pub error: Option<String>,
    /// Anchor events, as the base64 payloads of the `Program data:` log lines.
    pub events: Vec<String>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    /// The transaction failed with this program error.
    pub fn is(&self, error: onreapp::OnreError) -> bool {
        let code = format!("Custom({})", 6000 + error as u32);
        self.error.as_ref().is_some_and(|e| e.contains(&code))
    }

    /// The custom error code of a failed transaction, if it has one.
    pub fn code(&self) -> Option<u32> {
        let error = self.error.as_ref()?;
        let from = error.find("Custom(")? + 7;
        error[from..].split(')').next()?.parse().ok()
    }
}

pub struct Fork {
    pub svm: LiteSVM,
    pub binary: Binary,
    pub boss: Keypair,
    pub worker: Keypair,
    /// Every account of the snapshot.
    pub snapshot: Vec<Pubkey>,
    /// Compute units of the last successful transaction.
    pub last_compute_units: u64,
    /// Program logs of the last version-0 transaction.
    pub last_logs: Vec<String>,
}

/// A deterministic key, so two forks can use the same actors.
pub fn key(tag: u8) -> Keypair {
    Keypair::new_from_array([tag; 32])
}

pub fn token_program(mint: &Pubkey) -> Pubkey {
    if *mint == USDG {
        TOKEN_2022_PROGRAM_ID
    } else {
        TOKEN_PROGRAM_ID
    }
}

pub fn ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    derive_ata(owner, mint, &token_program(mint))
}

pub fn main_offer() -> Pubkey {
    find_offer_pda(&USDC, &ONYC).0
}

impl Fork {
    pub fn new(binary: Binary) -> Self {
        let mut svm = LiteSVM::new().with_precompiles();
        let slot = u64::from_le_bytes(SNAPSHOT[0..8].try_into().unwrap());
        let time = i64::from_le_bytes(SNAPSHOT[8..16].try_into().unwrap());
        let count = u32::from_le_bytes(SNAPSHOT[16..20].try_into().unwrap());
        let mut offset = 20;
        let mut snapshot = Vec::new();
        for _ in 0..count {
            let field = |from: usize, len: usize| &SNAPSHOT[offset + from..offset + from + len];
            let address = Pubkey::new_from_array(field(0, 32).try_into().unwrap());
            let owner = Pubkey::new_from_array(field(32, 32).try_into().unwrap());
            let lamports = u64::from_le_bytes(field(64, 8).try_into().unwrap());
            let executable = field(72, 1)[0] == 1;
            let len = u32::from_le_bytes(field(73, 4).try_into().unwrap()) as usize;
            let data = field(77, len).to_vec();
            offset += 77 + len;
            svm.set_account(
                address,
                Account {
                    lamports,
                    data,
                    owner,
                    executable,
                    rent_epoch: u64::MAX,
                },
            )
            .unwrap();
            snapshot.push(address);
        }
        assert_eq!(offset, SNAPSHOT.len(), "snapshot.bin is malformed");
        svm.set_sysvar(&Clock {
            slot,
            epoch_start_timestamp: time,
            epoch: 0,
            leader_schedule_epoch: 0,
            unix_timestamp: time,
        });

        let boss = key(1);
        let worker = key(2);
        let mut fork = Self {
            svm,
            binary,
            boss,
            worker,
            snapshot,
            last_compute_units: 0,
            last_logs: Vec::new(),
        };
        fork.load_program(binary);
        for signer in [fork.boss.pubkey(), fork.worker.pubkey()] {
            fork.svm.airdrop(&signer, 1_000 * INITIAL_LAMPORTS).unwrap();
        }
        let (boss, worker) = (fork.boss.pubkey(), fork.worker.pubkey());
        fork.edit_state(|state| {
            state.boss = boss;
            state.worker = worker;
        });
        fork
    }

    /// Installs `binary` at the program address: the upgrade, or a rollback.
    pub fn load_program(&mut self, binary: Binary) {
        let bytes = match binary {
            Binary::Mainnet => MAINNET_SO,
            Binary::Current => CURRENT_SO,
        };
        let program_data = find_program_data_pda();
        let mut data = vec![0u8; 45 + bytes.len()];
        data[0..4].copy_from_slice(&3u32.to_le_bytes());
        data[12] = 1;
        data[13..45].copy_from_slice(self.boss.pubkey().as_ref());
        data[45..].copy_from_slice(bytes);
        self.svm
            .set_account(
                program_data,
                Account {
                    lamports: 100 * INITIAL_LAMPORTS,
                    data,
                    owner: BPF_UPGRADEABLE_LOADER_ID,
                    executable: false,
                    rent_epoch: u64::MAX,
                },
            )
            .unwrap();
        let mut program = vec![0u8; 36];
        program[0..4].copy_from_slice(&2u32.to_le_bytes());
        program[4..36].copy_from_slice(program_data.as_ref());
        self.svm
            .set_account(
                PROGRAM_ID,
                Account {
                    lamports: INITIAL_LAMPORTS,
                    data: program,
                    owner: BPF_UPGRADEABLE_LOADER_ID,
                    executable: true,
                    rent_epoch: u64::MAX,
                },
            )
            .unwrap();
        self.binary = binary;
        advance_slot(&mut self.svm);
    }

    pub fn state(&self) -> State {
        let account = self.svm.get_account(&find_state_pda().0).unwrap();
        State::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    /// Rewrites `State` in place. The layout is the same under both binaries.
    pub fn edit_state(&mut self, change: impl FnOnce(&mut State)) {
        let address = find_state_pda().0;
        let mut account = self.svm.get_account(&address).unwrap();
        let mut state = State::try_deserialize(&mut account.data.as_slice()).unwrap();
        change(&mut state);
        let mut data = Vec::new();
        state.try_serialize(&mut data).unwrap();
        account.data[..data.len()].copy_from_slice(&data);
        self.svm.set_account(address, account).unwrap();
    }

    /// A funded wallet with a deterministic key.
    pub fn actor(&mut self, tag: u8) -> Keypair {
        let actor = key(tag);
        self.svm
            .airdrop(&actor.pubkey(), 100 * INITIAL_LAMPORTS)
            .unwrap();
        actor
    }

    /// Sets `owner`'s balance of `mint`, creating the associated token account with
    /// the real programs so it has the extensions the mint requires.
    pub fn fund(&mut self, owner: &Pubkey, mint: &Pubkey, amount: u64) {
        let address = ata(owner, mint);
        if self.svm.get_account(&address).is_none() {
            let create = Instruction {
                program_id: ATA_PROGRAM_ID,
                accounts: vec![
                    AccountMeta::new(self.boss.pubkey(), true),
                    AccountMeta::new(address, false),
                    AccountMeta::new_readonly(*owner, false),
                    AccountMeta::new_readonly(*mint, false),
                    AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
                    AccountMeta::new_readonly(token_program(mint), false),
                ],
                data: vec![1],
            };
            let boss = self.boss.insecure_clone();
            send_tx(&mut self.svm, &[create], &[&boss]).expect("create token account");
            advance_slot(&mut self.svm);
        }
        let mut account = self.svm.get_account(&address).unwrap();
        account.data[64..72].copy_from_slice(&amount.to_le_bytes());
        self.svm.set_account(address, account).unwrap();
    }

    /// Token balance of `owner`; zero when the account does not exist.
    pub fn balance(&self, owner: &Pubkey, mint: &Pubkey) -> u64 {
        self.token_amount(&ata(owner, mint))
    }

    pub fn token_amount(&self, token_account: &Pubkey) -> u64 {
        self.svm
            .get_account(token_account)
            .filter(|account| account.data.len() >= 72)
            .map(|account| u64::from_le_bytes(account.data[64..72].try_into().unwrap()))
            .unwrap_or(0)
    }

    pub fn supply(&self, mint: &Pubkey) -> u64 {
        get_mint_supply(&self.svm, mint)
    }

    pub fn now(&self) -> i64 {
        self.svm.get_sysvar::<Clock>().unix_timestamp
    }

    pub fn slot(&self) -> u64 {
        self.svm.get_sysvar::<Clock>().slot
    }

    /// Moves to `slot` without changing the time, so two forks that ran a different
    /// number of transactions can continue at the same slot.
    pub fn warp_to_slot(&mut self, slot: u64) {
        let mut clock = self.svm.get_sysvar::<Clock>();
        assert!(slot >= clock.slot, "cannot move back to slot {slot}");
        clock.slot = slot;
        self.svm.set_sysvar(&clock);
        self.svm.expire_blockhash();
    }

    pub fn advance(&mut self, seconds: u64) {
        advance_clock_by(&mut self.svm, seconds);
    }

    /// Sends one transaction, `signers[0]` paying, and moves to the next slot.
    pub fn send(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> Outcome {
        let result = send_tx(&mut self.svm, instructions, signers);
        advance_slot(&mut self.svm);
        outcome(result, &mut self.last_compute_units)
    }

    /// Like `send`, and panics with the logs if the transaction fails.
    pub fn must(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> Outcome {
        let result = send_tx(&mut self.svm, instructions, signers);
        advance_slot(&mut self.svm);
        if let Err(failure) = &result {
            panic!(
                "transaction failed on {:?}: {:?}\n{}",
                self.binary,
                failure.err,
                failure.meta.logs.join("\n")
            );
        }
        outcome(result, &mut self.last_compute_units)
    }

    /// An independent copy of this fork: same accounts, clock and program.
    pub fn copy(&self) -> Self {
        Self {
            svm: self.svm.clone(),
            binary: self.binary,
            boss: self.boss.insecure_clone(),
            worker: self.worker.insecure_clone(),
            snapshot: self.snapshot.clone(),
            last_compute_units: self.last_compute_units,
            last_logs: Vec::new(),
        }
    }

    /// Deserializes a program account.
    pub fn read<T: AccountDeserialize>(&self, address: &Pubkey) -> T {
        let account = self
            .svm
            .get_account(address)
            .unwrap_or_else(|| panic!("{address} does not exist"));
        T::try_deserialize(&mut account.data.as_slice())
            .unwrap_or_else(|error| panic!("{address} does not deserialize: {error:?}"))
    }

    pub fn exists(&self, address: &Pubkey) -> bool {
        self.svm
            .get_account(address)
            .is_some_and(|account| account.lamports > 0)
    }

    /// The transaction a wallet sends for the modular instructions: version 0 with
    /// every non-signer account in a lookup table, within the 1232-byte packet.
    fn v0(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> VersionedTransaction {
        let signing: Vec<Pubkey> = signers.iter().map(|s| s.pubkey()).collect();
        let addresses: Vec<Pubkey> = instructions
            .iter()
            .flat_map(|instruction| &instruction.accounts)
            .map(|meta| meta.pubkey)
            .filter(|address| !signing.contains(address))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let table = self.lookup_table(addresses);
        let mut all = vec![
            solana_compute_budget_interface::ComputeBudgetInstruction::set_compute_unit_limit(
                1_400_000,
            ),
        ];
        all.extend_from_slice(instructions);
        let message = VersionedMessage::V0(
            v0::Message::try_compile(
                &signers[0].pubkey(),
                &all,
                &[table],
                self.svm.latest_blockhash(),
            )
            .unwrap(),
        );
        VersionedTransaction::try_new(message, signers).unwrap()
    }

    /// Creates an active address lookup table holding `addresses`.
    pub fn lookup_table(&mut self, addresses: Vec<Pubkey>) -> AddressLookupTableAccount {
        let table = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses,
        };
        // An active lookup table: 56 bytes of metadata, then the addresses.
        let mut data = vec![0_u8; 56];
        data[..4].copy_from_slice(&1_u32.to_le_bytes());
        data[4..12].copy_from_slice(&u64::MAX.to_le_bytes());
        for address in &table.addresses {
            data.extend_from_slice(address.as_ref());
        }
        self.svm
            .set_account(
                table.key,
                Account {
                    lamports: INITIAL_LAMPORTS,
                    data,
                    owner: solana_sdk::pubkey!("AddressLookupTab1e1111111111111111111111111"),
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
        advance_slot(&mut self.svm);
        table
    }

    /// Serialized size of the version-0 transaction for `instructions`.
    pub fn v0_size(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> usize {
        let transaction = self.v0(instructions, signers);
        1 + 64 * transaction.signatures.len() + transaction.message.serialize().len()
    }

    /// Sends a version-0 transaction, `signers[0]` paying, and moves to the next slot.
    pub fn send_v0(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> Outcome {
        let transaction = self.v0(instructions, signers);
        let result = self.svm.send_transaction(transaction);
        advance_slot(&mut self.svm);
        self.last_logs = match &result {
            Ok(meta) => meta.logs.clone(),
            Err(failure) => failure.meta.logs.clone(),
        };
        outcome(result, &mut self.last_compute_units)
    }

    /// Like `send_v0`, and panics with the logs if the transaction fails.
    pub fn must_v0(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> Outcome {
        let result = self.send_v0(instructions, signers);
        assert!(
            result.ok(),
            "transaction failed on {:?}: {:?}\n{}",
            self.binary,
            result.error,
            self.last_logs.join("\n")
        );
        result
    }

    /// Whether the version-0 transaction would succeed, without changing anything.
    pub fn would_succeed(&mut self, instructions: &[Instruction], signers: &[&Keypair]) -> bool {
        let transaction = self.v0(instructions, signers);
        self.svm.simulate_transaction(transaction).is_ok()
    }

    /// Data of every snapshot account plus `extra`, for comparing two forks.
    /// The program and its data account are left out: they differ by design.
    pub fn accounts(&self, extra: &[Pubkey]) -> BTreeMap<Pubkey, Vec<u8>> {
        self.snapshot
            .iter()
            .chain(extra)
            .map(|address| {
                let data = self
                    .svm
                    .get_account(address)
                    .map(|account| account.data)
                    .unwrap_or_default();
                (*address, data)
            })
            .collect()
    }
}

fn outcome(
    result: Result<TransactionMetadata, FailedTransactionMetadata>,
    compute_units: &mut u64,
) -> Outcome {
    let events = |logs: &[String]| {
        logs.iter()
            .filter_map(|line| line.strip_prefix("Program data: "))
            .map(str::to_string)
            .collect()
    };
    match result {
        Ok(meta) => {
            *compute_units = meta.compute_units_consumed;
            Outcome {
                error: None,
                events: events(&meta.logs),
            }
        }
        Err(failure) => Outcome {
            error: Some(format!("{:?}", failure.err)),
            events: Vec::new(),
        },
    }
}

/// The same snapshot under the deployed binary and under the current one.
pub struct Pair {
    pub mainnet: Fork,
    pub current: Fork,
}

impl Pair {
    pub fn new() -> Self {
        Self {
            mainnet: Fork::new(Binary::Mainnet),
            current: Fork::new(Binary::Current),
        }
    }

    /// Applies the same step to both forks.
    pub fn each(&mut self, mut step: impl FnMut(&mut Fork)) {
        step(&mut self.mainnet);
        step(&mut self.current);
    }

    /// Sends the same transaction on both forks and requires the same result:
    /// success or the same error, and the same events.
    pub fn send(
        &mut self,
        what: &str,
        build: impl Fn(&Fork) -> Vec<Instruction>,
        signers: &[&Keypair],
    ) -> Outcome {
        let instructions = build(&self.mainnet);
        let mainnet = self.mainnet.send(&instructions, signers);
        let instructions = build(&self.current);
        let current = self.current.send(&instructions, signers);
        assert_eq!(mainnet, current, "{what}: the two binaries disagree");
        current
    }

    /// Every snapshot account, and every one of `extra`, holds the same bytes on
    /// both forks.
    pub fn assert_same_state(&self, what: &str, extra: &[Pubkey]) {
        let mainnet = self.mainnet.accounts(extra);
        let current = self.current.accounts(extra);
        for (address, data) in &mainnet {
            assert!(
                current[address] == *data,
                "{what}: account {address} differs between the two binaries"
            );
        }
    }
}

//! Test-only stand-in for an aggregator router such as Titan's: it executes one
//! instruction built off-chain, by CPI, signing for its own PDA `["router"]`.
//!
//! Accounts: `[target_program, ..forwarded]`. Instruction data: the target's
//! instruction data, forwarded unchanged. Forwarded accounts keep their
//! writability; the router PDA is marked as a signer.
//!
//! Rebuild the committed binary with
//! `cargo build-sbf --manifest-path programs/onreapp/tests/fixtures/pda_router/Cargo.toml --sbf-out-dir programs/onreapp/tests/fixtures`.
use solana_program::{
    account_info::AccountInfo,
    entrypoint,
    entrypoint::ProgramResult,
    instruction::{AccountMeta, Instruction},
    program::invoke_signed,
    program_error::ProgramError,
    pubkey::Pubkey,
};

pub const ROUTER_SEED: &[u8] = b"router";

entrypoint!(process_instruction);

fn process_instruction(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    let (target, forwarded) = accounts
        .split_first()
        .ok_or(ProgramError::NotEnoughAccountKeys)?;
    let (router, bump) = Pubkey::find_program_address(&[ROUTER_SEED], program_id);
    let metas = forwarded
        .iter()
        .map(|account| AccountMeta {
            pubkey: *account.key,
            is_signer: account.is_signer || *account.key == router,
            is_writable: account.is_writable,
        })
        .collect();
    let instruction = Instruction {
        program_id: *target.key,
        accounts: metas,
        data: data.to_vec(),
    };
    invoke_signed(&instruction, accounts, &[&[ROUTER_SEED, &[bump]]])
}

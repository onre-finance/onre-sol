//! The legacy instructions as a partner sends them today, against the mainnet accounts.
use super::*;

pub fn buy_permissionless(user: &Pubkey, asset: &Pubkey, amount: u64) -> Vec<Instruction> {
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

pub fn buy_direct(user: &Pubkey, asset: &Pubkey, amount: u64) -> Vec<Instruction> {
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

pub fn swap_buy(user: &Pubkey, amount: u64, minimum_out: u64) -> Vec<Instruction> {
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

pub fn swap_sell(user: &Pubkey, amount: u64, minimum_out: u64) -> Vec<Instruction> {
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

pub fn request_address(redeemer: &Pubkey, asset: &Pubkey, id: &str) -> Pubkey {
    find_redemption_request_pda(&find_redemption_offer_pda(&ONYC, asset).0, redeemer, id).0
}

pub fn redeem_create(redeemer: &Pubkey, asset: &Pubkey, amount: u64, id: &str) -> Vec<Instruction> {
    vec![build_create_redemption_request_ix(
        redeemer,
        &ONYC,
        asset,
        amount,
        id,
        &TOKEN_PROGRAM_ID,
    )]
}

pub fn redeem_fulfill(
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

pub fn redeem_cancel(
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

pub fn settle(worker: &Pubkey) -> Vec<Instruction> {
    vec![build_settle_buffer_ix(worker, &main_offer(), &ONYC)]
}

pub const DEPLOYED_MINT_TO_ACCOUNT_COUNT: usize = 15;

pub fn mint_to(fork: &Fork, boss: &Pubkey, amount: u64) -> Vec<Instruction> {
    let mut instruction =
        build_mint_to_ix_for_offer(boss, &ONYC, amount, &TOKEN_PROGRAM_ID, &main_offer());
    modular::append_mint_exclusion_accounts(fork, &mut instruction);
    vec![instruction]
}

pub fn refresh(signer: &Pubkey) -> Vec<Instruction> {
    vec![build_refresh_market_stats_ix(signer, &USDC, &ONYC)]
}

/// Small deterministic generator for the random sequences.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }
}

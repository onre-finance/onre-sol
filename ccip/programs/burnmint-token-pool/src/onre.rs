//! OnRe addition to the upstream BurnMint pool: settle the mint's per-mint onreapp
//! BUFFER by CPI right before every mint and burn, as the EVM `ManagedToken` notifies
//! its BUFFER controller before each mint and burn. BUFFER accrual depends on supply,
//! so it must be settled at the old supply before a bridge transfer changes it.
//!
//! All four upstream mint and burn instructions call [`settle_buffer`]:
//! `release_or_mint_tokens`, `lock_or_burn_tokens` and their `_v2` variants. They pass
//! the amount they are about to mint or burn, so onreapp starts the next accrual from
//! the supply after it.
//!
//! The settlement accounts are a run of the instruction's remaining accounts:
//!
//! | offset | account                                                    |
//! |--------|------------------------------------------------------------|
//! | 0      | onreapp program                                            |
//! | 1..    | `settle_managed_token_buffer_for_bridge` accounts after its |
//! |        | `settler`, in IDL order ([`SETTLE_ACCOUNTS`] of them)      |
//!
//! The run starts at the first remaining account that is the onreapp program. For the
//! v1 instructions, CCIP passes every token-pool lookup-table entry after the required
//! ones as remaining accounts, so the pool's lookup table appends the run. The v2
//! instructions receive only accounts the pool's resolver returns, so its last stage
//! returns the run from [`resolve_settlement_accounts`].
//!
//! The pool signer PDA signs as the `settler`, so onreapp's `ManagedTokenConfig` must
//! name it as `bridge_settler`. Optional onreapp accounts that are absent are passed as
//! the onreapp program id, Anchor's encoding of `None`. Writability comes from the
//! token admin registry's writable indexes (v1) or the resolver (v2). onreapp validates
//! every account itself; the pool checks only the program, mint and token program.
//!
//! On release the mint authority must be a 1-of-N SPL multisig holding both the pool
//! signer and onreapp's mint-authority PDA (onreapp's `mint_multisig`). The upstream
//! lookup of the multisig among the remaining accounts finds it in the run.
use anchor_lang::{
    prelude::*,
    solana_program::{
        instruction::{AccountMeta, Instruction},
        program::invoke_signed,
    },
};
use anchor_spl::associated_token::get_associated_token_address_with_program_id;
use base_token_pool::{constants::POOL_SIGNER_SEED, state::BaseConfig};
use ccip_common::resolution::{find, CcipAccountMeta, ToMeta};

/// Compatibility name for callers that import the settlement errors.
pub use crate::error::CcipBnMTokenPoolError as OnreSettlementError;

#[cfg(all(feature = "onre-devnet-test", feature = "onre-devnet-dev"))]
compile_error!("Select at most one onreapp deployment feature");

#[cfg(feature = "onre-devnet-test")]
pub const ONREAPP_PROGRAM_ID: Pubkey = pubkey!("J24jWEosQc5jgkdPm3YzNgzQ54CqNKkhzKy56XXJsLo2");
#[cfg(feature = "onre-devnet-dev")]
pub const ONREAPP_PROGRAM_ID: Pubkey = pubkey!("devHfQHgiFNifkLW49RCXpyTUZMyKuBNnFSbrQ8XsbX");
#[cfg(not(any(feature = "onre-devnet-test", feature = "onre-devnet-dev")))]
pub const ONREAPP_PROGRAM_ID: Pubkey = pubkey!("onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe");

/// Anchor discriminator of onreapp's `settle_managed_token_buffer_for_bridge`:
/// `sha256("global:settle_managed_token_buffer_for_bridge")[..8]`.
pub const SETTLE_FOR_BRIDGE_DISCRIMINATOR: [u8; 8] = [137, 254, 248, 66, 60, 73, 130, 240];

/// onreapp settlement accounts after the settler: `ManagedBufferAccounts` (state,
/// managed_token, managed_mint, mint_authority, mint_multisig, token_program,
/// buffer_state, buffer_pricer, reserve_token, management_token, performance_token),
/// then market_stats, legacy_market_stats, supply_exclusions.
pub const SETTLE_ACCOUNTS: usize = 14;
const MANAGED_MINT: usize = 2;
const TOKEN_PROGRAM: usize = 5;

/// The mint or burn the pool makes right after settling. onreapp starts the next
/// accrual from the supply after it. Encodes as onreapp's `BridgeSupplyChange`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupplyChange {
    Mint(u64),
    Burn(u64),
}

impl SupplyChange {
    /// Instruction data: the discriminator, the Borsh variant index, the amount.
    fn instruction_data(self) -> Vec<u8> {
        let (variant, amount) = match self {
            SupplyChange::Mint(amount) => (0u8, amount),
            SupplyChange::Burn(amount) => (1u8, amount),
        };
        let mut data = Vec::with_capacity(8 + 1 + 8);
        data.extend_from_slice(&SETTLE_FOR_BRIDGE_DISCRIMINATOR);
        data.push(variant);
        data.extend_from_slice(&amount.to_le_bytes());
        data
    }
}

/// Settles the mint's onreapp BUFFER, signed by the pool signer PDA, and tells
/// onreapp the supply change that follows.
pub fn settle_buffer<'info>(
    change: SupplyChange,
    remaining_accounts: &[AccountInfo<'info>],
    pool_signer: &AccountInfo<'info>,
    pool_signer_bump: u8,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Result<()> {
    let (program, accounts) = settlement_run(remaining_accounts)?;
    require_keys_eq!(
        accounts[MANAGED_MINT].key(),
        *mint,
        OnreSettlementError::InvalidSettlementAccounts
    );
    require_keys_eq!(
        accounts[TOKEN_PROGRAM].key(),
        *token_program,
        OnreSettlementError::InvalidSettlementAccounts
    );

    let mut metas = Vec::with_capacity(SETTLE_ACCOUNTS + 1);
    metas.push(AccountMeta::new_readonly(pool_signer.key(), true));
    metas.extend(accounts.iter().map(|account| AccountMeta {
        pubkey: account.key(),
        is_signer: false,
        is_writable: account.is_writable,
    }));
    let ix = Instruction {
        program_id: ONREAPP_PROGRAM_ID,
        accounts: metas,
        data: change.instruction_data(),
    };

    let mut account_infos = Vec::with_capacity(SETTLE_ACCOUNTS + 2);
    account_infos.push(pool_signer.clone());
    account_infos.extend_from_slice(accounts);
    account_infos.push(program.clone());

    let seeds = &[POOL_SIGNER_SEED, mint.as_ref(), &[pool_signer_bump]];
    invoke_signed(&ix, &account_infos, &[&seeds[..]])?;
    Ok(())
}

/// The onreapp program and the [`SETTLE_ACCOUNTS`] accounts that follow it.
fn settlement_run<'a, 'info>(
    remaining_accounts: &'a [AccountInfo<'info>],
) -> Result<(&'a AccountInfo<'info>, &'a [AccountInfo<'info>])> {
    let start = remaining_accounts
        .iter()
        .position(|account| account.key() == ONREAPP_PROGRAM_ID)
        .ok_or(OnreSettlementError::MissingSettlementAccounts)?;
    let accounts = remaining_accounts[start + 1..]
        .get(..SETTLE_ACCOUNTS)
        .ok_or(OnreSettlementError::MissingSettlementAccounts)?;
    Ok((&remaining_accounts[start], accounts))
}

/// The leading fields of onreapp's `ManagedTokenConfig` account, after its discriminator.
#[derive(AnchorSerialize, AnchorDeserialize)]
struct ManagedToken {
    managed_mint: Pubkey,
    _decimals: u8,
    _enabled: bool,
    _max_supply: u64,
    _max_mint_amount: u64,
    _bump: u8,
    /// `Pubkey::default()` when none is selected.
    market_stats: Pubkey,
    /// `Pubkey::default()` when the mint-authority PDA mints directly.
    mint_multisig: Pubkey,
}

/// onreapp's `ManagedTokenConfig` PDA for the mint.
pub fn managed_token_address(mint: &Pubkey) -> Pubkey {
    find(&[b"managed_token", mint.as_ref()], ONREAPP_PROGRAM_ID)
}

/// The run of accounts [`settle_buffer`] consumes, for the v2 account resolver. Every
/// address derives from the pool's own mint and token program, except the market stats and
/// the mint multisig, which onreapp stores in the mint's managed token.
pub fn resolve_settlement_accounts(
    config: &BaseConfig,
    managed_token: Option<&AccountInfo>,
) -> Result<Vec<CcipAccountMeta>> {
    let managed_token = managed_token.ok_or(OnreSettlementError::MissingSettlementAccounts)?;
    let mint = config.mint;
    require_keys_eq!(
        managed_token.key(),
        managed_token_address(&mint),
        OnreSettlementError::InvalidSettlementAccounts
    );
    require_keys_eq!(
        *managed_token.owner,
        ONREAPP_PROGRAM_ID,
        OnreSettlementError::InvalidSettlementAccounts
    );
    let ManagedToken {
        managed_mint,
        market_stats,
        mint_multisig,
        ..
    } = {
        let data = managed_token.try_borrow_data()?;
        let mut fields = data
            .get(8..)
            .ok_or(OnreSettlementError::InvalidSettlementAccounts)?;
        ManagedToken::deserialize(&mut fields)?
    };
    require_keys_eq!(
        managed_mint,
        mint,
        OnreSettlementError::InvalidSettlementAccounts
    );

    let pda = |seeds: &[&[u8]]| find(seeds, ONREAPP_PROGRAM_ID);
    let vault = |seed: &[u8]| {
        get_associated_token_address_with_program_id(
            &pda(&[seed, mint.as_ref()]),
            &mint,
            &config.token_program,
        )
    };
    let or = |address: Pubkey, absent: Pubkey| {
        if address == Pubkey::default() {
            absent
        } else {
            address
        }
    };
    // onreapp requires this one for ONyc and ignores it for other mints. It also stands in
    // for unselected market stats, where onreapp takes any writable account.
    let legacy_market_stats = pda(&[b"market_stats"]);

    Ok(vec![
        ONREAPP_PROGRAM_ID.readonly(),
        pda(&[b"state"]).readonly(),
        managed_token.key().readonly(),
        mint.writable(),
        pda(&[b"mint_authority"]).readonly(),
        or(mint_multisig, ONREAPP_PROGRAM_ID).readonly(),
        config.token_program.readonly(),
        pda(&[b"buffer", mint.as_ref()]).writable(),
        // The canonical Pricer: denomination USD (0), instance 0.
        pda(&[b"pricer", mint.as_ref(), &[0], &0u64.to_le_bytes()]).readonly(),
        vault(b"buffer_reserve").writable(),
        vault(b"buffer_management").writable(),
        vault(b"buffer_performance").writable(),
        or(market_stats, legacy_market_stats).writable(),
        legacy_market_stats.writable(),
        pda(&[b"supply_exclusions", mint.as_ref()]).readonly(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pool signer PDA, an immutable signer of the mint multisig, derives from this ID.
    #[test]
    fn the_program_id_matches_the_deployment_feature() {
        let expected = if cfg!(feature = "onre-devnet-test") {
            "GKMgcFEez9Lh4PDmHheMqGQavFyYqCpvfJDahdoo8q9Z"
        } else {
            // Chainlink's pool, a placeholder until OnRe's other IDs are set.
            "41FGToCmdaWa1dgZLKFAjvmx6e6AjVTX7SVRibvsMGVB"
        };
        assert_eq!(crate::ID.to_string(), expected);
    }

    #[test]
    fn discriminator_matches_the_onreapp_instruction() {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(b"global:settle_managed_token_buffer_for_bridge");
        assert_eq!(SETTLE_FOR_BRIDGE_DISCRIMINATOR, digest[..8]);
    }

    #[test]
    fn the_supply_change_encodes_as_onreapps_enum() {
        let mut mint = SETTLE_FOR_BRIDGE_DISCRIMINATOR.to_vec();
        mint.extend_from_slice(&[0, 0x39, 0x30, 0, 0, 0, 0, 0, 0]);
        assert_eq!(SupplyChange::Mint(12345).instruction_data(), mint);
        let mut burn = SETTLE_FOR_BRIDGE_DISCRIMINATOR.to_vec();
        burn.extend_from_slice(&[1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(SupplyChange::Burn(u64::MAX).instruction_data(), burn);
    }

    /// Account infos for `keys`, owned by the system program and holding no data.
    fn with_accounts<T>(keys: &[Pubkey], run: impl FnOnce(&[AccountInfo]) -> T) -> T {
        let owner = Pubkey::default();
        let mut lamports = vec![0u64; keys.len()];
        let mut data = vec![[0u8; 0]; keys.len()];
        let infos: Vec<AccountInfo> = keys
            .iter()
            .zip(lamports.iter_mut())
            .zip(data.iter_mut())
            .map(|((key, lamports), data)| {
                AccountInfo::new(key, false, false, lamports, data, &owner, false)
            })
            .collect();
        run(&infos)
    }

    fn run_keys() -> Vec<Pubkey> {
        let mut keys = vec![ONREAPP_PROGRAM_ID];
        keys.extend((0..SETTLE_ACCOUNTS).map(|_| Pubkey::new_unique()));
        keys
    }

    #[test]
    fn the_run_is_found_at_the_start() {
        let keys = run_keys();
        with_accounts(&keys, |infos| {
            let (program, accounts) = settlement_run(infos).unwrap();
            assert_eq!(program.key(), ONREAPP_PROGRAM_ID);
            let found: Vec<Pubkey> = accounts.iter().map(|a| a.key()).collect();
            assert_eq!(found, keys[1..]);
        });
    }

    #[test]
    fn the_run_is_found_after_other_accounts() {
        let mut keys = vec![Pubkey::new_unique(), Pubkey::new_unique()];
        keys.extend(run_keys());
        // Accounts after the run, and an absent optional account inside it, change nothing.
        keys[2 + 13] = ONREAPP_PROGRAM_ID;
        keys.push(Pubkey::new_unique());
        with_accounts(&keys, |infos| {
            let (_, accounts) = settlement_run(infos).unwrap();
            let found: Vec<Pubkey> = accounts.iter().map(|a| a.key()).collect();
            assert_eq!(found, keys[3..3 + SETTLE_ACCOUNTS]);
        });
    }

    #[test]
    fn a_missing_or_short_run_is_rejected() {
        with_accounts(&[Pubkey::new_unique()], |infos| {
            assert!(settlement_run(infos).is_err());
        });
        with_accounts(&[], |infos| assert!(settlement_run(infos).is_err()));
        let keys = run_keys();
        with_accounts(&keys[..SETTLE_ACCOUNTS], |infos| {
            assert!(settlement_run(infos).is_err());
        });
    }
}

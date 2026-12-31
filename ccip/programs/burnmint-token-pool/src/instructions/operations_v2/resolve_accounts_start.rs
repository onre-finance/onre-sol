use anchor_lang::prelude::*;

use base_token_pool::v2::{LockOrBurnInV2, ReleaseOrMintInV2, TokenPoolCpiResolutionInputs};
use base_token_pool::{constants::*, errors::*};
use ccip_common::ccvs::GetRequiredCCVsIn;
use ccip_common::resolution::*;

use crate::instructions::operations_v2::{burn_v2, get_required_ccvs, mint_v2};
use crate::state::*;
use crate::State;

/// The `cpi_resolution_inputs` this pool's `nested_resolve_accounts_start` decodes.
///
/// The router and the OffRamp start every resolution with a [`TokenPoolCpiResolutionInputs`], so the
/// first three variants must stay Borsh-identical to it: same order, same payloads. The exhaustive
/// `From` below stops compiling if that enum gains a variant, and the tests pin the encoding.
///
/// The variants after them are this pool's own later stages. Only this pool produces them, as
/// `next_cpi_resolution_inputs`, and the caller hands them back on the next round without decoding
/// them, so their shape is private to this program.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub enum BurnMintCpiResolutionInputs {
    LockOrBurn(Box<LockOrBurnInV2>),
    ReleaseOrMint(Box<ReleaseOrMintInV2>),
    GetRequiredCcv(Box<GetRequiredCCVsIn>),
    // Additional rounds
    /// Stage two of `release_or_mint_tokens_v2`'s resolution. The mint that stage one asked for is
    /// now among the resolver's accounts, so its mint authority can be read.
    ReleaseOrMintWithMint,
    /// OnRe: stage two of `lock_or_burn_tokens_v2`'s resolution. The onreapp managed token that
    /// stage one asked for is now among the resolver's accounts.
    LockOrBurnWithManagedToken,
}

impl From<TokenPoolCpiResolutionInputs> for BurnMintCpiResolutionInputs {
    fn from(inputs: TokenPoolCpiResolutionInputs) -> Self {
        match inputs {
            TokenPoolCpiResolutionInputs::LockOrBurn(inputs) => Self::LockOrBurn(inputs),
            TokenPoolCpiResolutionInputs::ReleaseOrMint(inputs) => Self::ReleaseOrMint(inputs),
            TokenPoolCpiResolutionInputs::GetRequiredCcv(inputs) => Self::GetRequiredCcv(inputs),
        }
    }
}

#[derive(Accounts)]
pub struct NestedResolveAccountsStart<'info> {
    #[account(
        seeds = [POOL_STATE_SEED, state.config.mint.as_ref()],
        bump,
        constraint = valid_version(state.version, MAX_POOL_STATE_V) @ CcipTokenPoolError::InvalidVersion,
    )]
    pub state: Account<'info, State>,
}

pub fn nested_resolve_accounts_start(
    ctx: Context<NestedResolveAccountsStart>,
    params: NestedResolveAccountsParams,
) -> Result<NestedResolveAccountsResponse> {
    let inputs = BurnMintCpiResolutionInputs::try_from_slice(&params.cpi_resolution_inputs)?;
    match inputs {
        BurnMintCpiResolutionInputs::LockOrBurn(lock_or_burn_in_v2) => {
            burn_v2::resolve_accounts::start(ctx, &lock_or_burn_in_v2)
        }
        BurnMintCpiResolutionInputs::ReleaseOrMint(release_or_mint_in_v2) => {
            mint_v2::resolve_accounts::start(ctx, &release_or_mint_in_v2)
        }
        BurnMintCpiResolutionInputs::GetRequiredCcv(get_required_ccvs_in) => {
            get_required_ccvs::resolve_accounts::start(ctx, &get_required_ccvs_in)
        }
        BurnMintCpiResolutionInputs::ReleaseOrMintWithMint => {
            mint_v2::resolve_accounts::with_mint(ctx)
        }
        BurnMintCpiResolutionInputs::LockOrBurnWithManagedToken => {
            burn_v2::resolve_accounts::with_managed_token(ctx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base_token_pool::state::RemoteAddress;
    use ccip_common::messages::{FinalityConfig, SVMTokenReceiverUsage};
    use ccip_common::v2::MessageDirection;

    fn shared_inputs() -> Vec<TokenPoolCpiResolutionInputs> {
        vec![
            TokenPoolCpiResolutionInputs::LockOrBurn(Box::new(LockOrBurnInV2 {
                receiver: vec![1; 20],
                remote_chain_selector: 1,
                original_sender: Pubkey::new_unique(),
                amount: 2,
                local_token: Pubkey::new_unique(),
                requested_finality_config: FinalityConfig::default(),
                token_args: vec![3; 4],
            })),
            TokenPoolCpiResolutionInputs::ReleaseOrMint(Box::new(ReleaseOrMintInV2 {
                original_sender: RemoteAddress {
                    address: vec![4; 20],
                },
                remote_chain_selector: 5,
                receiver: Pubkey::new_unique(),
                amount: 6u64.into(),
                local_token: Pubkey::new_unique(),
                source_pool_address: RemoteAddress {
                    address: vec![7; 32],
                },
                source_pool_data: vec![8; 32],
                requested_finality_config: FinalityConfig::default(),
                receiver_usage: SVMTokenReceiverUsage::DeriveAtaAndCreate,
            })),
            TokenPoolCpiResolutionInputs::GetRequiredCcv(Box::new(GetRequiredCCVsIn {
                remote_chain_selector: 9,
                amount: 10u64.into(),
                local_token: Pubkey::new_unique(),
                direction: MessageDirection::Inbound,
                requested_finality_config: FinalityConfig::default(),
            })),
        ]
    }

    /// What the router and the OffRamp send must decode here as the same variant with the same
    /// payload, byte for byte.
    #[test]
    fn shared_inputs_decode_as_the_same_variants() {
        for shared in shared_inputs() {
            let bytes = serialize_metadata(&shared).unwrap();
            let decoded = BurnMintCpiResolutionInputs::try_from_slice(&bytes).unwrap();
            assert_eq!(serialize_metadata(&decoded).unwrap(), bytes);
            assert_eq!(
                serialize_metadata(&BurnMintCpiResolutionInputs::from(shared)).unwrap(),
                bytes
            );
        }
    }

    /// This pool's own stages must not be mistaken for anything the router or the OffRamp send.
    #[test]
    fn private_stages_are_not_shared_inputs() {
        let bytes =
            serialize_metadata(&BurnMintCpiResolutionInputs::ReleaseOrMintWithMint).unwrap();
        assert!(TokenPoolCpiResolutionInputs::try_from_slice(&bytes).is_err());
        assert!(matches!(
            BurnMintCpiResolutionInputs::try_from_slice(&bytes).unwrap(),
            BurnMintCpiResolutionInputs::ReleaseOrMintWithMint
        ));
    }

    /// Runs resolution as the router and the OffRamp do: start with the pool's `State`, save the
    /// returned accounts, and ask again with the requested accounts until no inputs come back.
    fn resolve_as_ccip(
        shared: &TokenPoolCpiResolutionInputs,
        ledger: &[(Pubkey, Pubkey, Vec<u8>)],
    ) -> Vec<CcipAccountMeta> {
        let mut inputs = serialize_metadata(shared).unwrap();
        let mut ask = vec![ledger[0].0];
        let mut saved = vec![];
        while !inputs.is_empty() {
            let infos: Vec<AccountInfo> = ask
                .iter()
                .map(|key| {
                    let (key, owner, data) = ledger.iter().find(|a| a.0 == *key).unwrap().clone();
                    AccountInfo::new(
                        Box::leak(Box::new(key)),
                        false,
                        false,
                        Box::leak(Box::new(1)),
                        data.leak(),
                        Box::leak(Box::new(owner)),
                        false,
                    )
                })
                .collect();
            let mut remaining: &'static [AccountInfo<'static>] = infos.leak();
            let mut bumps = NestedResolveAccountsStartBumps::default();
            let accounts = NestedResolveAccountsStart::try_accounts(
                &crate::ID,
                &mut remaining,
                &[],
                &mut bumps,
                &mut Default::default(),
            )
            .unwrap();
            let response = nested_resolve_accounts_start(
                Context::new(&crate::ID, Box::leak(Box::new(accounts)), remaining, bumps),
                NestedResolveAccountsParams {
                    caller: Pubkey::new_unique(),
                    caller_program: Pubkey::new_unique(),
                    cpi_resolution_inputs: inputs,
                },
            )
            .unwrap();
            assert!(response.lookup_tables_to_save.is_empty());
            saved.extend(response.accounts_to_save);
            ask = response.ask_again_with;
            inputs = response.next_cpi_resolution_inputs;
        }
        saved
    }

    /// OnRe: both directions end with the BUFFER settlement accounts, after the accounts
    /// upstream returns.
    #[test]
    fn both_directions_resolve_the_settlement_accounts() {
        use crate::onre::{managed_token_address, resolve_settlement_accounts, tests as onre};
        use anchor_lang::solana_program::{program_option::COption, program_pack::Pack};
        use anchor_spl::token::spl_token::state::Mint;

        let mint = Pubkey::new_unique();
        let multisig = Pubkey::new_unique();
        let config = onre::pool_config(mint);
        let mut state = vec![];
        State {
            version: MAX_POOL_STATE_V,
            config: config.clone(),
        }
        .try_serialize(&mut state)
        .unwrap();
        let mut mint_data = vec![0; Mint::LEN];
        Mint {
            mint_authority: COption::Some(multisig),
            decimals: config.decimals,
            is_initialized: true,
            ..Default::default()
        }
        .pack_into_slice(&mut mint_data);
        let managed = (
            managed_token_address(&mint),
            crate::onre::ONREAPP_PROGRAM_ID,
            onre::managed_token_data(mint, Pubkey::new_unique(), multisig),
        );
        let ledger = [
            (
                find(&[POOL_STATE_SEED, mint.as_ref()], crate::ID),
                crate::ID,
                state,
            ),
            (mint, config.token_program, mint_data),
            managed.clone(),
        ];
        let (key, owner, mut data) = managed;
        let mut lamports = 1;
        let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false);
        let run = resolve_settlement_accounts(&config, Some(&info)).unwrap();
        let event_cpi = [
            find(&[b"__event_authority"], crate::ID).readonly(),
            crate::ID.readonly(),
        ];

        let inputs = shared_inputs();
        let burn = resolve_as_ccip(&inputs[0], &ledger);
        // The fee vault ATA, the event CPI pair and the v2 chain config come first.
        assert_eq!(burn[1..3], event_cpi);
        assert_eq!(burn[4..], run);

        let release = resolve_as_ccip(&inputs[1], &ledger);
        assert_eq!(release[..2], event_cpi);
        assert_eq!(release[2], multisig.readonly());
        assert_eq!(release[3..], run);
    }
}

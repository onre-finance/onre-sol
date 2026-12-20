use crate::constants::seeds;
use crate::state::{ConfigurableVault, ConfigurableVaultKind};
use crate::utils::PdaAccountInit;
use anchor_lang::prelude::*;

pub(crate) struct ConfigurableVaultInit<const KIND: u8> {
    bump: u8,
}

impl<const KIND: u8> ConfigurableVaultInit<KIND> {
    const KIND: ConfigurableVaultKind = match ConfigurableVaultKind::from_u8(KIND) {
        Some(kind) => kind,
        None => panic!("invalid configurable vault kind"),
    };
    const SEEDS: [&'static [u8]; 2] = [seeds::CONFIGURABLE_VAULT, Self::KIND.seed()];

    fn kind() -> ConfigurableVaultKind {
        Self::KIND
    }
}

impl<const KIND: u8> PdaAccountInit for ConfigurableVaultInit<KIND> {
    fn pda_seed_prefixes() -> &'static [&'static [u8]] {
        &Self::SEEDS
    }

    fn init_space() -> usize {
        8 + ConfigurableVault::INIT_SPACE
    }

    fn init_value(bump: u8) -> Self {
        Self { bump }
    }

    fn invalid_owner_error() -> Error {
        error!(crate::OnreError::InvalidConfigurableVaultOwner)
    }

    fn invalid_data_error() -> Error {
        error!(crate::OnreError::InvalidConfigurableVaultData)
    }
}

impl<const KIND: u8> AccountSerialize for ConfigurableVaultInit<KIND> {
    fn try_serialize<W: std::io::Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_all(ConfigurableVault::DISCRIMINATOR)?;
        AnchorSerialize::serialize(
            &ConfigurableVault {
                kind: Self::kind().as_u8(),
                withdrawal_destination: Pubkey::default(),
                bump: self.bump,
                reserved: [0; 31],
            },
            writer,
        )?;
        Ok(())
    }
}

impl<const KIND: u8> AccountDeserialize for ConfigurableVaultInit<KIND> {
    fn try_deserialize(buf: &mut &[u8]) -> Result<Self> {
        // Program-owned zeroed vaults are initialized before this path. Every
        // existing vault reaching it must carry the canonical discriminator.
        let vault = ConfigurableVault::try_deserialize(buf)?;
        require!(
            vault.kind == Self::kind().as_u8(),
            crate::OnreError::InvalidConfigurableVaultKind
        );
        Ok(Self { bump: vault.bump })
    }

    fn try_deserialize_unchecked(buf: &mut &[u8]) -> Result<Self> {
        Self::try_deserialize(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_valid_vault_body_with_invalid_discriminator() {
        let vault = ConfigurableVault {
            kind: ConfigurableVaultKind::OfferFee.as_u8(),
            withdrawal_destination: Pubkey::default(),
            bump: 254,
            reserved: [0; 31],
        };
        let mut data = Vec::new();
        vault.try_serialize(&mut data).unwrap();
        data[0] ^= u8::MAX;

        let result = ConfigurableVaultInit::<0>::try_deserialize(&mut data.as_slice());

        assert!(result.is_err());
    }
}

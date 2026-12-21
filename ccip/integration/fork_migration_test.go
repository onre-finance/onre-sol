package contracts

import (
	"crypto/sha256"
	"testing"

	bin "github.com/gagliardetto/binary"
	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/programs/token"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

var forkOnycMint = solana.MustPublicKeyFromBase58("5Y8NV33Vv7WbnLfq3zBcKSdYPrk7g2KoiQoe7M2tcxp5")

// Mirrors the deployed State layout through the BUFFER switch flag.
type forkOnreState struct {
	Boss, ProposedBoss   solana.PublicKey
	Killed               bool
	Mint                 solana.PublicKey
	Admins               [20]solana.PublicKey
	Approver1, Approver2 solana.PublicKey
	Bump                 uint8
	MaxSupply            uint64
	Worker               solana.PublicKey
	MaxMintAmount        uint64
	MainOffer            solana.PublicKey
	PerMintBufferActive  bool
}

type forkLegacyOffer struct {
	TokenIn, TokenOut              solana.PublicKey
	Vectors                        [10]onrePricingVector
	FeeBPS                         uint16
	Bump, Approval, Permissionless uint8
	Disabled                       bool
}

type forkLegacyRedemptionOffer struct {
	Offer, TokenIn, TokenOut solana.PublicKey
	Executed, Requested      bin.Uint128
	FeeBPS                   uint16
	Gap                      uint64
	Bump                     uint8
	VaultTargetBPS           uint16
	Disabled                 bool
}

type forkBufferSettings struct {
	GrossAPR                            uint64
	ManagementFeeBPS, PerformanceFeeBPS uint16
	HighWatermarkEnabled                bool
}

// Runs the ONyc registration, BUFFER handoff and mint authority steps of the
// modular transition against the validator's mainnet accounts.
func newForkOnreFixture(t *testing.T, env *testutils.TestEnv, pool tokens.TokenPool) *onreFixture {
	t.Helper()
	ctx, client, commitment := env.Ctx(), env.Client, config.DefaultCommitment
	mint, tokenProgram := forkOnycMint, solana.TokenProgramID
	boss, admin := forkBoss(), testutils.Admin
	bossSigner, bossPayer := solana.Meta(boss).SIGNER(), solana.Meta(boss).SIGNER().WRITE()
	tokenMeta, system := solana.Meta(tokenProgram), solana.Meta(solana.SystemProgramID)
	associatedToken := solana.Meta(solana.SPLAssociatedTokenAccountProgramID)
	require.Equal(t, mint, pool.Mint)
	require.Equal(t, tokenProgram, pool.Program)

	pda := func(seed string, rest ...[]byte) solana.PublicKey {
		t.Helper()
		address, _, err := solana.FindProgramAddress(append([][]byte{[]byte(seed)}, rest...), onreProgramID)
		require.NoError(t, err)
		return address
	}
	ataFor := func(owner solana.PublicKey) solana.PublicKey {
		t.Helper()
		address, _, err := tokens.FindAssociatedTokenAddress(tokenProgram, mint, owner)
		require.NoError(t, err)
		return address
	}
	read := func(address solana.PublicKey, dest any) {
		t.Helper()
		require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, client, address, commitment, dest), "account %s", address)
	}
	readMint := func() token.Mint {
		t.Helper()
		account, err := env.Client.GetAccountInfoWithOpts(ctx, mint, &rpc.GetAccountInfoOpts{Commitment: commitment})
		require.NoError(t, err)
		require.Equal(t, tokenProgram, account.Value.Owner)
		var data token.Mint
		require.NoError(t, bin.NewBinDecoder(account.Value.Data.GetBinary()).Decode(&data))
		require.EqualValues(t, onreMintDecimals, data.Decimals)
		require.True(t, data.IsInitialized)
		require.NotNil(t, data.MintAuthority)
		return data
	}

	state, mintAuthority := pda("state"), pda("mint_authority")
	var source forkOnreState
	read(state, &source)
	require.Equal(t, boss, source.Boss)
	require.Equal(t, mint, source.Mint)
	require.False(t, source.PerMintBufferActive)
	require.Equal(t, mintAuthority, *readMint().MintAuthority)

	var legacyExclusionList struct{ Owners [20]solana.PublicKey }
	read(pda("circ_supply_excl_accounts"), &legacyExclusionList)
	excluded := make([]solana.PublicKey, 0, len(legacyExclusionList.Owners))
	var excludedAmount uint64
	for _, owner := range legacyExclusionList.Owners {
		if !owner.IsZero() {
			account := ataFor(owner)
			_, amount, err := tokens.TokenBalance(ctx, client, account, commitment)
			require.NoError(t, err, "excluded ONyc account %s", account)
			excluded = append(excluded, account)
			excludedAmount += uint64(amount)
		}
	}

	legacyBuffer := pda("buffer_state")
	legacyReserve := ataFor(pda("reserve_vault_authority"))
	legacyManagement := ataFor(pda("configurable_vault", []byte("management_fee")))
	legacyPerformance := ataFor(pda("configurable_vault", []byte("performance_fee")))
	type legacyBufferPrefix struct {
		Mint                                solana.PublicKey
		GrossAPR, PreviousSupply            uint64
		ManagementFeeBPS, PerformanceFeeBPS uint16
		HighWatermark                       uint64
		HighWatermarkEnabled                bool
		LastAccrualTimestamp                int64
	}
	var oldBuffer legacyBufferPrefix
	read(legacyBuffer, &oldBuffer)
	require.Equal(t, mint, oldBuffer.Mint)

	managed := pda("managed_token", mint.Bytes())
	canonicalPricerArgs := make([]byte, 9) // Instance 0, USD.
	pricer := pda("pricer", mint.Bytes(), canonicalPricerArgs[8:], canonicalPricerArgs[:8])
	stats, legacyStats := pda("market_stats", mint.Bytes()), pda("market_stats")
	exclusions := pda("supply_exclusions", mint.Bytes())
	legacyExclusions := pda("circ_supply_excl_balance")
	buffer := pda("buffer", mint.Bytes())
	reserveVault := pda("buffer_reserve", mint.Bytes())
	managementVault := pda("buffer_management", mint.Bytes())
	performanceVault := pda("buffer_performance", mint.Bytes())
	reserve, management, performance := ataFor(reserveVault), ataFor(managementVault), ataFor(performanceVault)

	register := []solana.Instruction{onreInstruction("register_managed_token", nil,
		solana.Meta(mint), solana.Meta(managed).WRITE(), solana.Meta(state), bossPayer, system)}
	if source.MaxSupply != 0 || source.MaxMintAmount != 0 {
		args := testutils.MustMarshalBorsh(t, [2]uint64{source.MaxSupply, source.MaxMintAmount})
		register = append(register, onreInstruction("set_managed_token_mint_limits", args,
			solana.Meta(managed).WRITE(), solana.Meta(mint), solana.Meta(state), bossSigner))
	}
	forkProposal(t, env, "register ONyc and align mint limits", register)

	forkProposal(t, env, "sync the Pricer from the ONyc main offer", []solana.Instruction{
		onreInstruction("create_pricer", canonicalPricerArgs,
			solana.Meta(managed), solana.Meta(pricer).WRITE(), solana.Meta(state), bossPayer, system),
		onreInstruction("sync_onyc_pricer_from_main_offer", nil,
			solana.Meta(pricer).WRITE(), solana.Meta(source.MainOffer), solana.Meta(state), bossSigner),
	})
	var mainOffer forkLegacyOffer
	read(source.MainOffer, &mainOffer)
	require.Equal(t, mint, mainOffer.TokenOut)
	var canonicalPricer struct {
		InstanceID   uint64
		Mint         solana.PublicKey
		Denomination uint8
		Vectors      [10]onrePricingVector
		Enabled      bool
	}
	read(pricer, &canonicalPricer)
	require.Equal(t, mint, canonicalPricer.Mint)
	require.True(t, canonicalPricer.Enabled)
	require.Equal(t, mainOffer.Vectors, canonicalPricer.Vectors)

	exclusionAccounts := solana.AccountMetaSlice{
		solana.Meta(managed), solana.Meta(mint), solana.Meta(exclusions).WRITE(),
		solana.Meta(legacyExclusions).WRITE(), solana.Meta(state), bossPayer, system,
	}
	for _, account := range excluded {
		exclusionAccounts = append(exclusionAccounts, solana.Meta(account))
	}
	forkProposal(t, env, "migrate ONyc exclusions and create per-mint market stats and BUFFER", []solana.Instruction{
		onreInstruction("set_managed_token_supply_exclusions", nil, exclusionAccounts...),
		onreInstruction("initialize_managed_token_market_stats", nil,
			solana.Meta(managed).WRITE(), solana.Meta(stats).WRITE(), solana.Meta(state), bossPayer, system),
		onreInstruction("initialize_managed_token_buffer", nil,
			solana.Meta(managed), solana.Meta(mint), solana.Meta(pricer), solana.Meta(buffer).WRITE(),
			solana.Meta(reserveVault).WRITE(), solana.Meta(managementVault).WRITE(), solana.Meta(performanceVault).WRITE(),
			solana.Meta(state), bossPayer, system),
	})

	multisig := solana.NewWallet()
	multisigKey := multisig.PublicKey()
	members := []solana.PublicKey{mintAuthority, pool.PoolSigner}
	multisigIxs, err := tokens.CreateMultisig(ctx, admin.PublicKey(), tokenProgram, multisigKey, 1, members, client, commitment)
	require.NoError(t, err)
	testutils.SendAndConfirm(ctx, t, client, multisigIxs, admin, commitment, common.AddSigners(multisig.PrivateKey))
	var prepared token.Multisig
	require.NoError(t, common.GetAccountDataBorshInto(ctx, client, multisigKey, commitment, &prepared))
	require.True(t, prepared.IsInitialized)
	require.EqualValues(t, 1, prepared.M)
	require.EqualValues(t, len(members), prepared.N)
	require.Equal(t, members, prepared.Signers[:prepared.N])
	require.Equal(t, mintAuthority, *readMint().MintAuthority)

	switchIxs := []solana.Instruction{onreInstruction("switch_onyc_buffer_to_per_mint", nil,
		solana.Meta(state).WRITE(), bossPayer, solana.Meta(managed), solana.Meta(mint).WRITE(),
		solana.Meta(mintAuthority), solana.Meta(multisigKey), tokenMeta, solana.Meta(pricer),
		solana.Meta(legacyBuffer).WRITE(), solana.Meta(legacyReserve).WRITE(), solana.Meta(legacyManagement).WRITE(),
		solana.Meta(legacyPerformance).WRITE(), solana.Meta(buffer).WRITE(), solana.Meta(reserveVault),
		solana.Meta(managementVault), solana.Meta(performanceVault), solana.Meta(reserve).WRITE(),
		solana.Meta(management).WRITE(), solana.Meta(performance).WRITE(), associatedToken, system)}

	programAccounts, err := client.GetProgramAccountsWithOpts(ctx, onreProgramID, &rpc.GetProgramAccountsOpts{Commitment: commitment})
	require.NoError(t, err)
	offerDiscriminator := sha256.Sum256([]byte("account:Offer"))
	redemptionDiscriminator := sha256.Sum256([]byte("account:RedemptionOffer"))
	var offers, redemptions []solana.PublicKey
	for _, account := range programAccounts {
		address, data := account.Pubkey, account.Account.Data.GetBinary()
		if len(data) < 8 {
			continue
		}
		switch [8]byte(data[:8]) {
		case [8]byte(offerDiscriminator[:8]):
			var offer forkLegacyOffer
			require.NoError(t, bin.NewBorshDecoder(data[8:]).Decode(&offer))
			if offer.TokenOut != mint && offer.TokenIn != mint {
				continue
			}
			offers = append(offers, address)
			switchIxs = append(switchIxs,
				onreInstruction("delete_all_offer_vectors", nil, solana.Meta(address).WRITE(),
					solana.Meta(offer.TokenIn), solana.Meta(offer.TokenOut), solana.Meta(state), bossSigner),
				onreInstruction("set_offer_disabled", []byte{1}, solana.Meta(address).WRITE(), solana.Meta(state), bossSigner))
		case [8]byte(redemptionDiscriminator[:8]):
			var offer forkLegacyRedemptionOffer
			require.NoError(t, bin.NewBorshDecoder(data[8:]).Decode(&offer))
			if offer.TokenIn != mint {
				continue
			}
			redemptions = append(redemptions, address)
			if offer.Requested.BigInt().Sign() != 0 {
				t.Logf("Bridge rehearsal leaves %s ONyc base units pending on legacy redemption offer %s", offer.Requested.DecimalString(), address)
			}
			switchIxs = append(switchIxs,
				onreInstruction("set_redemption_offer_disabled", []byte{1}, solana.Meta(address).WRITE(), solana.Meta(state), bossSigner))
		}
	}
	require.Contains(t, offers, source.MainOffer)
	require.NotEmpty(t, redemptions)
	readLegacyBalances := func() [3]uint64 {
		t.Helper()
		var balances [3]uint64
		for i, address := range []solana.PublicKey{legacyReserve, legacyManagement, legacyPerformance} {
			_, amount, err := tokens.TokenBalance(ctx, client, address, commitment)
			require.NoError(t, err)
			balances[i] = uint64(amount)
		}
		return balances
	}
	preSwitchSupply, preSwitchBalances := readMint().Supply, readLegacyBalances()
	forkProposal(t, env, "switch ONyc BUFFER and retire legacy ONyc offers atomically", switchIxs)

	var switched forkOnreState
	read(state, &switched)
	require.True(t, switched.PerMintBufferActive)
	for _, address := range offers {
		var offer forkLegacyOffer
		read(address, &offer)
		require.True(t, offer.Disabled, "legacy offer %s", address)
		require.Zero(t, offer.Vectors, "legacy offer vectors %s", address)
	}
	for _, address := range redemptions {
		var offer forkLegacyRedemptionOffer
		read(address, &offer)
		require.True(t, offer.Disabled, "legacy redemption offer %s", address)
	}
	var legacyAtSwitch legacyBufferPrefix
	read(legacyBuffer, &legacyAtSwitch)
	require.Greater(t, legacyAtSwitch.LastAccrualTimestamp, oldBuffer.LastAccrualTimestamp)
	finalAccrual, _, _ := expectedOnreAccrual(t, onreSnapshot{
		PreviousSupply: oldBuffer.PreviousSupply, LastAccrualTimestamp: oldBuffer.LastAccrualTimestamp,
		GrossAPR: oldBuffer.GrossAPR, PricingVectors: canonicalPricer.Vectors,
		ManagementFeeBPS: oldBuffer.ManagementFeeBPS, PerformanceFeeBPS: oldBuffer.PerformanceFeeBPS,
		HighWatermark: oldBuffer.HighWatermark, HighWatermarkEnabled: oldBuffer.HighWatermarkEnabled,
	}, legacyAtSwitch.LastAccrualTimestamp)
	postSwitchSupply := preSwitchSupply
	postSwitchBalances := readLegacyBalances()
	for i, amount := range finalAccrual {
		require.Equal(t, preSwitchBalances[i]+amount, postSwitchBalances[i], "legacy vault %d at BUFFER switch", i)
		postSwitchSupply += amount
	}
	require.Equal(t, postSwitchSupply, readMint().Supply, "ONyc supply after final legacy accrual")
	require.Equal(t, postSwitchSupply, legacyAtSwitch.PreviousSupply)
	t.Logf("Final legacy accrual %v, supply %d to %d", finalAccrual, preSwitchSupply, postSwitchSupply)
	var newBuffer struct {
		Mint, ReserveVault, ManagementVault, PerformanceVault solana.PublicKey
		PreviousSupply, HighWatermark                         uint64
		LastAccrualTimestamp                                  int64
		Settings                                              forkBufferSettings
	}
	read(buffer, &newBuffer)
	require.Equal(t, mint, newBuffer.Mint)
	require.Equal(t, reserveVault, newBuffer.ReserveVault)
	require.Equal(t, managementVault, newBuffer.ManagementVault)
	require.Equal(t, performanceVault, newBuffer.PerformanceVault)
	require.Equal(t, postSwitchSupply, newBuffer.PreviousSupply)
	require.Equal(t, legacyAtSwitch.LastAccrualTimestamp, newBuffer.LastAccrualTimestamp)
	require.Equal(t, legacyAtSwitch.HighWatermark, newBuffer.HighWatermark)
	require.Equal(t, forkBufferSettings{oldBuffer.GrossAPR, oldBuffer.ManagementFeeBPS,
		oldBuffer.PerformanceFeeBPS, oldBuffer.HighWatermarkEnabled}, newBuffer.Settings)

	forkProposal(t, env, "set the CCIP bridge settler", []solana.Instruction{
		onreInstruction("set_managed_token_bridge_settler", pool.PoolSigner.Bytes(),
			solana.Meta(managed).WRITE(), solana.Meta(state), bossSigner),
	})
	setAuthority, err := tokens.SetTokenMintAuthority(tokenProgram, multisigKey, mint, boss)
	require.NoError(t, err)
	forkProposal(t, env, "flip ONyc mint authority to the SPL multisig atomically", []solana.Instruction{
		onreInstruction("transfer_mint_authority_to_boss", nil,
			bossSigner, solana.Meta(state), solana.Meta(mint).WRITE(), solana.Meta(mintAuthority), tokenMeta),
		setAuthority,
		onreInstruction("enable_managed_token_mint_multisig", nil,
			solana.Meta(managed).WRITE(), solana.Meta(mint).WRITE(), solana.Meta(mintAuthority),
			solana.Meta(multisigKey), solana.Meta(state), bossSigner, tokenMeta),
	})

	var managedConfig struct {
		Mint                                 solana.PublicKey
		Decimals                             uint8
		Enabled                              bool
		MaxSupply, MaxMintAmount             uint64
		Bump                                 uint8
		MarketStats, Multisig, BridgeSettler solana.PublicKey
	}
	read(managed, &managedConfig)
	require.Equal(t, mint, managedConfig.Mint)
	require.EqualValues(t, onreMintDecimals, managedConfig.Decimals)
	require.True(t, managedConfig.Enabled)
	require.Equal(t, source.MaxSupply, managedConfig.MaxSupply)
	require.Equal(t, source.MaxMintAmount, managedConfig.MaxMintAmount)
	require.Equal(t, stats, managedConfig.MarketStats)
	require.Equal(t, multisigKey, managedConfig.Multisig)
	require.Equal(t, pool.PoolSigner, managedConfig.BridgeSettler)
	require.Equal(t, multisigKey, *readMint().MintAuthority)

	adminPayer := solana.Meta(admin.PublicKey()).SIGNER().WRITE()
	userATAIx, userATA, err := tokens.CreateAssociatedTokenAccount(tokenProgram, mint, testutils.User.PublicKey(), admin.PublicKey())
	require.NoError(t, err)
	testutils.SendAndConfirm(ctx, t, client, []solana.Instruction{
		userATAIx,
		onreInstruction("refresh_managed_token_market_stats", nil,
			solana.Meta(state), solana.Meta(managed), solana.Meta(mint), solana.Meta(pricer),
			solana.Meta(stats).WRITE(), solana.Meta(legacyStats).WRITE(), solana.Meta(exclusions), adminPayer, system),
	}, admin, commitment)

	fixture := &onreFixture{
		Mint: mint, MintMultisig: multisigKey, UserTokenAccount: userATA,
		Buffer: buffer, Reserve: reserve, MarketStats: stats, legacyStats: legacyStats,
		supplyExclusions: exclusions,
		Extras: solana.AccountMetaSlice{
			solana.Meta(onreProgramID), solana.Meta(state), solana.Meta(managed), solana.Meta(mint).WRITE(),
			solana.Meta(mintAuthority), solana.Meta(multisigKey), tokenMeta, solana.Meta(buffer).WRITE(), solana.Meta(pricer),
			solana.Meta(reserve).WRITE(), solana.Meta(management).WRITE(), solana.Meta(performance).WRITE(),
			solana.Meta(stats).WRITE(), solana.Meta(legacyStats).WRITE(), solana.Meta(exclusions),
		},
	}
	var migratedExclusions struct {
		Mint          solana.PublicKey
		TokenAccounts [20]solana.PublicKey
		Count         uint8
		Amount        uint64
	}
	read(exclusions, &migratedExclusions)
	require.Equal(t, mint, migratedExclusions.Mint)
	require.EqualValues(t, len(excluded), migratedExclusions.Count)
	require.Equal(t, excluded, migratedExclusions.TokenAccounts[:migratedExclusions.Count])
	var legacyCache struct{ Amount uint64 }
	read(legacyExclusions, &legacyCache)
	require.Equal(t, excludedAmount, migratedExclusions.Amount)
	require.Equal(t, excludedAmount, legacyCache.Amount)
	start := fixture.snapshot(t, ctx, client)
	require.Zero(t, start.UserBalance)
	require.Equal(t, start.Supply, start.PreviousSupply)
	require.GreaterOrEqual(t, start.Supply, excludedAmount)
	require.Equal(t, start.Supply-excludedAmount, start.MarketStats.CirculatingSupply)
	require.Equal(t, start.MarketStats, start.LegacyMarketStats)
	return fixture
}

// Opt-in local policy to exercise all three mint destinations during bridge accrual.
func configureForkBridgeAccrual(t *testing.T, env *testutils.TestEnv, fixture *onreFixture) {
	t.Helper()
	settings := forkBufferSettings{GrossAPR: 200_000, ManagementFeeBPS: 100, PerformanceFeeBPS: 1000}
	// Settlement accounts share the settings layout, with the vault signer before stats.
	accounts := append(solana.AccountMetaSlice{}, fixture.Extras[1:12]...)
	accounts = append(accounts, solana.Meta(forkBoss()).SIGNER())
	accounts = append(accounts, fixture.Extras[12:]...)
	forkProposal(t, env, "set the local bridge accrual test policy", []solana.Instruction{
		onreInstruction("set_managed_token_buffer_settings", testutils.MustMarshalBorsh(t, settings), accounts...),
	})
}

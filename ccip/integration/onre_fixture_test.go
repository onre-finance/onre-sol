package contracts

import (
	"context"
	"crypto/sha256"
	"testing"

	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/gagliardetto/solana-go/sysvar"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

var onreProgramID = solana.MustPublicKeyFromBase58("onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe")

const (
	onreMintDecimals     = 9
	onreInitialUserFunds = uint64(1_000_000_000_000)
	onreExcludedFunds    = uint64(2_000_000_000)
	onreGrossAPR         = uint64(1_000_000)
)

type onreFixture struct {
	Mint, MintMultisig, UserTokenAccount solana.PublicKey
	Buffer, Reserve, MarketStats         solana.PublicKey
	Extras                               solana.AccountMetaSlice
	legacyStats, supplyExclusions        solana.PublicKey
	mainnet, expectFeeAccrual            bool
	registryAuthority                    solana.PublicKey
	configureRegistry                    func([]solana.Instruction)
}

func newOnreFixture(t *testing.T, ctx context.Context, client *rpc.Client, payer, mint solana.PrivateKey, pool tokens.TokenPool, userFunds uint64) *onreFixture {
	t.Helper()
	admin := testutils.Admin
	boss := admin.PublicKey()
	bossSigner := solana.Meta(boss).SIGNER()
	bossPayer := solana.Meta(boss).SIGNER().WRITE()
	system := solana.Meta(solana.SystemProgramID)
	tokenProgram := solana.TokenProgramID
	mintKey := mint.PublicKey()
	require.Equal(t, mintKey, pool.Mint)
	require.Equal(t, tokenProgram, pool.Program)
	send := func(ixs []solana.Instruction, signers ...solana.PrivateKey) {
		t.Helper()
		testutils.SendAndConfirm(ctx, t, client, ixs, admin, config.DefaultCommitment, common.AddSigners(signers...))
	}
	pda := func(seed string, rest ...[]byte) solana.PublicKey {
		t.Helper()
		key, _, err := solana.FindProgramAddress(append([][]byte{[]byte(seed)}, rest...), onreProgramID)
		require.NoError(t, err)
		return key
	}
	ata := func(owner solana.PublicKey) (solana.Instruction, solana.PublicKey) {
		t.Helper()
		ix, address, err := tokens.CreateAssociatedTokenAccount(tokenProgram, mintKey, owner, boss)
		require.NoError(t, err)
		return ix, address
	}

	// Use the bridged mint as ONyc and a second mint as the legacy offer's input.
	asset := solana.NewWallet()
	assetIxs, err := tokens.CreateToken(ctx, tokenProgram, asset.PublicKey(), boss, onreMintDecimals, client, config.DefaultCommitment)
	require.NoError(t, err)
	mintIxs, err := tokens.CreateToken(ctx, tokenProgram, mintKey, boss, onreMintDecimals, client, config.DefaultCommitment)
	require.NoError(t, err)
	userAtaIx, userAta := ata(payer.PublicKey())
	excludedAtaIx, excludedAta := ata(boss)
	userFunding, err := tokens.MintTo(userFunds, tokenProgram, mintKey, userAta, boss)
	require.NoError(t, err)
	excludedFunding, err := tokens.MintTo(onreExcludedFunds, tokenProgram, mintKey, excludedAta, boss)
	require.NoError(t, err)
	send(append(mintIxs, userAtaIx, excludedAtaIx, userFunding, excludedFunding), mint)

	state := pda("state")
	mintAuthority := pda("mint_authority")
	offerAuthority := pda("offer_vault_authority")
	programData, _, err := solana.FindProgramAddress([][]byte{onreProgramID.Bytes()}, solana.BPFLoaderUpgradeableProgramID)
	require.NoError(t, err)
	send(append(assetIxs, onreInstruction("initialize", nil,
		solana.Meta(state).WRITE(), solana.Meta(mintAuthority).WRITE(),
		solana.Meta(offerAuthority).WRITE(), bossPayer,
		solana.Meta(onreProgramID), solana.Meta(programData), solana.Meta(mintKey), system,
	)), asset.PrivateKey)

	managed := pda("managed_token", mintKey.Bytes())
	// The canonical USD Pricer uses denomination 0 and instance 0.
	pricer := pda("pricer", mintKey.Bytes(), []byte{0}, make([]byte, 8))
	stats := pda("market_stats", mintKey.Bytes())
	legacyStats := pda("market_stats")
	exclusions := pda("supply_exclusions", mintKey.Bytes())
	legacyExclusions := pda("circ_supply_excl_balance")
	send([]solana.Instruction{
		onreInstruction("register_managed_token", nil,
			solana.Meta(mintKey), solana.Meta(managed).WRITE(), solana.Meta(state), bossPayer, system),
		onreInstruction("create_pricer", make([]byte, 9),
			solana.Meta(managed), solana.Meta(pricer).WRITE(), solana.Meta(state), bossPayer, system),
		onreInstruction("initialize_managed_token_market_stats", nil,
			solana.Meta(managed).WRITE(), solana.Meta(stats).WRITE(), solana.Meta(state), bossPayer, system),
		onreInstruction("set_managed_token_supply_exclusions", nil,
			solana.Meta(managed), solana.Meta(mintKey), solana.Meta(exclusions).WRITE(),
			solana.Meta(legacyExclusions).WRITE(), solana.Meta(state), bossPayer, system, solana.Meta(excludedAta)),
	})

	associatedToken := solana.Meta(solana.SPLAssociatedTokenAccountProgramID)
	token := solana.Meta(tokenProgram)
	ataFor := func(mint, owner solana.PublicKey) solana.PublicKey {
		t.Helper()
		address, _, err := tokens.FindAssociatedTokenAddress(tokenProgram, mint, owner)
		require.NoError(t, err)
		return address
	}
	mainOffer := pda("offer", asset.PublicKey().Bytes(), mintKey.Bytes())
	clock, err := onreClock(ctx, client)
	require.NoError(t, err)
	// A missing explicit start activates this flat $1 quote at execution time.
	vector := struct {
		BaseTime, BasePrice, APR, PriceFixDuration uint64
	}{BaseTime: uint64(clock), BasePrice: 1_000_000_000, PriceFixDuration: 86_400}
	send([]solana.Instruction{
		onreInstruction("make_offer", make([]byte, 4),
			solana.Meta(offerAuthority), solana.Meta(asset.PublicKey()), token,
			solana.Meta(ataFor(asset.PublicKey(), offerAuthority)).WRITE(), solana.Meta(mintKey),
			solana.Meta(mainOffer).WRITE(), solana.Meta(state), bossPayer, associatedToken, system),
		onreInstruction("add_offer_vector", append([]byte{0}, testutils.MustMarshalBorsh(t, vector)...),
			solana.Meta(mainOffer).WRITE(), solana.Meta(asset.PublicKey()), solana.Meta(mintKey), solana.Meta(state), bossSigner),
		onreInstruction("set_main_offer", nil, solana.Meta(state).WRITE(), bossSigner, solana.Meta(mainOffer)),
		onreInstruction("sync_onyc_pricer_from_main_offer", nil,
			solana.Meta(pricer).WRITE(), solana.Meta(mainOffer), solana.Meta(state), bossSigner),
	})

	legacyBuffer := pda("buffer_state")
	legacyReserveVault := pda("reserve_vault_authority")
	legacyManagementVault := pda("configurable_vault", []byte("management_fee"))
	legacyPerformanceVault := pda("configurable_vault", []byte("performance_fee"))
	legacyReserve := ataFor(mintKey, legacyReserveVault)
	legacyManagement := ataFor(mintKey, legacyManagementVault)
	legacyPerformance := ataFor(mintKey, legacyPerformanceVault)
	send([]solana.Instruction{
		onreInstruction("initialize_buffer", nil,
			solana.Meta(state), solana.Meta(legacyBuffer).WRITE(), solana.Meta(legacyReserveVault).WRITE(),
			solana.Meta(legacyManagementVault).WRITE(), solana.Meta(legacyPerformanceVault).WRITE(), bossPayer,
			solana.Meta(mintKey), solana.Meta(mainOffer), solana.Meta(legacyReserve).WRITE(),
			solana.Meta(legacyManagement).WRITE(), solana.Meta(legacyPerformance).WRITE(), token, associatedToken, system),
		onreInstruction("transfer_mint_authority_to_program", nil,
			bossSigner, solana.Meta(state), solana.Meta(mintKey).WRITE(), solana.Meta(mintAuthority), token),
	})

	buffer := pda("buffer", mintKey.Bytes())
	reserveVault := pda("buffer_reserve", mintKey.Bytes())
	managementVault := pda("buffer_management", mintKey.Bytes())
	performanceVault := pda("buffer_performance", mintKey.Bytes())
	reserve := ataFor(mintKey, reserveVault)
	management := ataFor(mintKey, managementVault)
	performance := ataFor(mintKey, performanceVault)
	send([]solana.Instruction{
		onreInstruction("initialize_managed_token_buffer", nil,
			solana.Meta(managed), solana.Meta(mintKey), solana.Meta(pricer),
			solana.Meta(buffer).WRITE(), solana.Meta(reserveVault).WRITE(), solana.Meta(managementVault).WRITE(),
			solana.Meta(performanceVault).WRITE(), solana.Meta(state), bossPayer, system),
		onreInstruction("switch_onyc_buffer_to_per_mint", nil,
			solana.Meta(state).WRITE(), bossPayer, solana.Meta(managed), solana.Meta(mintKey).WRITE(),
			solana.Meta(mintAuthority), solana.Meta(onreProgramID), token, solana.Meta(pricer),
			solana.Meta(legacyBuffer).WRITE(), solana.Meta(legacyReserve).WRITE(), solana.Meta(legacyManagement).WRITE(),
			solana.Meta(legacyPerformance).WRITE(), solana.Meta(buffer).WRITE(), solana.Meta(reserveVault),
			solana.Meta(managementVault), solana.Meta(performanceVault), solana.Meta(reserve).WRITE(),
			solana.Meta(management).WRITE(), solana.Meta(performance).WRITE(), associatedToken, system),
		onreInstruction("refresh_managed_token_market_stats", nil,
			solana.Meta(state), solana.Meta(managed), solana.Meta(mintKey), solana.Meta(pricer),
			solana.Meta(stats).WRITE(), solana.Meta(legacyStats).WRITE(), solana.Meta(exclusions), bossPayer, system),
	})

	multisig := solana.NewWallet()
	multisigIxs, err := tokens.CreateMultisig(ctx, boss, tokenProgram, multisig.PublicKey(), 1,
		[]solana.PublicKey{mintAuthority, pool.PoolSigner}, client, config.DefaultCommitment)
	require.NoError(t, err)
	setAuthority, err := tokens.SetTokenMintAuthority(tokenProgram, multisig.PublicKey(), mintKey, boss)
	require.NoError(t, err)
	send(append(multisigIxs,
		onreInstruction("transfer_mint_authority_to_boss", nil,
			bossSigner, solana.Meta(state), solana.Meta(mintKey).WRITE(), solana.Meta(mintAuthority), token),
		setAuthority,
		onreInstruction("enable_managed_token_mint_multisig", nil,
			solana.Meta(managed).WRITE(), solana.Meta(mintKey).WRITE(), solana.Meta(mintAuthority),
			solana.Meta(multisig.PublicKey()), solana.Meta(state), bossSigner, solana.Meta(tokenProgram)),
		onreInstruction("set_managed_token_bridge_settler", pool.PoolSigner.Bytes(),
			solana.Meta(managed).WRITE(), solana.Meta(state), bossSigner),
	), multisig.PrivateKey)

	bufferAccounts := solana.AccountMetaSlice{
		solana.Meta(state), solana.Meta(managed), solana.Meta(mintKey).WRITE(),
		solana.Meta(mintAuthority), solana.Meta(multisig.PublicKey()), solana.Meta(tokenProgram),
		solana.Meta(buffer).WRITE(), solana.Meta(pricer), solana.Meta(reserve).WRITE(),
		solana.Meta(management).WRITE(), solana.Meta(performance).WRITE(),
	}
	reportAccounts := solana.AccountMetaSlice{
		solana.Meta(stats).WRITE(), solana.Meta(legacyStats).WRITE(), solana.Meta(exclusions),
	}
	// The preceding accounts are shared by settlement and settings; their position
	// relative to the signer differs.
	settingsAccounts := append(append(solana.AccountMetaSlice{}, bufferAccounts...), bossSigner)
	settingsAccounts = append(settingsAccounts, reportAccounts...)
	settings := struct {
		GrossAPR             uint64
		ManagementFeeBPS     uint16
		PerformanceFeeBPS    uint16
		HighWatermarkEnabled bool
	}{GrossAPR: onreGrossAPR, HighWatermarkEnabled: true}
	send([]solana.Instruction{onreInstruction("set_managed_token_buffer_settings",
		testutils.MustMarshalBorsh(t, settings), settingsAccounts...)})

	extras := append(solana.AccountMetaSlice{solana.Meta(onreProgramID)}, bufferAccounts...)
	extras = append(extras, reportAccounts...)
	require.Len(t, extras, 15)
	return &onreFixture{
		Mint: mintKey, MintMultisig: multisig.PublicKey(), UserTokenAccount: userAta,
		Buffer: buffer, Reserve: reserve, MarketStats: stats, legacyStats: legacyStats,
		supplyExclusions: exclusions, Extras: extras,
	}
}

func onreInstruction(name string, args []byte, accounts ...*solana.AccountMeta) solana.Instruction {
	discriminator := sha256.Sum256([]byte("global:" + name))
	return solana.NewInstruction(onreProgramID, accounts, append(discriminator[:8:8], args...))
}

func onreClock(ctx context.Context, client *rpc.Client) (int64, error) {
	account, err := client.GetAccountInfoWithOpts(ctx, solana.SysVarClockPubkey,
		&rpc.GetAccountInfoOpts{Commitment: config.DefaultCommitment})
	if err != nil {
		return 0, err
	}
	clock, err := sysvar.DecodeClock(account.Value.Data.GetBinary())
	if err != nil {
		return 0, err
	}
	return clock.UnixTimestamp, nil
}

type onrePricingVector struct {
	StartTime, BaseTime, BasePrice, APR, PriceFixDuration uint64
}

type onreMarketStats struct {
	APY, CirculatingSupply, NAV uint64
	NAVAdjustment               int64
	TVL                         uint64
	LastUpdatedAt               int64
	LastUpdatedSlot             uint64
}

type onreSnapshot struct {
	Supply, UserBalance, PreviousSupply         uint64
	BufferBalances                              [3]uint64
	BufferTokenAccounts                         [3]solana.PublicKey
	GrossAPR, HighWatermark                     uint64
	ManagementFeeBPS, PerformanceFeeBPS         uint16
	HighWatermarkEnabled                        bool
	LastAccrualTimestamp                        int64
	PricingVectors                              [10]onrePricingVector
	MarketStats, LegacyMarketStats              onreMarketStats
	ExcludedSupply, ExcludedTokenAccountBalance uint64
}

func (f *onreFixture) snapshot(t *testing.T, ctx context.Context, client *rpc.Client) onreSnapshot {
	t.Helper()
	commitment := config.DefaultCommitment
	decimals, supply, err := tokens.TokenSupply(ctx, client, f.Mint, commitment)
	require.NoError(t, err)
	require.EqualValues(t, onreMintDecimals, decimals)
	_, user, err := tokens.TokenBalance(ctx, client, f.UserTokenAccount, commitment)
	require.NoError(t, err)

	// Decode the Borsh prefix of each Anchor account through the fields under test.
	var buffer struct {
		Mint, ReserveVault, ManagementVault, PerformanceVault solana.PublicKey
		PreviousSupply, HighWatermark                         uint64
		LastAccrualTimestamp                                  int64
		GrossAPR                                              uint64
		ManagementFeeBPS, PerformanceFeeBPS                   uint16
		HighWatermarkEnabled                                  bool
	}
	require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, client, f.Buffer, commitment, &buffer))
	require.Equal(t, f.Mint, buffer.Mint)
	snapshot := onreSnapshot{
		Supply: uint64(supply), UserBalance: uint64(user), PreviousSupply: buffer.PreviousSupply,
		HighWatermark: buffer.HighWatermark, LastAccrualTimestamp: buffer.LastAccrualTimestamp,
		GrossAPR: buffer.GrossAPR, ManagementFeeBPS: buffer.ManagementFeeBPS,
		PerformanceFeeBPS: buffer.PerformanceFeeBPS, HighWatermarkEnabled: buffer.HighWatermarkEnabled,
	}
	for i, vault := range [3]solana.PublicKey{buffer.ReserveVault, buffer.ManagementVault, buffer.PerformanceVault} {
		ata, _, err := tokens.FindAssociatedTokenAddress(solana.TokenProgramID, f.Mint, vault)
		require.NoError(t, err)
		_, balance, err := tokens.TokenBalance(ctx, client, ata, commitment)
		require.NoError(t, err)
		snapshot.BufferTokenAccounts[i] = ata
		snapshot.BufferBalances[i] = uint64(balance)
	}
	require.Equal(t, f.Reserve, snapshot.BufferTokenAccounts[0])
	pricerAddress, _, err := solana.FindProgramAddress([][]byte{[]byte("pricer"), f.Mint.Bytes(), {0}, make([]byte, 8)}, onreProgramID)
	require.NoError(t, err)
	var pricer struct {
		InstanceID   uint64
		Mint         solana.PublicKey
		Denomination uint8
		Vectors      [10]onrePricingVector
	}
	require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, client, pricerAddress, commitment, &pricer))
	require.Equal(t, f.Mint, pricer.Mint)
	require.Zero(t, pricer.InstanceID)
	require.Zero(t, pricer.Denomination)
	snapshot.PricingVectors = pricer.Vectors
	require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, client, f.MarketStats, commitment, &snapshot.MarketStats))
	require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, client, f.legacyStats, commitment, &snapshot.LegacyMarketStats))
	var exclusions struct {
		Mint           solana.PublicKey
		TokenAccounts  [20]solana.PublicKey
		Count          uint8
		ExcludedAmount uint64
	}
	require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, client, f.supplyExclusions, commitment, &exclusions))
	require.Equal(t, f.Mint, exclusions.Mint)
	require.LessOrEqual(t, int(exclusions.Count), len(exclusions.TokenAccounts))
	snapshot.ExcludedSupply = exclusions.ExcludedAmount
	for _, account := range exclusions.TokenAccounts[:exclusions.Count] {
		_, balance, err := tokens.TokenBalance(ctx, client, account, commitment)
		require.NoError(t, err)
		snapshot.ExcludedTokenAccountBalance += uint64(balance)
	}
	return snapshot
}

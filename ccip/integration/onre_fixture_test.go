package contracts

import (
	"context"
	"crypto/sha256"
	"slices"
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

// Scales and limits of onreapp (programs/onreapp/src/constants.rs and instructions/buffer/state.rs).
const (
	onreMintDecimals = 9
	onrePriceScale   = 1_000_000_000 // Prices and NAV have 9 decimals.
	onreAPRScale     = 1_000_000     // Annual rates have 6 decimals: 1_000_000 is 100%.
	onreBasisPoints  = 10_000        // 100% in basis points.

	onreAPRPerBasisPoint = onreAPRScale / onreBasisPoints

	onreSecondsPerDay  = 86_400
	onreDaysPerYear    = 365
	onreSecondsPerYear = onreDaysPerYear * onreSecondsPerDay
	onreMaxVectors     = 10 // MAX_VECTORS
	onreMaxExclusions  = 20 // MAX_CIRCULATING_SUPPLY_EXCLUDED_ACCOUNTS
)

// Settings of the synthetic fixture.
const (
	onreInitialUserFunds = uint64(1_000_000_000_000)
	onreExcludedFunds    = uint64(2_000_000_000)
	onreGrossAPR         = uint64(onreAPRScale)
)

// Either member of the mint multisig, the onreapp PDA or the pool signer, can mint alone.
const onreMintMultisigThreshold = 1

// onreapp PDA seeds (constants.rs and model/seeds.rs).
const (
	onreSeedState              = "state"
	onreSeedMintAuthority      = "mint_authority"
	onreSeedOfferAuthority     = "offer_vault_authority"
	onreSeedOffer              = "offer"
	onreSeedManagedToken       = "managed_token"
	onreSeedPricer             = "pricer"
	onreSeedMarketStats        = "market_stats" // With the mint per token, without it the legacy ONyc singleton.
	onreSeedExclusions         = "supply_exclusions"
	onreSeedLegacyExcluded     = "circ_supply_excl_balance"
	onreSeedLegacyExcludedList = "circ_supply_excl_accounts"

	onreSeedBuffer            = "buffer"
	onreSeedBufferReserve     = "buffer_reserve"
	onreSeedBufferManagement  = "buffer_management"
	onreSeedBufferPerformance = "buffer_performance"

	onreSeedLegacyBuffer        = "buffer_state"
	onreSeedLegacyReserve       = "reserve_vault_authority"
	onreSeedLegacyFeeVault      = "configurable_vault"
	onreSeedLegacyManagementFee = "management_fee"
	onreSeedLegacyPerformance   = "performance_fee"
)

const (
	// Anchor prefixes instruction data and account data with an 8-byte discriminator.
	anchorDiscriminatorBytes = 8
	// Borsh encodes an absent Option as a zero byte.
	borshNone = byte(0)
	// PricingDenomination::Usd (model/pricer.rs).
	onreDenominationUSD = byte(0)
)

// Instance 0 is a mint's canonical Pricer, the one BUFFER and market stats read. It is a
// little-endian u64 in both the PDA seeds and the instruction arguments.
var onreCanonicalPricerInstance = make([]byte, 8)

// Positions in the settlement accounts that the pool's lookup table appends to the
// upstream entries (see "Pool lookup table" in ccip/README.md).
const (
	onreExtrasProgram     = 0  // The onreapp program marks the start of the run.
	onreExtrasBuffer      = 1  // ManagedBufferAccounts
	onreExtrasMarketStats = 12 // market_stats, legacy_market_stats and supply_exclusions
	onreExtrasCount       = 15
)

// The types below mirror onreapp accounts through the last field the tests read.
// Borsh decoding ignores the bytes that follow.

// onrePricingVector mirrors PricingVector (model/pricer.rs) and OfferVector
// (instructions/offer/offer_state.rs), which share one layout.
type onrePricingVector struct {
	StartTime, BaseTime, BasePrice, APR, PriceFixDuration uint64
}

// onrePricer mirrors Pricer (model/pricer.rs).
type onrePricer struct {
	InstanceID   uint64
	Mint         solana.PublicKey
	Denomination uint8
	Vectors      [onreMaxVectors]onrePricingVector
	Enabled      bool
}

// onreMarketStats mirrors MarketStats (state.rs).
type onreMarketStats struct {
	APY, CirculatingSupply, NAV uint64
	NAVAdjustment               int64
	TVL                         uint64
	LastUpdatedAt               int64
	LastUpdatedSlot             uint64
}

// onreBufferSettings mirrors BufferSettings (model/buffer.rs).
type onreBufferSettings struct {
	GrossAPR                            uint64
	ManagementFeeBPS, PerformanceFeeBPS uint16
	HighWatermarkEnabled                bool
}

// onreBufferState mirrors ManagedTokenBufferState (model/buffer.rs), whose settings fields
// follow each other in the order of BufferSettings.
type onreBufferState struct {
	Mint, ReserveVault, ManagementVault, PerformanceVault solana.PublicKey
	PreviousSupply, HighWatermark                         uint64
	LastAccrualTimestamp                                  int64
	Settings                                              onreBufferSettings
}

// onreSupplyExclusions mirrors ManagedTokenSupplyExclusions (model/supply_exclusions.rs).
type onreSupplyExclusions struct {
	Mint          solana.PublicKey
	TokenAccounts [onreMaxExclusions]solana.PublicKey
	Count         uint8
	Amount        uint64
}

// onreBufferAccounts are the accounts of one BUFFER: its state, the vault authorities
// and their token accounts.
type onreBufferAccounts struct {
	State                                           solana.PublicKey
	ReserveVault, ManagementVault, PerformanceVault solana.PublicKey
	Reserve, Management, Performance                solana.PublicKey
}

// onreAccounts are the onreapp accounts of one managed mint. Its methods build the
// instructions that both the synthetic fixture and the mainnet migration send.
type onreAccounts struct {
	Boss, Mint                               solana.PublicKey
	State, MintAuthority                     solana.PublicKey
	Managed, Pricer, MarketStats, Exclusions solana.PublicKey
	LegacyMarketStats, LegacyExclusions      solana.PublicKey
	Buffer, LegacyBuffer                     onreBufferAccounts
}

func newOnreAccounts(t *testing.T, boss, mint solana.PublicKey) onreAccounts {
	t.Helper()
	buffer := func(state, reserve, management, performance solana.PublicKey) onreBufferAccounts {
		t.Helper()
		return onreBufferAccounts{
			State: state, ReserveVault: reserve, ManagementVault: management, PerformanceVault: performance,
			Reserve:     onreTokenAccount(t, mint, reserve),
			Management:  onreTokenAccount(t, mint, management),
			Performance: onreTokenAccount(t, mint, performance),
		}
	}
	return onreAccounts{
		Boss: boss, Mint: mint,
		State:             onrePDA(t, onreSeedState),
		MintAuthority:     onrePDA(t, onreSeedMintAuthority),
		Managed:           onrePDA(t, onreSeedManagedToken, mint.Bytes()),
		Pricer:            onrePDA(t, onreSeedPricer, mint.Bytes(), []byte{onreDenominationUSD}, onreCanonicalPricerInstance),
		MarketStats:       onrePDA(t, onreSeedMarketStats, mint.Bytes()),
		Exclusions:        onrePDA(t, onreSeedExclusions, mint.Bytes()),
		LegacyMarketStats: onrePDA(t, onreSeedMarketStats),
		LegacyExclusions:  onrePDA(t, onreSeedLegacyExcluded),
		Buffer: buffer(
			onrePDA(t, onreSeedBuffer, mint.Bytes()),
			onrePDA(t, onreSeedBufferReserve, mint.Bytes()),
			onrePDA(t, onreSeedBufferManagement, mint.Bytes()),
			onrePDA(t, onreSeedBufferPerformance, mint.Bytes())),
		LegacyBuffer: buffer(
			onrePDA(t, onreSeedLegacyBuffer),
			onrePDA(t, onreSeedLegacyReserve),
			onrePDA(t, onreSeedLegacyFeeVault, []byte(onreSeedLegacyManagementFee)),
			onrePDA(t, onreSeedLegacyFeeVault, []byte(onreSeedLegacyPerformance))),
	}
}

func (a onreAccounts) bossSigner() *solana.AccountMeta { return solana.Meta(a.Boss).SIGNER() }
func (a onreAccounts) bossPayer() *solana.AccountMeta  { return solana.Meta(a.Boss).SIGNER().WRITE() }

func (a onreAccounts) registerManagedToken() solana.Instruction {
	return onreInstruction("register_managed_token", nil,
		solana.Meta(a.Mint), solana.Meta(a.Managed).WRITE(), solana.Meta(a.State), a.bossPayer(), solana.Meta(solana.SystemProgramID))
}

func (a onreAccounts) createCanonicalPricer() solana.Instruction {
	return onreInstruction("create_pricer", slices.Concat(onreCanonicalPricerInstance, []byte{onreDenominationUSD}),
		solana.Meta(a.Managed), solana.Meta(a.Pricer).WRITE(), solana.Meta(a.State), a.bossPayer(), solana.Meta(solana.SystemProgramID))
}

func (a onreAccounts) syncPricer(mainOffer solana.PublicKey) solana.Instruction {
	return onreInstruction("sync_onyc_pricer_from_main_offer", nil,
		solana.Meta(a.Pricer).WRITE(), solana.Meta(mainOffer), solana.Meta(a.State), a.bossSigner())
}

func (a onreAccounts) initializeMarketStats() solana.Instruction {
	return onreInstruction("initialize_managed_token_market_stats", nil,
		solana.Meta(a.Managed).WRITE(), solana.Meta(a.MarketStats).WRITE(), solana.Meta(a.State), a.bossPayer(), solana.Meta(solana.SystemProgramID))
}

func (a onreAccounts) setSupplyExclusions(excluded ...solana.PublicKey) solana.Instruction {
	accounts := solana.AccountMetaSlice{
		solana.Meta(a.Managed), solana.Meta(a.Mint), solana.Meta(a.Exclusions).WRITE(),
		solana.Meta(a.LegacyExclusions).WRITE(), solana.Meta(a.State), a.bossPayer(), solana.Meta(solana.SystemProgramID),
	}
	for _, account := range excluded {
		accounts = append(accounts, solana.Meta(account))
	}
	return onreInstruction("set_managed_token_supply_exclusions", nil, accounts...)
}

func (a onreAccounts) initializePerMintBuffer() solana.Instruction {
	return onreInstruction("initialize_managed_token_buffer", nil,
		solana.Meta(a.Managed), solana.Meta(a.Mint), solana.Meta(a.Pricer), solana.Meta(a.Buffer.State).WRITE(),
		solana.Meta(a.Buffer.ReserveVault).WRITE(), solana.Meta(a.Buffer.ManagementVault).WRITE(), solana.Meta(a.Buffer.PerformanceVault).WRITE(),
		solana.Meta(a.State), a.bossPayer(), solana.Meta(solana.SystemProgramID))
}

// switchBuffer takes the mint multisig, or the onreapp program itself when there is none yet,
// which is how Anchor encodes an absent optional account.
func (a onreAccounts) switchBuffer(mintMultisig solana.PublicKey) solana.Instruction {
	return onreInstruction("switch_onyc_buffer_to_per_mint", nil,
		solana.Meta(a.State).WRITE(), a.bossPayer(), solana.Meta(a.Managed), solana.Meta(a.Mint).WRITE(),
		solana.Meta(a.MintAuthority), solana.Meta(mintMultisig), solana.Meta(solana.TokenProgramID), solana.Meta(a.Pricer),
		solana.Meta(a.LegacyBuffer.State).WRITE(), solana.Meta(a.LegacyBuffer.Reserve).WRITE(), solana.Meta(a.LegacyBuffer.Management).WRITE(),
		solana.Meta(a.LegacyBuffer.Performance).WRITE(), solana.Meta(a.Buffer.State).WRITE(), solana.Meta(a.Buffer.ReserveVault),
		solana.Meta(a.Buffer.ManagementVault), solana.Meta(a.Buffer.PerformanceVault), solana.Meta(a.Buffer.Reserve).WRITE(),
		solana.Meta(a.Buffer.Management).WRITE(), solana.Meta(a.Buffer.Performance).WRITE(),
		solana.Meta(solana.SPLAssociatedTokenAccountProgramID), solana.Meta(solana.SystemProgramID))
}

func (a onreAccounts) refreshMarketStats(payer solana.PublicKey) solana.Instruction {
	return onreInstruction("refresh_managed_token_market_stats", nil,
		solana.Meta(a.State), solana.Meta(a.Managed), solana.Meta(a.Mint), solana.Meta(a.Pricer),
		solana.Meta(a.MarketStats).WRITE(), solana.Meta(a.LegacyMarketStats).WRITE(), solana.Meta(a.Exclusions),
		solana.Meta(payer).SIGNER().WRITE(), solana.Meta(solana.SystemProgramID))
}

func (a onreAccounts) setBridgeSettler(settler solana.PublicKey) solana.Instruction {
	return onreInstruction("set_managed_token_bridge_settler", settler.Bytes(),
		solana.Meta(a.Managed).WRITE(), solana.Meta(a.State), a.bossSigner())
}

// moveMintAuthority hands the mint from the onreapp PDA through the boss to the multisig.
// The mint has no program minter in between, so callers send all three at once.
func (a onreAccounts) moveMintAuthority(t *testing.T, mintMultisig solana.PublicKey) []solana.Instruction {
	t.Helper()
	setAuthority, err := tokens.SetTokenMintAuthority(solana.TokenProgramID, mintMultisig, a.Mint, a.Boss)
	require.NoError(t, err)
	return []solana.Instruction{
		onreInstruction("transfer_mint_authority_to_boss", nil,
			a.bossSigner(), solana.Meta(a.State), solana.Meta(a.Mint).WRITE(), solana.Meta(a.MintAuthority), solana.Meta(solana.TokenProgramID)),
		setAuthority,
		onreInstruction("enable_managed_token_mint_multisig", nil,
			solana.Meta(a.Managed).WRITE(), solana.Meta(a.Mint).WRITE(), solana.Meta(a.MintAuthority),
			solana.Meta(mintMultisig), solana.Meta(a.State), a.bossSigner(), solana.Meta(solana.TokenProgramID)),
	}
}

// settlementExtras is the run of accounts the pool forwards to onreapp when it settles.
func (a onreAccounts) settlementExtras(mintMultisig solana.PublicKey) solana.AccountMetaSlice {
	return solana.AccountMetaSlice{
		solana.Meta(onreProgramID),
		solana.Meta(a.State), solana.Meta(a.Managed), solana.Meta(a.Mint).WRITE(),
		solana.Meta(a.MintAuthority), solana.Meta(mintMultisig), solana.Meta(solana.TokenProgramID),
		solana.Meta(a.Buffer.State).WRITE(), solana.Meta(a.Pricer), solana.Meta(a.Buffer.Reserve).WRITE(),
		solana.Meta(a.Buffer.Management).WRITE(), solana.Meta(a.Buffer.Performance).WRITE(),
		solana.Meta(a.MarketStats).WRITE(), solana.Meta(a.LegacyMarketStats).WRITE(), solana.Meta(a.Exclusions),
	}
}

type onreFixture struct {
	onreAccounts
	MintMultisig, UserTokenAccount solana.PublicKey
	Extras                         solana.AccountMetaSlice
	mainnet, expectFeeAccrual      bool
	registryAuthority              solana.PublicKey
	configureRegistry              func([]solana.Instruction)
}

// setBufferSettings takes the settlement accounts with the boss inserted before the
// market stats, where settlement has its own signer first.
func (f *onreFixture) setBufferSettings(t *testing.T, settings onreBufferSettings) solana.Instruction {
	t.Helper()
	accounts := append(solana.AccountMetaSlice{}, f.Extras[onreExtrasBuffer:onreExtrasMarketStats]...)
	accounts = append(accounts, f.bossSigner())
	accounts = append(accounts, f.Extras[onreExtrasMarketStats:]...)
	return onreInstruction("set_managed_token_buffer_settings", testutils.MustMarshalBorsh(t, settings), accounts...)
}

// onreSetup builds the synthetic fixture. The bridged mint plays ONyc and assetKey the
// input mint of its main offer.
type onreSetup struct {
	onreReader
	onreAccounts
	mintKey, assetKey solana.PrivateKey
	mainOffer         solana.PublicKey
}

func newOnreFixture(t *testing.T, ctx context.Context, client *rpc.Client, payer, mint solana.PrivateKey, pool tokens.TokenPool, userFunds uint64) *onreFixture {
	t.Helper()
	require.Equal(t, mint.PublicKey(), pool.Mint)
	require.Equal(t, solana.TokenProgramID, pool.Program)
	asset := solana.NewWallet().PrivateKey
	setup := onreSetup{
		onreReader:   onreReader{t: t, ctx: ctx, client: client},
		onreAccounts: newOnreAccounts(t, testutils.Admin.PublicKey(), mint.PublicKey()),
		mintKey:      mint, assetKey: asset,
		mainOffer: onrePDA(t, onreSeedOffer, asset.PublicKey().Bytes(), mint.PublicKey().Bytes()),
	}

	userTokenAccount, excluded := setup.createMintAndFund(payer.PublicKey(), userFunds)
	setup.initializeProgram()
	setup.registerToken(excluded)
	setup.createMainOffer()
	setup.initializeLegacyBuffer()
	setup.switchToPerMintBuffer()
	multisig := setup.moveMintAuthorityToMultisig(pool.PoolSigner)

	fixture := &onreFixture{
		onreAccounts: setup.onreAccounts, MintMultisig: multisig, UserTokenAccount: userTokenAccount,
		Extras: setup.settlementExtras(multisig),
	}
	require.Len(t, fixture.Extras, onreExtrasCount)
	setup.send([]solana.Instruction{fixture.setBufferSettings(t, onreBufferSettings{GrossAPR: onreGrossAPR, HighWatermarkEnabled: true})})
	return fixture
}

func (s *onreSetup) send(ixs []solana.Instruction, signers ...solana.PrivateKey) {
	s.t.Helper()
	testutils.SendAndConfirm(s.ctx, s.t, s.client, ixs, testutils.Admin, config.DefaultCommitment, common.AddSigners(signers...))
}

// createMintAndFund mints to the bridge user and to an account excluded from circulating supply.
func (s *onreSetup) createMintAndFund(user solana.PublicKey, userFunds uint64) (userTokenAccount, excluded solana.PublicKey) {
	s.t.Helper()
	ixs, err := tokens.CreateToken(s.ctx, solana.TokenProgramID, s.Mint, s.Boss, onreMintDecimals, s.client, config.DefaultCommitment)
	require.NoError(s.t, err)
	createUser, userTokenAccount, err := tokens.CreateAssociatedTokenAccount(solana.TokenProgramID, s.Mint, user, s.Boss)
	require.NoError(s.t, err)
	createExcluded, excluded, err := tokens.CreateAssociatedTokenAccount(solana.TokenProgramID, s.Mint, s.Boss, s.Boss)
	require.NoError(s.t, err)
	fundUser, err := tokens.MintTo(userFunds, solana.TokenProgramID, s.Mint, userTokenAccount, s.Boss)
	require.NoError(s.t, err)
	fundExcluded, err := tokens.MintTo(onreExcludedFunds, solana.TokenProgramID, s.Mint, excluded, s.Boss)
	require.NoError(s.t, err)
	s.send(append(ixs, createUser, createExcluded, fundUser, fundExcluded), s.mintKey)
	return userTokenAccount, excluded
}

func (s *onreSetup) initializeProgram() {
	s.t.Helper()
	ixs, err := tokens.CreateToken(s.ctx, solana.TokenProgramID, s.assetKey.PublicKey(), s.Boss, onreMintDecimals, s.client, config.DefaultCommitment)
	require.NoError(s.t, err)
	s.send(append(ixs, onreInstruction("initialize", nil,
		solana.Meta(s.State).WRITE(), solana.Meta(s.MintAuthority).WRITE(),
		solana.Meta(onrePDA(s.t, onreSeedOfferAuthority)).WRITE(), s.bossPayer(),
		solana.Meta(onreProgramID), solana.Meta(onreProgramData(s.t)), solana.Meta(s.Mint), solana.Meta(solana.SystemProgramID),
	)), s.assetKey)
}

func (s *onreSetup) registerToken(excluded solana.PublicKey) {
	s.t.Helper()
	s.send([]solana.Instruction{
		s.registerManagedToken(), s.createCanonicalPricer(), s.initializeMarketStats(), s.setSupplyExclusions(excluded),
	})
}

// createMainOffer gives the legacy main offer a flat $1 price and copies it to the Pricer.
func (s *onreSetup) createMainOffer() {
	s.t.Helper()
	asset := s.assetKey.PublicKey()
	offerAuthority := onrePDA(s.t, onreSeedOfferAuthority)
	now, err := onreClock(s.ctx, s.client)
	require.NoError(s.t, err)
	offerArgs := make([]byte, 2+1+1) // fee_basis_points, needs_approval and allow_permissionless, all zero.
	vector := testutils.MustMarshalBorsh(s.t, struct {
		BaseTime, BasePrice, APR, PriceFixDuration uint64
	}{BaseTime: uint64(now), BasePrice: onrePriceScale, PriceFixDuration: onreSecondsPerDay})
	s.send([]solana.Instruction{
		onreInstruction("make_offer", offerArgs,
			solana.Meta(offerAuthority), solana.Meta(asset), solana.Meta(solana.TokenProgramID),
			solana.Meta(onreTokenAccount(s.t, asset, offerAuthority)).WRITE(), solana.Meta(s.Mint),
			solana.Meta(s.mainOffer).WRITE(), solana.Meta(s.State), s.bossPayer(),
			solana.Meta(solana.SPLAssociatedTokenAccountProgramID), solana.Meta(solana.SystemProgramID)),
		// Without an explicit start time the vector activates when this executes.
		onreInstruction("add_offer_vector", append([]byte{borshNone}, vector...),
			solana.Meta(s.mainOffer).WRITE(), solana.Meta(asset), solana.Meta(s.Mint), solana.Meta(s.State), s.bossSigner()),
		onreInstruction("set_main_offer", nil, solana.Meta(s.State).WRITE(), s.bossSigner(), solana.Meta(s.mainOffer)),
		s.syncPricer(s.mainOffer),
	})
}

// initializeLegacyBuffer creates the singleton BUFFER the switch starts from.
func (s *onreSetup) initializeLegacyBuffer() {
	s.t.Helper()
	legacy := s.LegacyBuffer
	s.send([]solana.Instruction{
		onreInstruction("initialize_buffer", nil,
			solana.Meta(s.State), solana.Meta(legacy.State).WRITE(), solana.Meta(legacy.ReserveVault).WRITE(),
			solana.Meta(legacy.ManagementVault).WRITE(), solana.Meta(legacy.PerformanceVault).WRITE(), s.bossPayer(),
			solana.Meta(s.Mint), solana.Meta(s.mainOffer), solana.Meta(legacy.Reserve).WRITE(),
			solana.Meta(legacy.Management).WRITE(), solana.Meta(legacy.Performance).WRITE(), solana.Meta(solana.TokenProgramID),
			solana.Meta(solana.SPLAssociatedTokenAccountProgramID), solana.Meta(solana.SystemProgramID)),
		onreInstruction("transfer_mint_authority_to_program", nil,
			s.bossSigner(), solana.Meta(s.State), solana.Meta(s.Mint).WRITE(), solana.Meta(s.MintAuthority), solana.Meta(solana.TokenProgramID)),
	})
}

func (s *onreSetup) switchToPerMintBuffer() {
	s.t.Helper()
	s.send([]solana.Instruction{s.initializePerMintBuffer(), s.switchBuffer(onreProgramID), s.refreshMarketStats(s.Boss)})
}

// moveMintAuthorityToMultisig lets onreapp and the pool mint independently, and lets the
// pool settle BUFFER.
func (s *onreSetup) moveMintAuthorityToMultisig(poolSigner solana.PublicKey) solana.PublicKey {
	s.t.Helper()
	multisig := solana.NewWallet()
	ixs, err := tokens.CreateMultisig(s.ctx, s.Boss, solana.TokenProgramID, multisig.PublicKey(), onreMintMultisigThreshold,
		[]solana.PublicKey{s.MintAuthority, poolSigner}, s.client, config.DefaultCommitment)
	require.NoError(s.t, err)
	ixs = append(ixs, s.moveMintAuthority(s.t, multisig.PublicKey())...)
	s.send(append(ixs, s.setBridgeSettler(poolSigner)), multisig.PrivateKey)
	return multisig.PublicKey()
}

func anchorDiscriminator(preimage string) []byte {
	hash := sha256.Sum256([]byte(preimage))
	return hash[:anchorDiscriminatorBytes:anchorDiscriminatorBytes]
}

func onreInstruction(name string, args []byte, accounts ...*solana.AccountMeta) solana.Instruction {
	return solana.NewInstruction(onreProgramID, accounts, append(anchorDiscriminator("global:"+name), args...))
}

func onrePDA(t *testing.T, seed string, rest ...[]byte) solana.PublicKey {
	t.Helper()
	address, _, err := solana.FindProgramAddress(append([][]byte{[]byte(seed)}, rest...), onreProgramID)
	require.NoError(t, err)
	return address
}

// onreProgramData is the loader account that holds onreapp's bytecode and upgrade authority.
func onreProgramData(t *testing.T) solana.PublicKey {
	t.Helper()
	address, _, err := solana.FindProgramAddress([][]byte{onreProgramID.Bytes()}, solana.BPFLoaderUpgradeableProgramID)
	require.NoError(t, err)
	return address
}

func onreTokenAccount(t *testing.T, mint, owner solana.PublicKey) solana.PublicKey {
	t.Helper()
	address, _, err := tokens.FindAssociatedTokenAddress(solana.TokenProgramID, mint, owner)
	require.NoError(t, err)
	return address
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

// onreReader reads accounts from the local validator.
type onreReader struct {
	t      *testing.T
	ctx    context.Context
	client *rpc.Client
}

// readAccount decodes an Anchor account into dest.
func (r onreReader) readAccount(address solana.PublicKey, dest any) {
	r.t.Helper()
	require.NoError(r.t, common.GetAccountDataBorshIntoAnchor(r.ctx, r.client, address, config.DefaultCommitment, dest), "account %s", address)
}

func (r onreReader) readTokenBalance(account solana.PublicKey) uint64 {
	r.t.Helper()
	_, balance, err := tokens.TokenBalance(r.ctx, r.client, account, config.DefaultCommitment)
	require.NoError(r.t, err, "token account %s", account)
	return uint64(balance)
}

// onreSnapshot is the state a bridge transfer may change. The BUFFER arrays hold the
// reserve, the management fee and the performance fee, in that order.
type onreSnapshot struct {
	Supply, UserBalance, PreviousSupply         uint64
	BufferBalances                              [3]uint64
	BufferTokenAccounts                         [3]solana.PublicKey
	GrossAPR, HighWatermark                     uint64
	ManagementFeeBPS, PerformanceFeeBPS         uint16
	HighWatermarkEnabled                        bool
	LastAccrualTimestamp                        int64
	PricingVectors                              [onreMaxVectors]onrePricingVector
	MarketStats, LegacyMarketStats              onreMarketStats
	ExcludedSupply, ExcludedTokenAccountBalance uint64
}

func (f *onreFixture) snapshot(t *testing.T, ctx context.Context, client *rpc.Client) onreSnapshot {
	t.Helper()
	reader := onreReader{t: t, ctx: ctx, client: client}
	decimals, supply, err := tokens.TokenSupply(ctx, client, f.Mint, config.DefaultCommitment)
	require.NoError(t, err)
	require.EqualValues(t, onreMintDecimals, decimals)
	snapshot := onreSnapshot{Supply: uint64(supply), UserBalance: reader.readTokenBalance(f.UserTokenAccount)}
	f.snapshotBuffer(reader, &snapshot)
	f.snapshotPricer(reader, &snapshot)
	reader.readAccount(f.MarketStats, &snapshot.MarketStats)
	reader.readAccount(f.LegacyMarketStats, &snapshot.LegacyMarketStats)
	f.snapshotExclusions(reader, &snapshot)
	return snapshot
}

func (f *onreFixture) snapshotBuffer(reader onreReader, snapshot *onreSnapshot) {
	t := reader.t
	t.Helper()
	var buffer onreBufferState
	reader.readAccount(f.Buffer.State, &buffer)
	require.Equal(t, f.Mint, buffer.Mint)
	snapshot.PreviousSupply = buffer.PreviousSupply
	snapshot.HighWatermark = buffer.HighWatermark
	snapshot.LastAccrualTimestamp = buffer.LastAccrualTimestamp
	snapshot.GrossAPR = buffer.Settings.GrossAPR
	snapshot.ManagementFeeBPS = buffer.Settings.ManagementFeeBPS
	snapshot.PerformanceFeeBPS = buffer.Settings.PerformanceFeeBPS
	snapshot.HighWatermarkEnabled = buffer.Settings.HighWatermarkEnabled
	for i, vault := range [3]solana.PublicKey{buffer.ReserveVault, buffer.ManagementVault, buffer.PerformanceVault} {
		account := onreTokenAccount(t, f.Mint, vault)
		snapshot.BufferTokenAccounts[i] = account
		snapshot.BufferBalances[i] = reader.readTokenBalance(account)
	}
	require.Equal(t, f.Buffer.Reserve, snapshot.BufferTokenAccounts[0])
}

func (f *onreFixture) snapshotPricer(reader onreReader, snapshot *onreSnapshot) {
	t := reader.t
	t.Helper()
	var pricer onrePricer
	reader.readAccount(f.Pricer, &pricer)
	require.Equal(t, f.Mint, pricer.Mint)
	require.Zero(t, pricer.InstanceID)
	require.Zero(t, pricer.Denomination)
	snapshot.PricingVectors = pricer.Vectors
}

// snapshotExclusions records both the cached excluded supply and the balances behind it.
func (f *onreFixture) snapshotExclusions(reader onreReader, snapshot *onreSnapshot) {
	t := reader.t
	t.Helper()
	var exclusions onreSupplyExclusions
	reader.readAccount(f.Exclusions, &exclusions)
	require.Equal(t, f.Mint, exclusions.Mint)
	require.LessOrEqual(t, int(exclusions.Count), len(exclusions.TokenAccounts))
	snapshot.ExcludedSupply = exclusions.Amount
	for _, account := range exclusions.TokenAccounts[:exclusions.Count] {
		snapshot.ExcludedTokenAccountBalance += reader.readTokenBalance(account)
	}
}

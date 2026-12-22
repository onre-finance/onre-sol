package contracts

import (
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

// forkMigration carries the ONyc registration, BUFFER handoff and mint authority steps of the
// modular transition (docs/MODULAR_TRANSITION_CHECKLIST.md) against the validator's mainnet
// accounts. Every boss instruction goes through a Squads proposal.
type forkMigration struct {
	onreReader
	onreAccounts
	env        *testutils.TestEnv
	poolSigner solana.PublicKey

	// Mainnet state before the migration.
	source    forkOnreState
	oldBuffer forkLegacyBuffer
}

func newForkOnreFixture(t *testing.T, env *testutils.TestEnv, pool tokens.TokenPool) *onreFixture {
	t.Helper()
	require.Equal(t, forkOnycMint, pool.Mint)
	require.Equal(t, solana.TokenProgramID, pool.Program)
	m := &forkMigration{
		onreReader:   onreReader{t: t, ctx: env.Ctx(), client: env.Client},
		onreAccounts: newOnreAccounts(t, forkBoss(), forkOnycMint),
		env:          env, poolSigner: pool.PoolSigner,
	}
	m.readSourceState()
	excluded := m.readLegacyExclusions()

	m.registerWithMintLimits()
	vectors := m.createPricerFromMainOffer()
	m.createPerMintAccounts(excluded.accounts)
	multisig := m.createMintMultisig()
	m.switchBufferAndRetireOffers(multisig, vectors)
	m.moveMintAuthorityToMultisig(multisig)

	fixture := &onreFixture{
		onreAccounts: m.onreAccounts, MintMultisig: multisig, UserTokenAccount: m.createUserTokenAccount(),
		Extras: m.settlementExtras(multisig),
	}
	m.assertExclusionsMigrated(excluded)
	m.assertStartingSnapshot(fixture, excluded.amount)
	return fixture
}

func (m *forkMigration) readSourceState() {
	m.t.Helper()
	m.readAccount(m.State, &m.source)
	require.Equal(m.t, m.Boss, m.source.Boss)
	require.Equal(m.t, m.Mint, m.source.Mint)
	require.False(m.t, m.source.PerMintBufferActive)
	require.Equal(m.t, m.MintAuthority, *m.readMint().MintAuthority)
	m.readAccount(m.LegacyBuffer.State, &m.oldBuffer)
	require.Equal(m.t, m.Mint, m.oldBuffer.Mint)
}

func (m *forkMigration) readMint() token.Mint {
	m.t.Helper()
	account, err := m.client.GetAccountInfoWithOpts(m.ctx, m.Mint, &rpc.GetAccountInfoOpts{Commitment: config.DefaultCommitment})
	require.NoError(m.t, err)
	require.Equal(m.t, solana.TokenProgramID, account.Value.Owner)
	var mint token.Mint
	require.NoError(m.t, bin.NewBinDecoder(account.Value.Data.GetBinary()).Decode(&mint))
	require.EqualValues(m.t, onreMintDecimals, mint.Decimals)
	require.True(m.t, mint.IsInitialized)
	require.NotNil(m.t, mint.MintAuthority)
	return mint
}

// forkExclusions are the token accounts left out of ONyc's circulating supply.
type forkExclusions struct {
	accounts []solana.PublicKey
	amount   uint64
}

// readLegacyExclusions resolves the legacy list of owners to the token accounts that the
// per-mint list names directly.
func (m *forkMigration) readLegacyExclusions() forkExclusions {
	m.t.Helper()
	var legacy forkLegacyExcludedOwners
	m.readAccount(onrePDA(m.t, onreSeedLegacyExcludedList), &legacy)
	excluded := forkExclusions{accounts: make([]solana.PublicKey, 0, len(legacy.Owners))}
	for _, owner := range legacy.Owners {
		if !owner.IsZero() {
			account := onreTokenAccount(m.t, m.Mint, owner)
			excluded.accounts = append(excluded.accounts, account)
			excluded.amount += m.readTokenBalance(account)
		}
	}
	return excluded
}

func (m *forkMigration) registerWithMintLimits() {
	m.t.Helper()
	ixs := []solana.Instruction{m.registerManagedToken()}
	if m.source.MaxSupply != 0 || m.source.MaxMintAmount != 0 {
		limits := testutils.MustMarshalBorsh(m.t, [2]uint64{m.source.MaxSupply, m.source.MaxMintAmount})
		ixs = append(ixs, onreInstruction("set_managed_token_mint_limits", limits,
			solana.Meta(m.Managed).WRITE(), solana.Meta(m.Mint), solana.Meta(m.State), m.bossSigner()))
	}
	forkProposal(m.t, m.env, "register ONyc and align mint limits", ixs)
}

// createPricerFromMainOffer returns the main offer's vectors, which the Pricer now holds.
func (m *forkMigration) createPricerFromMainOffer() [onreMaxVectors]onrePricingVector {
	m.t.Helper()
	forkProposal(m.t, m.env, "sync the Pricer from the ONyc main offer", []solana.Instruction{
		m.createCanonicalPricer(), m.syncPricer(m.source.MainOffer),
	})
	var mainOffer forkLegacyOffer
	m.readAccount(m.source.MainOffer, &mainOffer)
	require.Equal(m.t, m.Mint, mainOffer.TokenOut)
	var pricer onrePricer
	m.readAccount(m.Pricer, &pricer)
	require.Equal(m.t, m.Mint, pricer.Mint)
	require.True(m.t, pricer.Enabled)
	require.Equal(m.t, mainOffer.Vectors, pricer.Vectors)
	return pricer.Vectors
}

func (m *forkMigration) createPerMintAccounts(excluded []solana.PublicKey) {
	m.t.Helper()
	forkProposal(m.t, m.env, "migrate ONyc exclusions and create per-mint market stats and BUFFER", []solana.Instruction{
		m.setSupplyExclusions(excluded...), m.initializeMarketStats(), m.initializePerMintBuffer(),
	})
}

// createMintMultisig prepares the multisig ahead of the switch. The onreapp PDA stays the
// mint authority until the handoff.
func (m *forkMigration) createMintMultisig() solana.PublicKey {
	m.t.Helper()
	admin := testutils.Admin
	multisig := solana.NewWallet()
	members := []solana.PublicKey{m.MintAuthority, m.poolSigner}
	ixs, err := tokens.CreateMultisig(m.ctx, admin.PublicKey(), solana.TokenProgramID, multisig.PublicKey(), onreMintMultisigThreshold, members, m.client, config.DefaultCommitment)
	require.NoError(m.t, err)
	testutils.SendAndConfirm(m.ctx, m.t, m.client, ixs, admin, config.DefaultCommitment, common.AddSigners(multisig.PrivateKey))
	var prepared token.Multisig
	require.NoError(m.t, common.GetAccountDataBorshInto(m.ctx, m.client, multisig.PublicKey(), config.DefaultCommitment, &prepared))
	require.True(m.t, prepared.IsInitialized)
	require.EqualValues(m.t, onreMintMultisigThreshold, prepared.M)
	require.EqualValues(m.t, len(members), prepared.N)
	require.Equal(m.t, members, prepared.Signers[:prepared.N])
	require.Equal(m.t, m.MintAuthority, *m.readMint().MintAuthority)
	return multisig.PublicKey()
}

// switchBufferAndRetireOffers switches BUFFER and disables the legacy offers in one Squads
// transaction, so no legacy offer can trade against the retired BUFFER.
func (m *forkMigration) switchBufferAndRetireOffers(multisig solana.PublicKey, vectors [onreMaxVectors]onrePricingVector) {
	m.t.Helper()
	legacy := m.findLegacyOffers()
	supply, balances := m.readMint().Supply, m.readLegacyBalances()
	forkProposal(m.t, m.env, "switch ONyc BUFFER and retire legacy ONyc offers atomically",
		append([]solana.Instruction{m.switchBuffer(multisig)}, legacy.retire...))

	var switched forkOnreState
	m.readAccount(m.State, &switched)
	require.True(m.t, switched.PerMintBufferActive)
	m.assertOffersRetired(legacy)
	m.assertPerMintBuffer(m.assertFinalLegacyAccrual(vectors, supply, balances))
}

// forkLegacyOffers are ONyc's legacy offers with the instructions that retire them.
type forkLegacyOffers struct {
	offers, redemptions []solana.PublicKey
	retire              []solana.Instruction
}

func (m *forkMigration) findLegacyOffers() forkLegacyOffers {
	m.t.Helper()
	accounts, err := m.client.GetProgramAccountsWithOpts(m.ctx, onreProgramID, &rpc.GetProgramAccountsOpts{Commitment: config.DefaultCommitment})
	require.NoError(m.t, err)
	offerDiscriminator := [anchorDiscriminatorBytes]byte(anchorDiscriminator("account:Offer"))
	redemptionDiscriminator := [anchorDiscriminatorBytes]byte(anchorDiscriminator("account:RedemptionOffer"))
	var legacy forkLegacyOffers
	for _, account := range accounts {
		data := account.Account.Data.GetBinary()
		if len(data) < anchorDiscriminatorBytes {
			continue
		}
		switch [anchorDiscriminatorBytes]byte(data[:anchorDiscriminatorBytes]) {
		case offerDiscriminator:
			m.retireOffer(&legacy, account.Pubkey, data[anchorDiscriminatorBytes:])
		case redemptionDiscriminator:
			m.retireRedemptionOffer(&legacy, account.Pubkey, data[anchorDiscriminatorBytes:])
		}
	}
	require.Contains(m.t, legacy.offers, m.source.MainOffer)
	require.NotEmpty(m.t, legacy.redemptions)
	return legacy
}

// The disabled argument of the two set_*_disabled instructions.
var onreDisabled = []byte{1}

func (m *forkMigration) retireOffer(legacy *forkLegacyOffers, address solana.PublicKey, data []byte) {
	m.t.Helper()
	var offer forkLegacyOffer
	require.NoError(m.t, bin.NewBorshDecoder(data).Decode(&offer))
	if offer.TokenOut != m.Mint && offer.TokenIn != m.Mint {
		return
	}
	legacy.offers = append(legacy.offers, address)
	legacy.retire = append(legacy.retire,
		onreInstruction("delete_all_offer_vectors", nil, solana.Meta(address).WRITE(),
			solana.Meta(offer.TokenIn), solana.Meta(offer.TokenOut), solana.Meta(m.State), m.bossSigner()),
		onreInstruction("set_offer_disabled", onreDisabled, solana.Meta(address).WRITE(), solana.Meta(m.State), m.bossSigner()))
}

func (m *forkMigration) retireRedemptionOffer(legacy *forkLegacyOffers, address solana.PublicKey, data []byte) {
	m.t.Helper()
	var offer forkLegacyRedemptionOffer
	require.NoError(m.t, bin.NewBorshDecoder(data).Decode(&offer))
	if offer.TokenIn != m.Mint {
		return
	}
	legacy.redemptions = append(legacy.redemptions, address)
	if offer.Requested.BigInt().Sign() != 0 {
		m.t.Logf("Bridge rehearsal leaves %s ONyc base units pending on legacy redemption offer %s", offer.Requested.DecimalString(), address)
	}
	legacy.retire = append(legacy.retire,
		onreInstruction("set_redemption_offer_disabled", onreDisabled, solana.Meta(address).WRITE(), solana.Meta(m.State), m.bossSigner()))
}

func (m *forkMigration) assertOffersRetired(legacy forkLegacyOffers) {
	m.t.Helper()
	for _, address := range legacy.offers {
		var offer forkLegacyOffer
		m.readAccount(address, &offer)
		require.True(m.t, offer.Disabled, "legacy offer %s", address)
		require.Zero(m.t, offer.Vectors, "legacy offer vectors %s", address)
	}
	for _, address := range legacy.redemptions {
		var offer forkLegacyRedemptionOffer
		m.readAccount(address, &offer)
		require.True(m.t, offer.Disabled, "legacy redemption offer %s", address)
	}
}

// readLegacyBalances returns the legacy BUFFER balances in the order of onreSnapshot.
func (m *forkMigration) readLegacyBalances() [3]uint64 {
	m.t.Helper()
	return [3]uint64{
		m.readTokenBalance(m.LegacyBuffer.Reserve),
		m.readTokenBalance(m.LegacyBuffer.Management),
		m.readTokenBalance(m.LegacyBuffer.Performance),
	}
}

// assertFinalLegacyAccrual checks that the switch first accrued the legacy BUFFER up to the
// moment of the switch. It returns that BUFFER's final state.
func (m *forkMigration) assertFinalLegacyAccrual(vectors [onreMaxVectors]onrePricingVector, supplyBefore uint64, balancesBefore [3]uint64) forkLegacyBuffer {
	m.t.Helper()
	var final forkLegacyBuffer
	m.readAccount(m.LegacyBuffer.State, &final)
	old := m.oldBuffer
	require.Greater(m.t, final.LastAccrualTimestamp, old.LastAccrualTimestamp)
	accrual, _, _ := expectedOnreAccrual(m.t, onreSnapshot{
		PreviousSupply: old.PreviousSupply, LastAccrualTimestamp: old.LastAccrualTimestamp,
		GrossAPR: old.GrossAPR, PricingVectors: vectors,
		ManagementFeeBPS: old.ManagementFeeBPS, PerformanceFeeBPS: old.PerformanceFeeBPS,
		HighWatermark: old.HighWatermark, HighWatermarkEnabled: old.HighWatermarkEnabled,
	}, final.LastAccrualTimestamp)
	supply := supplyBefore
	balances := m.readLegacyBalances()
	for i, amount := range accrual {
		require.Equal(m.t, balancesBefore[i]+amount, balances[i], "legacy vault %d at BUFFER switch", i)
		supply += amount
	}
	require.Equal(m.t, supply, m.readMint().Supply, "ONyc supply after final legacy accrual")
	require.Equal(m.t, supply, final.PreviousSupply)
	m.t.Logf("Final legacy accrual %v, supply %d to %d", accrual, supplyBefore, supply)
	return final
}

// assertPerMintBuffer checks that the per-mint BUFFER continues where the legacy one stopped.
func (m *forkMigration) assertPerMintBuffer(final forkLegacyBuffer) {
	m.t.Helper()
	var buffer onreBufferState
	m.readAccount(m.Buffer.State, &buffer)
	require.Equal(m.t, m.Mint, buffer.Mint)
	require.Equal(m.t, m.Buffer.ReserveVault, buffer.ReserveVault)
	require.Equal(m.t, m.Buffer.ManagementVault, buffer.ManagementVault)
	require.Equal(m.t, m.Buffer.PerformanceVault, buffer.PerformanceVault)
	require.Equal(m.t, final.PreviousSupply, buffer.PreviousSupply)
	require.Equal(m.t, final.LastAccrualTimestamp, buffer.LastAccrualTimestamp)
	require.Equal(m.t, final.HighWatermark, buffer.HighWatermark)
	require.Equal(m.t, onreBufferSettings{
		GrossAPR: m.oldBuffer.GrossAPR, ManagementFeeBPS: m.oldBuffer.ManagementFeeBPS,
		PerformanceFeeBPS: m.oldBuffer.PerformanceFeeBPS, HighWatermarkEnabled: m.oldBuffer.HighWatermarkEnabled,
	}, buffer.Settings)
}

// moveMintAuthorityToMultisig lets the pool settle and mint, then checks the token's final
// configuration.
func (m *forkMigration) moveMintAuthorityToMultisig(multisig solana.PublicKey) {
	m.t.Helper()
	forkProposal(m.t, m.env, "set the CCIP bridge settler", []solana.Instruction{m.setBridgeSettler(m.poolSigner)})
	forkProposal(m.t, m.env, "flip ONyc mint authority to the SPL multisig atomically", m.moveMintAuthority(m.t, multisig))

	var managed forkManagedToken
	m.readAccount(m.Managed, &managed)
	require.Equal(m.t, m.Mint, managed.Mint)
	require.EqualValues(m.t, onreMintDecimals, managed.Decimals)
	require.True(m.t, managed.Enabled)
	require.Equal(m.t, m.source.MaxSupply, managed.MaxSupply)
	require.Equal(m.t, m.source.MaxMintAmount, managed.MaxMintAmount)
	require.Equal(m.t, m.MarketStats, managed.MarketStats)
	require.Equal(m.t, multisig, managed.Multisig)
	require.Equal(m.t, m.poolSigner, managed.BridgeSettler)
	require.Equal(m.t, multisig, *m.readMint().MintAuthority)
}

// createUserTokenAccount also refreshes the market stats, which anyone may do, so the first
// bridge transfer starts from current ones.
func (m *forkMigration) createUserTokenAccount() solana.PublicKey {
	m.t.Helper()
	admin := testutils.Admin
	create, account, err := tokens.CreateAssociatedTokenAccount(solana.TokenProgramID, m.Mint, testutils.User.PublicKey(), admin.PublicKey())
	require.NoError(m.t, err)
	testutils.SendAndConfirm(m.ctx, m.t, m.client, []solana.Instruction{create, m.refreshMarketStats(admin.PublicKey())}, admin, config.DefaultCommitment)
	return account
}

func (m *forkMigration) assertExclusionsMigrated(excluded forkExclusions) {
	m.t.Helper()
	var migrated onreSupplyExclusions
	m.readAccount(m.Exclusions, &migrated)
	require.Equal(m.t, m.Mint, migrated.Mint)
	require.EqualValues(m.t, len(excluded.accounts), migrated.Count)
	require.Equal(m.t, excluded.accounts, migrated.TokenAccounts[:migrated.Count])
	var legacy forkLegacyExcludedBalance
	m.readAccount(m.LegacyExclusions, &legacy)
	require.Equal(m.t, excluded.amount, migrated.Amount)
	require.Equal(m.t, excluded.amount, legacy.Amount)
}

func (m *forkMigration) assertStartingSnapshot(fixture *onreFixture, excludedAmount uint64) {
	m.t.Helper()
	start := fixture.snapshot(m.t, m.ctx, m.client)
	require.Zero(m.t, start.UserBalance)
	require.Equal(m.t, start.Supply, start.PreviousSupply)
	require.GreaterOrEqual(m.t, start.Supply, excludedAmount)
	require.Equal(m.t, start.Supply-excludedAmount, start.MarketStats.CirculatingSupply)
	require.Equal(m.t, start.MarketStats, start.LegacyMarketStats)
}

// forkAccrualSettings is an opt-in local policy: 20% gross APR with 1% management and 10%
// performance fees, and no high-water mark, so bridge accrual mints to all three vaults.
var forkAccrualSettings = onreBufferSettings{GrossAPR: 200_000, ManagementFeeBPS: 100, PerformanceFeeBPS: 1000}

func configureForkBridgeAccrual(t *testing.T, env *testutils.TestEnv, fixture *onreFixture) {
	t.Helper()
	forkProposal(t, env, "set the local bridge accrual test policy", []solana.Instruction{fixture.setBufferSettings(t, forkAccrualSettings)})
}

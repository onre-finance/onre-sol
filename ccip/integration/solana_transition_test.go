package contracts

import (
	"testing"

	"github.com/ethereum/go-ethereum/common"
	bin "github.com/gagliardetto/binary"
	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/programs/token"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	solanacommon "github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

// onreTransition carries ONyc from its mainnet state to a managed token with a per-mint
// BUFFER and an SPL mint multisig (docs/MODULAR_TRANSITION_CHECKLIST.md). Every boss
// instruction goes through a Squads proposal.
type onreTransition struct {
	*onreFork

	// Mainnet state before the transition.
	source    forkOnreState
	oldBuffer forkLegacyBuffer
	excluded  onreExclusions
	vectors   [onreMaxVectors]onrePricingVector // Of the main offer.
}

func newOnreTransition(t *testing.T, env *testutils.TestEnv) *onreTransition {
	t.Helper()
	pool, err := tokens.NewTokenPool(config.SPLTokenProgram, config.CcipBurnMintTokenPoolProgram, onycMint)
	require.NoError(t, err)
	require.Equal(t, onycMint, pool.Mint)
	require.Equal(t, solana.TokenProgramID, pool.Program)
	m := &onreTransition{onreFork: &onreFork{
		onreReader:       onreReader{t: t, ctx: env.Ctx(), client: env.Client},
		onreAccounts:     newOnreAccounts(t, forkBossSquad.vault, onycMint),
		env:              env,
		pool:             pool,
		userTokenAccount: onreTokenAccount(t, onycMint, testutils.User.PublicKey()),
	}}
	m.readSourceState()
	m.excluded = m.readLegacyExclusions()
	return m
}

func (m *onreTransition) proposeAsBoss(label string, ixs ...solana.Instruction) {
	m.t.Helper()
	forkProposal(m.t, m.env, forkBossSquad, label, ixs)
}

func (m *onreTransition) readSourceState() {
	m.t.Helper()
	m.readAccount(m.State, &m.source)
	require.Equal(m.t, m.Boss, m.source.Boss)
	require.Equal(m.t, m.Mint, m.source.Mint)
	require.False(m.t, m.source.PerMintBufferActive)
	require.Equal(m.t, m.MintAuthority, *m.readMint(m.Mint).MintAuthority)
	m.readAccount(m.LegacyBuffer.State, &m.oldBuffer)
	require.Equal(m.t, m.Mint, m.oldBuffer.Mint)
}

// onreExclusions are the token accounts left out of ONyc's circulating supply.
type onreExclusions struct {
	accounts []solana.PublicKey
	amount   uint64
}

// readLegacyExclusions resolves the legacy list of owners to the token accounts that the
// per-mint list names directly.
func (m *onreTransition) readLegacyExclusions() onreExclusions {
	m.t.Helper()
	var legacy forkLegacyExcludedOwners
	m.readAccount(onrePDA(m.t, onreSeedLegacyExcludedList), &legacy)
	excluded := onreExclusions{accounts: make([]solana.PublicKey, 0, len(legacy.Owners))}
	for _, owner := range legacy.Owners {
		if !owner.IsZero() {
			account := onreTokenAccount(m.t, m.Mint, owner)
			excluded.accounts = append(excluded.accounts, account)
			excluded.amount += m.readTokenBalance(account)
		}
	}
	return excluded
}

// registerWithMintLimits skips the limits while State has none, because setting the values
// that registration already stored fails with NoChange.
func (m *onreTransition) registerWithMintLimits() {
	m.t.Helper()
	ixs := []solana.Instruction{m.registerManagedToken()}
	if m.source.MaxSupply != 0 || m.source.MaxMintAmount != 0 {
		ixs = append(ixs, m.setMintLimits(m.source.MaxSupply, m.source.MaxMintAmount))
	}
	m.proposeAsBoss("register ONyc and align mint limits", ixs...)
}

func (m *onreTransition) createPricerFromMainOffer() {
	m.t.Helper()
	m.proposeAsBoss("sync the Pricer from the ONyc main offer", m.createCanonicalPricer(), m.syncPricer(m.source.MainOffer))
	var mainOffer forkLegacyOffer
	m.readAccount(m.source.MainOffer, &mainOffer)
	require.Equal(m.t, m.Mint, mainOffer.TokenOut)
	var pricer onrePricer
	m.readAccount(m.Pricer, &pricer)
	require.Equal(m.t, m.Mint, pricer.Mint)
	require.True(m.t, pricer.Enabled)
	require.Equal(m.t, mainOffer.Vectors, pricer.Vectors)
	m.vectors = pricer.Vectors
}

func (m *onreTransition) createPerMintAccounts() {
	m.t.Helper()
	m.proposeAsBoss("migrate ONyc exclusions and create per-mint market stats and BUFFER",
		m.setSupplyExclusions(m.excluded.accounts...), m.initializeMarketStats(), m.initializePerMintBuffer())
}

// createMintMultisig prepares the multisig ahead of the switch. The onreapp PDA stays the
// mint authority until the handoff.
func (m *onreTransition) createMintMultisig() {
	m.t.Helper()
	admin := testutils.Admin
	multisig := solana.NewWallet()
	members := []solana.PublicKey{m.MintAuthority, m.pool.PoolSigner}
	ixs, err := tokens.CreateMultisig(m.ctx, admin.PublicKey(), solana.TokenProgramID, multisig.PublicKey(), onreMintMultisigThreshold, members, m.client, config.DefaultCommitment)
	require.NoError(m.t, err)
	testutils.SendAndConfirm(m.ctx, m.t, m.client, ixs, admin, config.DefaultCommitment, solanacommon.AddSigners(multisig.PrivateKey))
	var prepared token.Multisig
	require.NoError(m.t, solanacommon.GetAccountDataBorshInto(m.ctx, m.client, multisig.PublicKey(), config.DefaultCommitment, &prepared))
	require.True(m.t, prepared.IsInitialized)
	require.EqualValues(m.t, onreMintMultisigThreshold, prepared.M)
	require.EqualValues(m.t, len(members), prepared.N)
	require.Equal(m.t, members, prepared.Signers[:prepared.N])
	require.Equal(m.t, m.MintAuthority, *m.readMint(m.Mint).MintAuthority)
	m.mintMultisig = multisig.PublicKey()
	m.extras = m.settlementExtras(m.mintMultisig)
	require.Len(m.t, m.extras, onreExtrasCount)
}

// switchBufferAndRetireOffers switches BUFFER and disables the legacy offers in one Squads
// transaction, so no legacy offer can trade against the retired BUFFER.
func (m *onreTransition) switchBufferAndRetireOffers() {
	m.t.Helper()
	legacy := m.findLegacyOffers()
	supply, balances := m.readMint(m.Mint).Supply, m.readLegacyBalances()
	m.proposeAsBoss("switch ONyc BUFFER and retire legacy ONyc offers atomically",
		append([]solana.Instruction{m.switchBuffer(m.mintMultisig)}, legacy.retire...)...)

	var switched forkOnreState
	m.readAccount(m.State, &switched)
	require.True(m.t, switched.PerMintBufferActive)
	m.assertOffersRetired(legacy)
	m.assertPerMintBuffer(m.assertFinalLegacyAccrual(supply, balances))
}

// onreLegacyOffers are ONyc's legacy offers with the instructions that retire them.
type onreLegacyOffers struct {
	offers, redemptions []solana.PublicKey
	retire              []solana.Instruction
}

func (m *onreTransition) findLegacyOffers() onreLegacyOffers {
	m.t.Helper()
	var legacy onreLegacyOffers
	for address, data := range m.programAccounts("Offer") {
		m.retireOffer(&legacy, address, data)
	}
	for address, data := range m.programAccounts("RedemptionOffer") {
		m.retireRedemptionOffer(&legacy, address, data)
	}
	require.Contains(m.t, legacy.offers, m.source.MainOffer)
	require.NotEmpty(m.t, legacy.redemptions)
	return legacy
}

// The disabled argument of the two set_*_disabled instructions.
var onreDisabled = []byte{1}

func (m *onreTransition) retireOffer(legacy *onreLegacyOffers, address solana.PublicKey, data []byte) {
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

func (m *onreTransition) retireRedemptionOffer(legacy *onreLegacyOffers, address solana.PublicKey, data []byte) {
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

func (m *onreTransition) assertOffersRetired(legacy onreLegacyOffers) {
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
func (m *onreTransition) readLegacyBalances() [3]uint64 {
	m.t.Helper()
	return [3]uint64{
		m.readTokenBalance(m.LegacyBuffer.Reserve),
		m.readTokenBalance(m.LegacyBuffer.Management),
		m.readTokenBalance(m.LegacyBuffer.Performance),
	}
}

// assertFinalLegacyAccrual checks that the switch first accrued the legacy BUFFER up to the
// moment of the switch. It returns that BUFFER's final state.
func (m *onreTransition) assertFinalLegacyAccrual(supplyBefore uint64, balancesBefore [3]uint64) forkLegacyBuffer {
	m.t.Helper()
	var final forkLegacyBuffer
	m.readAccount(m.LegacyBuffer.State, &final)
	old := m.oldBuffer
	require.Greater(m.t, final.LastAccrualTimestamp, old.LastAccrualTimestamp)
	accrual, _, _ := expectedOnreAccrual(m.t, onreSnapshot{
		PreviousSupply: old.PreviousSupply, LastAccrualTimestamp: old.LastAccrualTimestamp,
		GrossAPR: old.GrossAPR, PricingVectors: m.vectors,
		ManagementFeeBPS: old.ManagementFeeBPS, PerformanceFeeBPS: old.PerformanceFeeBPS,
		HighWatermark: old.HighWatermark, HighWatermarkEnabled: old.HighWatermarkEnabled,
	}, final.LastAccrualTimestamp)
	supply := supplyBefore
	balances := m.readLegacyBalances()
	for i, amount := range accrual {
		require.Equal(m.t, balancesBefore[i]+amount, balances[i], "legacy vault %d at BUFFER switch", i)
		supply += amount
	}
	require.Equal(m.t, supply, m.readMint(m.Mint).Supply, "ONyc supply after final legacy accrual")
	require.Equal(m.t, supply, final.PreviousSupply)
	m.t.Logf("Final legacy accrual %v, supply %d to %d", accrual, supplyBefore, supply)
	return final
}

// assertPerMintBuffer checks that the per-mint BUFFER continues where the legacy one stopped.
func (m *onreTransition) assertPerMintBuffer(final forkLegacyBuffer) {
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

// connectPool sets up ONyc's pool, lets it settle BUFFER and registers it in the Router. It
// cannot mint until the handoff.
func (m *onreTransition) connectPool(ethereumPool common.Address) {
	m.t.Helper()
	m.initializePool(evmPad(ethONyc.Bytes()), ethereumPool.Bytes())
	m.proposeAsBoss("set the CCIP bridge settler", m.setBridgeSettler(m.pool.PoolSigner))
	m.setupPoolLookupTable()
	m.registerPoolInRouter()
}

// moveMintAuthorityToMultisig lets the pool mint, then checks the token's final configuration.
func (m *onreTransition) moveMintAuthorityToMultisig() {
	m.t.Helper()
	m.proposeAsBoss("flip ONyc mint authority to the SPL multisig atomically", m.moveMintAuthority(m.t, m.mintMultisig)...)

	var managed forkManagedToken
	m.readAccount(m.Managed, &managed)
	require.Equal(m.t, m.Mint, managed.Mint)
	require.EqualValues(m.t, onreMintDecimals, managed.Decimals)
	require.True(m.t, managed.Enabled)
	require.Equal(m.t, m.source.MaxSupply, managed.MaxSupply)
	require.Equal(m.t, m.source.MaxMintAmount, managed.MaxMintAmount)
	require.Equal(m.t, m.MarketStats, managed.MarketStats)
	require.Equal(m.t, m.mintMultisig, managed.Multisig)
	require.Equal(m.t, m.pool.PoolSigner, managed.BridgeSettler)
	require.Equal(m.t, m.mintMultisig, *m.readMint(m.Mint).MintAuthority)
}

// createUserTokenAccount also refreshes the market stats, which anyone may do, so the first
// bridge transfer starts from current ones.
func (m *onreTransition) createUserTokenAccount() {
	m.t.Helper()
	admin := testutils.Admin
	create, account, err := tokens.CreateAssociatedTokenAccount(solana.TokenProgramID, m.Mint, testutils.User.PublicKey(), admin.PublicKey())
	require.NoError(m.t, err)
	require.Equal(m.t, m.userTokenAccount, account)
	testutils.SendAndConfirm(m.ctx, m.t, m.client, []solana.Instruction{create, m.refreshMarketStats(admin.PublicKey())}, admin, config.DefaultCommitment)
}

func (m *onreTransition) assertStartingState() {
	m.t.Helper()
	m.assertExclusionsMigrated()
	start := m.snapshot()
	require.Zero(m.t, start.UserBalance)
	require.Equal(m.t, start.Supply, start.PreviousSupply)
	require.GreaterOrEqual(m.t, start.Supply, m.excluded.amount)
	require.Equal(m.t, start.Supply-m.excluded.amount, start.MarketStats.CirculatingSupply)
	require.Equal(m.t, start.MarketStats, start.LegacyMarketStats)
}

func (m *onreTransition) assertExclusionsMigrated() {
	m.t.Helper()
	var migrated onreSupplyExclusions
	m.readAccount(m.Exclusions, &migrated)
	require.Equal(m.t, m.Mint, migrated.Mint)
	require.EqualValues(m.t, len(m.excluded.accounts), migrated.Count)
	require.Equal(m.t, m.excluded.accounts, migrated.TokenAccounts[:migrated.Count])
	var legacy forkLegacyExcludedBalance
	m.readAccount(m.LegacyExclusions, &legacy)
	require.Equal(m.t, m.excluded.amount, migrated.Amount)
	require.Equal(m.t, m.excluded.amount, legacy.Amount)
}

// Mainnet's BUFFER has a gross APR of zero, so with its own settings no transfer would accrue.
// These settings give 20% gross APR with 1% management and 10% performance fees, and no
// high-water mark, so every settlement mints to all three vaults.
var onreAccrualSettings = onreBufferSettings{GrossAPR: 200_000, ManagementFeeBPS: 100, PerformanceFeeBPS: 1000}

func (m *onreTransition) enableBufferAccrual() {
	m.t.Helper()
	m.proposeAsBoss("set the bridge accrual test settings", m.setBufferSettings(m.t, m.mintMultisig, onreAccrualSettings))
}

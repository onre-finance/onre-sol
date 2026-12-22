package contracts

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/binary"
	"math"
	"math/big"
	"slices"
	"testing"

	bin "github.com/gagliardetto/binary"
	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/programs/token"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/gagliardetto/solana-go/sysvar"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

var (
	onreProgramID = solana.MustPublicKeyFromBase58("onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe")
	onycMint      = solana.MustPublicKeyFromBase58("5Y8NV33Vv7WbnLfq3zBcKSdYPrk7g2KoiQoe7M2tcxp5")
)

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
	onreMaxAdmins      = 20 // MAX_ADMINS
	onreMaxExclusions  = 20 // MAX_CIRCULATING_SUPPLY_EXCLUDED_ACCOUNTS
)

// Either member of the mint multisig, the onreapp PDA or the pool signer, can mint alone.
const onreMintMultisigThreshold = 1

// onreapp PDA seeds (constants.rs and model/seeds.rs).
const (
	onreSeedState              = "state"
	onreSeedMintAuthority      = "mint_authority"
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
	onreExtrasBuffer      = 1  // ManagedBufferAccounts, after the onreapp program that starts the run.
	onreExtrasMarketStats = 12 // market_stats, legacy_market_stats and supply_exclusions
	onreExtrasCount       = 15
)

// onreBufferAccounts are the accounts of one BUFFER: its state, the vault authorities
// and their token accounts.
type onreBufferAccounts struct {
	State                                           solana.PublicKey
	ReserveVault, ManagementVault, PerformanceVault solana.PublicKey
	Reserve, Management, Performance                solana.PublicKey
}

// onreAccounts are the onreapp accounts of ONyc. Its methods build the instructions that the
// test sends.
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

func (a onreAccounts) setMintLimits(maxSupply, maxMintAmount uint64) solana.Instruction {
	limits := binary.LittleEndian.AppendUint64(binary.LittleEndian.AppendUint64(nil, maxSupply), maxMintAmount)
	return onreInstruction("set_managed_token_mint_limits", limits,
		solana.Meta(a.Managed).WRITE(), solana.Meta(a.Mint), solana.Meta(a.State), a.bossSigner())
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

// switchBuffer passes the mint multisig, which onreapp ignores until it is enabled.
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

// setBufferSettings takes the settlement accounts with the boss inserted before the
// market stats, where settlement has its own signer first.
func (a onreAccounts) setBufferSettings(t *testing.T, mintMultisig solana.PublicKey, settings onreBufferSettings) solana.Instruction {
	t.Helper()
	extras := a.settlementExtras(mintMultisig)
	accounts := slices.Concat(extras[onreExtrasBuffer:onreExtrasMarketStats], solana.AccountMetaSlice{a.bossSigner()}, extras[onreExtrasMarketStats:])
	return onreInstruction("set_managed_token_buffer_settings", testutils.MustMarshalBorsh(t, settings), accounts...)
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

func (r onreReader) readMint(address solana.PublicKey) token.Mint {
	r.t.Helper()
	account, err := r.client.GetAccountInfoWithOpts(r.ctx, address, &rpc.GetAccountInfoOpts{Commitment: config.DefaultCommitment})
	require.NoError(r.t, err)
	require.Equal(r.t, solana.TokenProgramID, account.Value.Owner)
	var mint token.Mint
	require.NoError(r.t, bin.NewBinDecoder(account.Value.Data.GetBinary()).Decode(&mint))
	require.EqualValues(r.t, onreMintDecimals, mint.Decimals)
	require.True(r.t, mint.IsInitialized)
	require.NotNil(r.t, mint.MintAuthority)
	return mint
}

// programAccounts returns onreapp's accounts of the Anchor type name, without discriminators.
func (r onreReader) programAccounts(name string) map[solana.PublicKey][]byte {
	r.t.Helper()
	discriminator := anchorDiscriminator("account:" + name)
	accounts, err := r.client.GetProgramAccountsWithOpts(r.ctx, onreProgramID, &rpc.GetProgramAccountsOpts{Commitment: config.DefaultCommitment})
	require.NoError(r.t, err)
	found := make(map[solana.PublicKey][]byte)
	for _, account := range accounts {
		if data, ok := bytes.CutPrefix(account.Account.Data.GetBinary(), discriminator); ok {
			found[account.Pubkey] = data
		}
	}
	return found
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

func (f *onreFork) snapshot() onreSnapshot {
	f.t.Helper()
	decimals, supply, err := tokens.TokenSupply(f.ctx, f.client, f.Mint, config.DefaultCommitment)
	require.NoError(f.t, err)
	require.EqualValues(f.t, onreMintDecimals, decimals)
	snapshot := onreSnapshot{Supply: uint64(supply), UserBalance: f.readTokenBalance(f.userTokenAccount)}
	f.snapshotBuffer(&snapshot)
	f.snapshotPricer(&snapshot)
	f.readAccount(f.MarketStats, &snapshot.MarketStats)
	f.readAccount(f.LegacyMarketStats, &snapshot.LegacyMarketStats)
	f.snapshotExclusions(&snapshot)
	return snapshot
}

func (f *onreFork) snapshotBuffer(snapshot *onreSnapshot) {
	t := f.t
	t.Helper()
	var buffer onreBufferState
	f.readAccount(f.Buffer.State, &buffer)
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
		snapshot.BufferBalances[i] = f.readTokenBalance(account)
	}
	require.Equal(t, f.Buffer.Reserve, snapshot.BufferTokenAccounts[0])
}

func (f *onreFork) snapshotPricer(snapshot *onreSnapshot) {
	t := f.t
	t.Helper()
	var pricer onrePricer
	f.readAccount(f.Pricer, &pricer)
	require.Equal(t, f.Mint, pricer.Mint)
	require.Zero(t, pricer.InstanceID)
	require.Zero(t, pricer.Denomination)
	snapshot.PricingVectors = pricer.Vectors
}

// snapshotExclusions records both the cached excluded supply and the balances behind it.
func (f *onreFork) snapshotExclusions(snapshot *onreSnapshot) {
	t := f.t
	t.Helper()
	var exclusions onreSupplyExclusions
	f.readAccount(f.Exclusions, &exclusions)
	require.Equal(t, f.Mint, exclusions.Mint)
	require.LessOrEqual(t, int(exclusions.Count), len(exclusions.TokenAccounts))
	snapshot.ExcludedSupply = exclusions.Amount
	for _, account := range exclusions.TokenAccounts[:exclusions.Count] {
		snapshot.ExcludedTokenAccountBalance += f.readTokenBalance(account)
	}
}

// expectedOnreAccrual recomputes onreapp's BUFFER accrual from before to now, with the
// Pricer's NAV and APY at that time. The accrual has the same order as BufferBalances.
func expectedOnreAccrual(t *testing.T, before onreSnapshot, now int64) ([3]uint64, uint64, uint64) {
	t.Helper()
	require.GreaterOrEqual(t, now, before.LastAccrualTimestamp)
	timestamp := uint64(now)
	var active onrePricingVector
	for _, vector := range before.PricingVectors {
		if vector.StartTime > active.StartTime && vector.StartTime <= timestamp {
			active = vector
		}
	}
	require.NotZero(t, active.StartTime, "active canonical Pricer vector")
	require.GreaterOrEqual(t, timestamp, active.BaseTime)
	require.NotZero(t, active.PriceFixDuration)
	dailyFactor := 1 + float64(active.APR)/(onreDaysPerYear*onreAPRScale)
	stepEnd := ((timestamp-active.BaseTime)/active.PriceFixDuration + 1) * active.PriceFixDuration
	dayNAV := math.Round(float64(active.BasePrice) * math.Pow(dailyFactor, float64(stepEnd/onreSecondsPerDay)))
	partialNAV := math.Round((math.Round(dayNAV*dailyFactor) - dayNAV) * float64(stepEnd%onreSecondsPerDay) / onreSecondsPerDay)
	nav := uint64(dayNAV + partialNAV)
	apy := uint64(math.Round((math.Pow(dailyFactor, onreDaysPerYear) - 1) * onreAPRScale))

	var gross, management, performance uint64
	elapsed := uint64(now - before.LastAccrualTimestamp)
	if before.GrossAPR > active.APR {
		delta := before.GrossAPR - active.APR
		// Accrue against the previous BUFFER baseline, discounted by target NAV growth.
		gross = onreMulDiv(before.PreviousSupply, delta*elapsed, onreSecondsPerYear*onreAPRScale+active.APR*elapsed)
		management = onreMulDiv(gross, min(uint64(before.ManagementFeeBPS)*onreAPRPerBasisPoint, delta), delta)
		if !before.HighWatermarkEnabled || (before.HighWatermark != 0 && nav >= before.HighWatermark) {
			performance = onreMulDiv(gross-management, uint64(before.PerformanceFeeBPS), onreBasisPoints)
		}
	}
	return [3]uint64{gross - management - performance, management, performance}, nav, apy
}

// onreMulDiv computes x*y/denominator with onreapp's 128-bit intermediate product.
func onreMulDiv(x, y, denominator uint64) uint64 {
	product := new(big.Int).Mul(new(big.Int).SetUint64(x), new(big.Int).SetUint64(y))
	return product.Quo(product, new(big.Int).SetUint64(denominator)).Uint64()
}

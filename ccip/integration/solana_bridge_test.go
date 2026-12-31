package contracts

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"math/big"
	"slices"
	"testing"
	"time"

	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/programs/token"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccv/protocol"
	"github.com/smartcontractkit/chainlink-common/pkg/logger"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/base_token_pool"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/burnmint_token_pool"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_offramp"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_router"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/committee_verifier"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils/eth"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/ccip"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/state"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

const onreBridgeAmount = 1_000_000_000 // 1 ONyc in every transfer.

const (
	// onreapp accrues BUFFER per whole second, so a transfer waits for the clock to pass
	// the last accrual.
	onreClockTimeout = 15 * time.Second
	onreClockPoll    = 200 * time.Millisecond
	// Covers the settlement, the BUFFER mints and the ramp. Successful runs use 320,000 to 470,000.
	onreBridgeComputeUnits = 600_000
	// On interface 1 CCIP forwards the pool lookup table's extra entries, which the settlement
	// needs. On interface 2 it forwards what the pool's own resolver returns (see "Pool
	// interface" in ccip/README.md).
	onrePoolInterfaceV1 = uint8(1)
	onrePoolInterfaceV2 = uint8(2)
	// One signature satisfies the local committee verifier.
	onreVerifierThreshold = 1
	// Version of protocol.TokenTransfer inside a CCIP v2 message.
	ccipTokenTransferVersion = 1
)

// onreWritableIndexes are the writable pool lookup table entries: upstream's pool token
// account (4) and mint (7), then the settlement accounts marked writable in ccip/README.md.
var onreWritableIndexes = []uint8{4, 7, 13, 17, 19, 20, 21, 22, 23}

// onreFork is ONyc on the Solana fork, with the pool and the user of the bridge transfers.
type onreFork struct {
	onreReader
	onreAccounts
	env                            *testutils.TestEnv
	pool                           tokens.TokenPool
	mintMultisig, userTokenAccount solana.PublicKey
	extras                         solana.AccountMetaSlice // The pool's settlement accounts.
	poolInterface                  uint8                   // As registered in the Router.
}

func newOnreBridgeEnv(t *testing.T) *testutils.TestEnv {
	t.Helper()
	env := testutils.NewTestEnv(t).WithTrafficConfig().Build()
	env.SetOnrampLookupTable()
	ctx := env.Ctx()
	// Advertise static verifier accounts through the OffRamp ALT so the inline message fits.
	require.NoError(t, common.ExtendLookupTable(ctx, env.Client, env.OfframpLookupTableAddr,
		testutils.Admin, []solana.PublicKey{config.CommitteeVerifierProgram, config.CVConfigPDA, config.AllowedOfframpEvmPDA}))
	require.NoError(t, common.AwaitSlotChange(ctx, env.Client))
	return env
}

// initializePool creates the pool's state and token account and connects the remote chain.
func (f *onreFork) initializePool(remoteToken, remotePool []byte) {
	f.t.Helper()
	pool := &f.pool
	admin := testutils.Admin
	selector := uint64(config.EvmChainSelector)

	programData := testutils.GetProgramDataAddress(f.ctx, f.t, f.client, pool.PoolProgram)
	initPool, err := burnmint_token_pool.NewInitializeInstruction(pool.PoolConfig, pool.Mint,
		admin.PublicKey(), solana.SystemProgramID, pool.PoolProgram, programData, pool.GlobalConfig)
	require.NoError(f.t, err)
	createPoolATA, poolATA, err := tokens.CreateAssociatedTokenAccount(pool.Program, pool.Mint, pool.PoolSigner, admin.PublicKey())
	require.NoError(f.t, err)
	pool.PoolTokenAccount = poolATA

	initRemote, err := burnmint_token_pool.NewInitChainRemoteConfigInstruction(selector, pool.Mint,
		burnmint_token_pool.RemoteConfig{
			TokenAddress: burnmint_token_pool.RemoteAddress{Address: remoteToken},
			Decimals:     onreMintDecimals,
		}, pool.PoolConfig, pool.Chain[selector], admin.PublicKey(), solana.SystemProgramID)
	require.NoError(f.t, err)
	appendRemote, err := burnmint_token_pool.NewAppendRemotePoolAddressesInstruction(selector, pool.Mint,
		[]burnmint_token_pool.RemoteAddress{{Address: remotePool}},
		pool.PoolConfig, pool.Chain[selector], admin.PublicKey(), solana.SystemProgramID)
	require.NoError(f.t, err)
	testutils.SendAndConfirm(f.ctx, f.t, f.client, []solana.Instruction{initPool, createPoolATA, initRemote, appendRemote}, admin, config.DefaultCommitment)
}

// setupPoolLookupTable appends the settlement accounts to upstream's entries.
func (f *onreFork) setupPoolLookupTable() {
	f.t.Helper()
	pool := &f.pool
	upstreamEntries := len(pool.ToTokenPoolEntries())
	for index, meta := range f.extras {
		if meta.IsWritable {
			pool.WritableIndexes = append(pool.WritableIndexes, uint8(upstreamEntries+index))
		}
		pool.AdditionalAccounts = append(pool.AdditionalAccounts, meta.PublicKey)
	}
	require.Equal(f.t, onreWritableIndexes, pool.WritableIndexes)
	require.Contains(f.t, pool.AdditionalAccounts, f.mintMultisig)
	require.NoError(f.t, pool.SetupLookupTable(f.ctx, f.client, testutils.Admin))
	table, err := common.GetAddressLookupTable(f.ctx, f.client, pool.PoolLookupTable)
	require.NoError(f.t, err)
	require.Equal(f.t, pool.ToTokenPoolEntries(), table)
}

// registerPoolInRouter has the CCIP admin propose the boss as ONyc's administrator in the
// token admin registry. The boss accepts and registers the pool.
func (f *onreFork) registerPoolInRouter() {
	f.t.Helper()
	pool, boss, registryAdmin := f.pool, f.Boss, testutils.CcipAdmin
	propose, err := ccip_router.NewCcipAdminProposeAdministratorInstruction(boss,
		config.RouterConfigPDA, pool.AdminRegistryPDA, pool.Mint, registryAdmin.PublicKey(), solana.SystemProgramID)
	require.NoError(f.t, err)
	accept, err := ccip_router.NewAcceptAdminRoleTokenAdminRegistryInstruction(config.RouterConfigPDA,
		pool.AdminRegistryPDA, pool.Mint, boss)
	require.NoError(f.t, err)
	setPool, err := ccip_router.NewSetPoolInstruction(pool.WritableIndexes, config.RouterConfigPDA,
		pool.AdminRegistryPDA, pool.Mint, pool.PoolLookupTable, boss)
	require.NoError(f.t, err)
	setInterface := f.setPoolInterface(onrePoolInterfaceV1, ccip_router.ResolutionType_NoResolution)
	testutils.SendAndConfirm(f.ctx, f.t, f.client, []solana.Instruction{propose}, registryAdmin, config.DefaultCommitment)
	forkProposal(f.t, f.env, forkBossSquad, "register CCIP pool", []solana.Instruction{accept, setPool, setInterface})

	var registry ccip_router.TokenAdminRegistry
	f.readAccount(pool.AdminRegistryPDA, &registry)
	require.Equal(f.t, boss, registry.Administrator)
	require.True(f.t, registry.PendingAdministrator.IsZero())
	require.Equal(f.t, pool.Mint, registry.Mint)
	require.Equal(f.t, pool.PoolLookupTable, registry.LookupTable)
	require.EqualValues(f.t, onrePoolInterfaceV1, registry.InterfaceVersion)
	require.False(f.t, registry.AccountResolutionEnabled)
	f.poolInterface = registry.InterfaceVersion
}

func (f *onreFork) setPoolInterface(version uint8, resolution ccip_router.ResolutionType) solana.Instruction {
	f.t.Helper()
	instruction, err := ccip_router.NewSetPoolInterfaceImplementationInstruction(
		ccip_router.SetPoolInterfaceImplementationParams{
			Mint: f.pool.Mint, InterfaceVersion: version, AccountResolution: resolution,
		}, config.RouterConfigPDA, f.pool.AdminRegistryPDA, f.Boss,
		config.RouterEventAuthorityPDA, config.CcipRouterProgram)
	require.NoError(f.t, err)
	return instruction
}

// moveToInterfaceV2 has the boss change the registered interface of a pool that already bridges
// on interface 1, after adding what interface 2 needs. The lane gets no v2 chain config, so
// upstream's defaults apply.
func (f *onreFork) moveToInterfaceV2() {
	f.t.Helper()
	pool, admin := &f.pool, testutils.Admin
	// Without these an inbound transfer exceeds the transaction size limit. They get no writable
	// bit: the v2 resolvers set it. The lane's v1 chain config must stay out: CCIP 1.6 rejects an
	// entry that a transfer writes to when its bit is not set.
	entries := pool.ToTokenPoolEntries()
	added := []solana.PublicKey{pool.EventAuthority, pool.ChainConfigV2[config.EvmChainSelector], pool.ChainOverride[config.EvmChainSelector]}
	pool.AdditionalAccounts = append(pool.AdditionalAccounts, added...)
	require.NoError(f.t, common.ExtendLookupTable(f.ctx, f.client, pool.PoolLookupTable, admin, added))
	require.NoError(f.t, common.AwaitSlotChange(f.ctx, f.client))
	table, err := common.GetAddressLookupTable(f.ctx, f.client, pool.PoolLookupTable)
	require.NoError(f.t, err)
	require.Equal(f.t, slices.Concat(entries, added), table)

	// On interface 2 the Router pays the pool's share of the fee to the pool's fee vault.
	feeVault, _, err := state.FindFeeVaultPDA(pool.PoolProgram, pool.Mint[:])
	require.NoError(f.t, err)
	createFeeVault, _, err := tokens.CreateAssociatedTokenAccount(f.env.WSOL.Program, f.env.WSOL.Mint, feeVault, admin.PublicKey())
	require.NoError(f.t, err)
	testutils.SendAndConfirm(f.ctx, f.t, f.client, []solana.Instruction{createFeeVault}, admin, config.DefaultCommitment)

	f.changePoolInterface(onrePoolInterfaceV2, ccip_router.ResolutionType_WithoutExtendedLookupTable)
}

// returnToInterfaceV1 keeps the lookup table entries that interface 2 needed.
func (f *onreFork) returnToInterfaceV1() {
	f.t.Helper()
	f.changePoolInterface(onrePoolInterfaceV1, ccip_router.ResolutionType_NoResolution)
}

func (f *onreFork) changePoolInterface(version uint8, resolution ccip_router.ResolutionType) {
	f.t.Helper()
	forkProposal(f.t, f.env, forkBossSquad, fmt.Sprintf("move the CCIP pool to interface %d", version),
		[]solana.Instruction{f.setPoolInterface(version, resolution)})
	var registry ccip_router.TokenAdminRegistry
	f.readAccount(f.pool.AdminRegistryPDA, &registry)
	require.Equal(f.t, f.pool.PoolLookupTable, registry.LookupTable)
	require.Equal(f.t, version, registry.InterfaceVersion)
	require.Equal(f.t, resolution != ccip_router.ResolutionType_NoResolution, registry.AccountResolutionEnabled)
	f.poolInterface = registry.InterfaceVersion
}

// trustInboundVerifier adds the test signers to the inbound side of the verifier lane. Build()
// only initializes the outbound side.
func (f *onreFork) trustInboundVerifier() {
	f.t.Helper()
	signerConfig, err := ccip.ResolveCVSetSignerConfigAccounts(f.ctx, f.client, config.CommitteeVerifierProgram,
		committee_verifier.SetSignerConfigParams{
			SourceChainSelector: config.EvmChainSelector,
			Threshold:           onreVerifierThreshold,
			Signers:             f.env.SignerAddresses,
		}, testutils.Admin.PublicKey(), logger.Test(f.t))
	require.NoError(f.t, err)
	testutils.SendAndConfirm(f.ctx, f.t, f.client, []solana.Instruction{signerConfig.Ix}, testutils.Admin, config.DefaultCommitment)
}

// submit waits until BUFFER has time to accrue, then sends the resolved ramp instruction after
// the given ones. before is the state the transfer starts from.
func (f *onreFork) submit(before onreSnapshot, resolved ccip.ResolveAccountsResult, instructions ...solana.Instruction) *rpc.GetTransactionResult {
	f.t.Helper()
	// CCIP's own account resolution must provide the settlement accounts, once.
	require.Contains(f.t, resolved.LookupTables, f.pool.PoolLookupTable)
	accounts := resolved.Ix.Accounts()
	isProgram := func(meta *solana.AccountMeta) bool { return meta.PublicKey == onreProgramID }
	run := slices.IndexFunc(accounts, isProgram)
	require.NotEqual(f.t, -1, run)
	require.GreaterOrEqual(f.t, len(accounts), run+len(f.extras))
	require.Equal(f.t, []*solana.AccountMeta(f.extras), accounts[run:run+len(f.extras)])
	require.False(f.t, slices.ContainsFunc(accounts[run+len(f.extras):], isProgram))
	lookupTables := f.readLookupTables(resolved.LookupTables)
	require.Eventually(f.t, func() bool {
		now, err := onreClock(f.ctx, f.client)
		return err == nil && now > before.LastAccrualTimestamp
	}, onreClockTimeout, onreClockPoll)

	instructions = append(instructions, resolved.Ix)
	return testutils.SendAndConfirmWithLookupTables(f.ctx, f.t, f.client, instructions, testutils.User, config.DefaultCommitment, lookupTables, common.AddComputeUnitLimit(onreBridgeComputeUnits))
}

func (f *onreFork) readLookupTables(addresses []solana.PublicKey) map[solana.PublicKey]solana.PublicKeySlice {
	f.t.Helper()
	tables := make(map[solana.PublicKey]solana.PublicKeySlice, len(addresses))
	for _, address := range addresses {
		entries, err := common.GetAddressLookupTable(f.ctx, f.client, address)
		require.NoError(f.t, err)
		tables[address] = entries
	}
	return tables
}

// approveBridge lets the Router take the transfer amount from the user.
func (f *onreFork) approveBridge() solana.Instruction {
	f.t.Helper()
	approval, err := tokens.TokenApproveChecked(onreBridgeAmount, onreMintDecimals, f.pool.Program,
		f.userTokenAccount, f.pool.Mint, config.BillingSignerPDA, testutils.User.PublicKey(), nil)
	require.NoError(f.t, err)
	return approval
}

// simulateLegacySend simulates a CCIP 1.6 send while the pool is registered on interface 2. 1.6
// always calls the pool's v1 instructions with the lookup table's extra entries.
func (f *onreFork) simulateLegacySend(receiver []byte) {
	f.t.Helper()
	message := f.bridgeMessage(receiver)
	message.Receiver = evmPad(receiver) // 1.6 takes the ABI-encoded address.
	accounts, tables, tokenIndexes := testutils.DeriveSendAccounts(f.ctx, f.t, testutils.User, message,
		config.EvmChainSelector, f.client, config.CcipRouterProgram)
	require.Contains(f.t, tables, f.pool.PoolLookupTable)
	send := testutils.BuildCcipSendInstruction(f.t, config.EvmChainSelector, message, tokenIndexes, accounts)
	result := testutils.SimulateTransactionWithLookupTables(f.ctx, f.t, f.client,
		[]solana.Instruction{f.approveBridge(), send}, testutils.User.PublicKey(), f.readLookupTables(tables))
	require.Nil(f.t, result.Value.Err, "%v", result.Value.Logs)
	assertOnreBridgeLogs(f.t, f.pool, result.Value.Logs, onreBridgeBurn(onrePoolInterfaceV1))
	f.t.Logf("simulated CCIP 1.6 send on interface 2: compute=%d accounts=%d", *result.Value.UnitsConsumed, len(accounts))
}

func (f *onreFork) bridgeMessage(receiver []byte) ccip_router.Svm2AnyMessage {
	return ccip_router.Svm2AnyMessage{
		FeeToken: f.env.WSOL.Mint,
		Receiver: receiver,
		TokenAmounts: []ccip_router.SvmTokenAmount{
			{Token: f.pool.Mint, Amount: onreBridgeAmount},
		},
	}
}

// send burns the user's ONyc through the Router. It returns the message the Router emitted.
func (f *onreFork) send(receiver, destToken []byte) (*protocol.Message, []byte, [32]byte) {
	f.t.Helper()
	t, pool, user := f.t, f.pool, testutils.User
	resolved, err := ccip.ResolveCcipSendV2Accounts(f.ctx, f.client, config.CcipRouterProgram,
		config.EvmChainSelector, f.bridgeMessage(receiver), user.PublicKey(), logger.Test(t))
	require.NoError(t, err)

	before := f.snapshot()
	result := f.submit(before, resolved, f.approveBridge())
	tx, err := result.Transaction.GetTransaction()
	require.NoError(t, err)
	if f.poolInterface == onrePoolInterfaceV1 {
		event, err := common.ParseEventFromLogs(result.Meta.LogMessages, base_token_pool.ParseEvent_Burned)
		require.NoError(t, err)
		require.Equal(t, base_token_pool.Burned{Sender: pool.RouterSigner, Amount: onreBridgeAmount, Mint: pool.Mint}, *event)
	} else {
		event, err := common.ExtractCPIEvent(tx, result.Meta, pool.PoolProgram, base_token_pool.ParseEvent_LockedOrBurned)
		require.NoError(t, err)
		require.Equal(t, base_token_pool.LockedOrBurned{
			Mint: pool.Mint, RemoteChainSelector: config.EvmChainSelector, Sender: pool.RouterSigner, Amount: onreBridgeAmount,
		}, *event)
		feeVault, err := tokens.FindFeeVaultATA(f.env.WSOL.Program, f.env.WSOL.Mint, pool.PoolProgram, pool.Mint[:])
		require.NoError(t, err)
		require.Positive(t, f.env.GetBalance(feeVault), "the pool's share of the CCIP fee")
	}

	sent, err := common.ExtractCPIEvent(tx, result.Meta, config.CcipRouterProgram, ccip_router.ParseEvent_CcipMessageSentV2)
	require.NoError(t, err)
	require.NotEmpty(t, sent.EncodedMessage)
	decoded, err := protocol.DecodeMessage(sent.EncodedMessage)
	require.NoError(t, err)
	assertOnreSentMessage(t, pool, decoded, receiver, destToken)

	f.assertBridge(result, before, f.snapshot(), onreBridgeBurn(f.poolInterface))
	require.Zero(t, f.env.GetBalance(pool.PoolTokenAccount))
	require.Equal(t, eth.Keccak256(sent.EncodedMessage), sent.MessageId[:], "Router event message ID")
	return decoded, sent.EncodedMessage, sent.MessageId
}

func assertOnreSentMessage(t *testing.T, pool tokens.TokenPool, message *protocol.Message, receiver, destToken []byte) {
	t.Helper()
	require.Equal(t, protocol.ChainSelector(config.SvmChainSelector), message.SourceChainSelector)
	require.Equal(t, testutils.User.PublicKey().Bytes(), []byte(message.Sender))
	require.Equal(t, protocol.ChainSelector(config.EvmChainSelector), message.DestChainSelector)
	require.Equal(t, receiver, []byte(message.Receiver))
	transfer := message.TokenTransfer
	require.NotNil(t, transfer)
	require.Equal(t, uint8(ccipTokenTransferVersion), transfer.Version)
	require.Equal(t, big.NewInt(onreBridgeAmount), transfer.Amount)
	require.Equal(t, pool.PoolConfig.Bytes(), []byte(transfer.SourcePoolAddress))
	require.Equal(t, pool.Mint.Bytes(), []byte(transfer.SourceTokenAddress))
	// The v2 EVM lane trims the ABI-padded token address to its 20-byte protocol width.
	require.Equal(t, destToken, []byte(transfer.DestTokenAddress))
	require.Equal(t, receiver, []byte(transfer.TokenReceiver))
	decimals := tokens.ToBigEndianU256(onreMintDecimals)
	require.Equal(t, decimals[:], []byte(transfer.ExtraData))
}

// receive executes an encoded message on the OffRamp, which mints ONyc to the user.
func (f *onreFork) receive(encoded []byte) *rpc.GetTransactionResult {
	f.t.Helper()
	t, pool, user := f.t, f.pool, testutils.User
	messageID := [32]byte(eth.Keccak256(encoded))
	verification, err := testutils.SignCommitteeVerifierMessage(messageID, f.env.Signers, onreVerifierThreshold)
	require.NoError(t, err)
	inputs := ccip_offramp.ExecutionInputsV2{
		EncodedMessage:  encoded,
		Ccvs:            []solana.PublicKey{config.CommitteeVerifierProgram},
		VerifierResults: [][]byte{verification},
	}
	resolved, err := ccip.ResolveExecAccounts(f.ctx, f.client, config.CcipOfframpProgram, inputs, user.PublicKey(), logger.Test(t))
	require.NoError(t, err)

	before := f.snapshot()
	result := f.submit(before, resolved)
	if f.poolInterface == onrePoolInterfaceV1 {
		event, err := common.ParseEventFromLogs(result.Meta.LogMessages, base_token_pool.ParseEvent_Minted)
		require.NoError(t, err)
		require.Equal(t, base_token_pool.Minted{
			Sender: pool.PoolSigner, Recipient: user.PublicKey(), Amount: onreBridgeAmount, Mint: pool.Mint,
		}, *event)
	} else {
		tx, err := result.Transaction.GetTransaction()
		require.NoError(t, err)
		event, err := common.ExtractCPIEvent(tx, result.Meta, pool.PoolProgram, base_token_pool.ParseEvent_ReleasedOrMinted)
		require.NoError(t, err)
		require.Equal(t, base_token_pool.ReleasedOrMinted{
			Mint: pool.Mint, RemoteChainSelector: ethereumSelector, Sender: pool.PoolSigner,
			Recipient: user.PublicKey(), UserTokenAccount: f.userTokenAccount, Amount: onreBridgeAmount,
		}, *event)
	}

	f.assertBridge(result, before, f.snapshot(), onreBridgeMint(f.poolInterface))
	return result
}

// onreBridgeSide is what one direction of the bridge looks like on Solana.
type onreBridgeSide struct {
	ramp            solana.PublicKey
	poolInstruction string // As Anchor logs it.
	poolMethod      string // As its discriminator is derived.
	supplyChange    byte   // BridgeSupplyChange variant (instructions/managed_buffer/settle.rs)
	tokenOpcode     byte
	userDelta       int64
}

const (
	onreSupplyChangeMint = byte(0)
	onreSupplyChangeBurn = byte(1)
)

func onreBridgeBurn(poolInterface uint8) onreBridgeSide {
	side := onreBridgeSide{
		ramp: config.CcipRouterProgram, poolInstruction: "LockOrBurnTokens", poolMethod: "lock_or_burn_tokens",
		supplyChange: onreSupplyChangeBurn, tokenOpcode: token.Instruction_Burn, userDelta: -onreBridgeAmount,
	}
	return side.onInterface(poolInterface)
}

func onreBridgeMint(poolInterface uint8) onreBridgeSide {
	side := onreBridgeSide{
		ramp: config.CcipOfframpProgram, poolInstruction: "ReleaseOrMintTokens", poolMethod: "release_or_mint_tokens",
		supplyChange: onreSupplyChangeMint, tokenOpcode: token.Instruction_MintTo, userDelta: onreBridgeAmount,
	}
	return side.onInterface(poolInterface)
}

func (s onreBridgeSide) onInterface(poolInterface uint8) onreBridgeSide {
	if poolInterface == onrePoolInterfaceV2 {
		s.poolInstruction += "V2"
		s.poolMethod += "_v2"
	}
	return s
}

// assertBridge checks that the pool settled BUFFER before it changed the supply, and that
// balances, supply and market stats moved by the bridge amount plus the accrual.
func (f *onreFork) assertBridge(result *rpc.GetTransactionResult, before, after onreSnapshot, side onreBridgeSide) {
	f.t.Helper()
	t, pool := f.t, f.pool
	assertOnreBridgeLogs(t, pool, result.Meta.LogMessages, side)
	accrual := assertOnreAccounting(t, before, after, result.Slot, side.userDelta)
	tx, err := result.Transaction.GetTransaction()
	require.NoError(t, err)
	expected := f.expectedBridgeCPIs(side, after.BufferTokenAccounts, accrual)
	cpis := onreRampCPIs(tx, result.Meta, side.ramp)
	assertOnrePoolCPI(t, pool.PoolProgram, cpis, side)
	expected.assert(t, cpis)

	raw, err := tx.MarshalBinary()
	require.NoError(t, err)
	lookups := tx.Message.GetAddressTableLookups()
	require.Contains(t, lookups.GetTableIDs(), pool.PoolLookupTable)
	require.NotNil(t, result.Meta.ComputeUnitsConsumed)
	t.Logf("interface=%d %s signature=%s compute=%d bytes=%d static accounts=%d lookup tables=%d lookup accounts=%d supply=%d to %d reserve accrual=%d management fee=%d performance fee=%d excluded=%d circulating=%d",
		f.poolInterface, side.poolInstruction, tx.Signatures[0], *result.Meta.ComputeUnitsConsumed, len(raw), len(tx.Message.AccountKeys),
		len(lookups), lookups.NumLookups(), before.Supply, after.Supply, accrual[0], accrual[1], accrual[2], after.ExcludedSupply, after.MarketStats.CirculatingSupply)
}

// assertOnrePoolCPI checks that the ramp made one transfer CPI to the pool, on the expected
// interface. On interface 2 a ramp may also call the pool's getters.
func assertOnrePoolCPI(t *testing.T, poolProgram solana.PublicKey, cpis []onreCPI, side onreBridgeSide) {
	t.Helper()
	var transfers []string
	for _, cpi := range cpis {
		if cpi.program != poolProgram || cpi.stackHeight != onreStackPool {
			continue
		}
		for _, method := range []string{"lock_or_burn_tokens", "lock_or_burn_tokens_v2", "release_or_mint_tokens", "release_or_mint_tokens_v2"} {
			if bytes.HasPrefix(cpi.data, anchorDiscriminator("global:"+method)) {
				transfers = append(transfers, method)
			}
		}
	}
	require.Equal(t, []string{side.poolMethod}, transfers)
}

// assertOnreBridgeLogs checks the order ramp, pool, settlement, token program.
func assertOnreBridgeLogs(t *testing.T, pool tokens.TokenPool, allLogs []string, side onreBridgeSide) {
	t.Helper()
	logs := allLogs
	for _, entry := range []string{
		"Program " + side.ramp.String() + " invoke [1]",
		"Program " + pool.PoolProgram.String() + " invoke [2]",
		"Program log: Instruction: " + side.poolInstruction,
		"Program " + onreProgramID.String() + " invoke [3]",
		"Program log: Instruction: SettleManagedTokenBufferForBridge",
		"Program " + onreProgramID.String() + " success",
		"Program " + pool.Program.String() + " invoke [3]",
		"Program " + pool.PoolProgram.String() + " success",
	} {
		i := slices.Index(logs, entry)
		require.NotEqual(t, -1, i, "expected log in sequence: %s\n%v", entry, allLogs)
		logs = logs[i+1:]
	}
}

// Stack heights of the CPIs under a ramp: ramp (1), pool (2), then whatever the pool calls.
const (
	onreStackPool          = 2
	onreStackPoolCPI       = 3 // The settlement, and the pool's own mint or burn.
	onreStackSettlementCPI = 4 // BUFFER mints that onreapp makes while it settles.
)

// SPL Token encodes these instructions as an opcode, a u64 amount and, when checked, the decimals.
const (
	splAmountOffset  = 1
	splDecimalOffset = splAmountOffset + 8
	splMintBurnBytes = splDecimalOffset
	splCheckedBytes  = splDecimalOffset + 1
)

// onreCPI is an inner instruction with its account indexes resolved.
type onreCPI struct {
	program     solana.PublicKey
	stackHeight uint16
	accounts    []solana.PublicKey
	data        []byte
}

// onreRampCPIs lists every CPI made under the transaction's ramp instruction, in execution order.
func onreRampCPIs(tx *solana.Transaction, meta *rpc.TransactionMeta, ramp solana.PublicKey) []onreCPI {
	keys := common.GetAllKeys(tx, meta)
	var cpis []onreCPI
	for _, group := range meta.InnerInstructions {
		if keys[tx.Message.Instructions[group.Index].ProgramIDIndex] != ramp {
			continue
		}
		for _, ix := range group.Instructions {
			accounts := make([]solana.PublicKey, len(ix.Accounts))
			for i, index := range ix.Accounts {
				accounts[i] = keys[index]
			}
			cpis = append(cpis, onreCPI{program: keys[ix.ProgramIDIndex], stackHeight: ix.StackHeight, accounts: accounts, data: ix.Data})
		}
	}
	return cpis
}

func (c onreCPI) isSettlement() bool {
	return c.program == onreProgramID && c.stackHeight == onreStackPoolCPI
}

func (c onreCPI) isBufferMint(tokenProgram solana.PublicKey) bool {
	return c.program == tokenProgram && c.stackHeight == onreStackSettlementCPI &&
		len(c.data) == splCheckedBytes && c.data[0] == token.Instruction_MintToChecked
}

func (c onreCPI) isBridgeSupplyChange(tokenProgram solana.PublicKey, opcode byte) bool {
	return c.program == tokenProgram && c.stackHeight == onreStackPoolCPI &&
		len(c.data) == splMintBurnBytes && c.data[0] == opcode
}

func (c onreCPI) splAmount() uint64 {
	return binary.LittleEndian.Uint64(c.data[splAmountOffset:splDecimalOffset])
}

// onreBridgeCPIs are the CPIs one bridge transfer must make: the settlement, the BUFFER
// mints inside it, then the pool's own mint or burn.
type onreBridgeCPIs struct {
	tokenProgram, mint, mintMultisig, mintAuthority solana.PublicKey

	settleData     []byte
	settleAccounts []solana.PublicKey
	bufferMints    map[solana.PublicKey]uint64 // Destination token account to amount.
	tokenOpcode    byte
	tokenAccounts  []solana.PublicKey
}

func (f *onreFork) expectedBridgeCPIs(side onreBridgeSide, bufferTokenAccounts [3]solana.PublicKey, accrual [3]uint64) onreBridgeCPIs {
	f.t.Helper()
	pool := f.pool
	settleData, err := onreInstruction("settle_managed_token_buffer_for_bridge",
		binary.LittleEndian.AppendUint64([]byte{side.supplyChange}, onreBridgeAmount)).Data()
	require.NoError(f.t, err)
	settleAccounts := []solana.PublicKey{pool.PoolSigner}
	for _, account := range f.extras[onreExtrasBuffer:] {
		settleAccounts = append(settleAccounts, account.PublicKey)
	}
	bufferMints := make(map[solana.PublicKey]uint64, len(accrual))
	for i, amount := range accrual {
		if amount > 0 {
			bufferMints[bufferTokenAccounts[i]] = amount
		}
	}
	tokenAccounts := []solana.PublicKey{pool.Mint, f.userTokenAccount, f.mintMultisig, pool.PoolSigner}
	if side.tokenOpcode == token.Instruction_Burn {
		tokenAccounts = []solana.PublicKey{pool.PoolTokenAccount, pool.Mint, pool.PoolSigner}
	}
	return onreBridgeCPIs{
		tokenProgram: pool.Program, mint: pool.Mint, mintMultisig: f.mintMultisig, mintAuthority: f.MintAuthority,
		settleData: settleData, settleAccounts: settleAccounts, bufferMints: bufferMints,
		tokenOpcode: side.tokenOpcode, tokenAccounts: tokenAccounts,
	}
}

func (e onreBridgeCPIs) assert(t *testing.T, cpis []onreCPI) {
	t.Helper()
	settled, bridged := false, false
	for _, cpi := range cpis {
		switch {
		case cpi.isSettlement():
			require.False(t, settled, "expected exactly one OnRe settlement CPI")
			require.Equal(t, e.settleData, cpi.data)
			require.Equal(t, e.settleAccounts, cpi.accounts)
			settled = true
		case cpi.isBufferMint(e.tokenProgram):
			require.True(t, settled && !bridged, "BUFFER accrual must run inside bridge settlement")
			e.assertBufferMint(t, cpi)
		case cpi.isBridgeSupplyChange(e.tokenProgram, e.tokenOpcode):
			require.True(t, settled, "bridge supply change ran before OnRe settlement")
			require.False(t, bridged, "expected exactly one bridge supply change")
			require.Equal(t, uint64(onreBridgeAmount), cpi.splAmount())
			require.Equal(t, e.tokenAccounts, cpi.accounts)
			bridged = true
		}
	}
	require.True(t, bridged, "expected the pool's SPL bridge mint or burn CPI")
	require.Empty(t, e.bufferMints, "expected every nonzero BUFFER mint through the multisig")
}

// assertBufferMint takes the mint off the expected list, so a repeated mint fails.
func (e onreBridgeCPIs) assertBufferMint(t *testing.T, cpi onreCPI) {
	t.Helper()
	require.Len(t, cpi.accounts, 4)
	destination := cpi.accounts[1]
	require.Equal(t, []solana.PublicKey{e.mint, destination, e.mintMultisig, e.mintAuthority}, cpi.accounts)
	amount, expected := e.bufferMints[destination]
	require.True(t, expected, "unexpected BUFFER mint to %s", destination)
	require.Equal(t, amount, cpi.splAmount())
	require.EqualValues(t, onreMintDecimals, cpi.data[splDecimalOffset])
	delete(e.bufferMints, destination)
}

// assertOnreAccounting returns the accrual minted to the reserve, management fee and
// performance fee vaults.
func assertOnreAccounting(t *testing.T, before, after onreSnapshot, slot uint64, bridgeDelta int64) [3]uint64 {
	t.Helper()
	require.Greater(t, after.LastAccrualTimestamp, before.LastAccrualTimestamp)
	require.Equal(t, before.Supply, before.PreviousSupply)
	require.Equal(t, after.Supply, after.PreviousSupply)
	require.Equal(t, int64(before.UserBalance)+bridgeDelta, int64(after.UserBalance))
	require.Equal(t, before.BufferTokenAccounts, after.BufferTokenAccounts)
	require.Equal(t, before.PricingVectors, after.PricingVectors)
	require.Equal(t, before.GrossAPR, after.GrossAPR)
	require.Equal(t, before.ManagementFeeBPS, after.ManagementFeeBPS)
	require.Equal(t, before.PerformanceFeeBPS, after.PerformanceFeeBPS)
	require.Equal(t, before.HighWatermarkEnabled, after.HighWatermarkEnabled)

	accrual, nav, apy := expectedOnreAccrual(t, before, after.LastAccrualTimestamp)
	stats := after.MarketStats
	require.InDelta(t, nav, stats.NAV, 1, "stepped canonical NAV")
	require.Equal(t, apy, stats.APY)
	require.Equal(t, max(before.HighWatermark, stats.NAV), after.HighWatermark)
	var gross uint64
	for i, amount := range accrual {
		require.Positive(t, amount, "the accrual test settings must mint to all three BUFFER vaults")
		require.Equal(t, before.BufferBalances[i]+amount, after.BufferBalances[i], "BUFFER token account %s", after.BufferTokenAccounts[i])
		gross += amount
	}
	require.Equal(t, int64(before.Supply+gross)+bridgeDelta, int64(after.Supply))
	require.Equal(t, before.ExcludedSupply, after.ExcludedSupply)
	require.Equal(t, after.ExcludedTokenAccountBalance, after.ExcludedSupply)
	require.GreaterOrEqual(t, after.Supply, after.ExcludedSupply)
	require.Equal(t, after.Supply-after.ExcludedSupply, stats.CirculatingSupply)
	require.Equal(t, onreMulDiv(stats.CirculatingSupply, stats.NAV, onrePriceScale), stats.TVL)
	require.Equal(t, after.LastAccrualTimestamp, stats.LastUpdatedAt)
	require.Equal(t, slot, stats.LastUpdatedSlot)
	require.Equal(t, stats, after.LegacyMarketStats)
	return accrual
}

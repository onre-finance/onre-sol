// Run in the pinned Chainlink CCIP contracts/tests/ccip package.
package contracts

import (
	"encoding/binary"
	"math"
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
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_offramp"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_router"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/committee_verifier"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils/eth"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/ccip"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

const onreBridgeAmount = 1_000_000_000

type submitOnreBridge func(*testing.T, onreSnapshot, ccip.ResolveAccountsResult, ...solana.Instruction) *rpc.GetTransactionResult

func TestOnReBridge(t *testing.T) {
	env, fixture, pool := newOnreBridge(t, onreInitialUserFunds)
	registerOnrePool(t, env, fixture, &pool, config.EVMToken0AddressBytes, config.EVMRemotePoolAddressBytesTrim)
	submit := prepareOnreBridge(t, env, pool)
	t.Run("router v2 burns after settlement", func(t *testing.T) {
		sendOnreBridge(t, env, fixture, pool, submit, env.ValidEvmRawReceiverAddress[:], config.EVMToken0AddressBytes[12:])
	})
	t.Run("offramp v2 mints through multisig after settlement", func(t *testing.T) {
		extraData := tokens.ToBigEndianU256(onreMintDecimals)
		message := testutils.MinimalMessageV1(config.EvmChainSelector)
		encoded := onreInboundMessage(t, message, pool.Mint, testutils.User.PublicKey(),
			config.EVMRemotePoolAddressBytes, config.EVMToken0AddressBytes, extraData[:], onreBridgeAmount)
		receiveOnreBridge(t, env, fixture, pool, submit, encoded)
	})
}

func newOnreBridge(t *testing.T, userFunds uint64) (*testutils.TestEnv, *onreFixture, tokens.TokenPool) {
	t.Helper()
	env := newOnreBridgeEnv(t)
	user := testutils.User
	mint := solana.NewWallet().PrivateKey
	pool, err := tokens.NewTokenPool(config.SPLTokenProgram, config.CcipBurnMintTokenPoolProgram, mint.PublicKey())
	require.NoError(t, err)
	fixture := newOnreFixture(t, env.Ctx(), env.Client, user, mint, pool, userFunds)
	return env, fixture, pool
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

func prepareOnreBridge(t *testing.T, env *testutils.TestEnv, pool tokens.TokenPool) submitOnreBridge {
	t.Helper()
	ctx := env.Ctx()
	user := testutils.User

	// Build() initializes the verifier lane on the outbound path. Add its inbound signers.
	signerConfig, err := ccip.ResolveCVSetSignerConfigAccounts(ctx, env.Client, config.CommitteeVerifierProgram,
		committee_verifier.SetSignerConfigParams{
			SourceChainSelector: config.EvmChainSelector,
			Threshold:           1,
			Signers:             env.SignerAddresses,
		}, testutils.Admin.PublicKey(), logger.Test(t))
	require.NoError(t, err)
	testutils.SendAndConfirm(ctx, t, env.Client, []solana.Instruction{signerConfig.Ix}, testutils.Admin, config.DefaultCommitment)

	return func(t *testing.T, before onreSnapshot, resolved ccip.ResolveAccountsResult, instructions ...solana.Instruction) *rpc.GetTransactionResult {
		t.Helper()
		// The registry and the two upstream resolvers must provide the settlement accounts.
		require.Contains(t, resolved.LookupTables, pool.PoolLookupTable)
		lookupTables := make(map[solana.PublicKey]solana.PublicKeySlice, len(resolved.LookupTables))
		for _, address := range resolved.LookupTables {
			entries, err := common.GetAddressLookupTable(ctx, env.Client, address)
			require.NoError(t, err)
			lookupTables[address] = entries
		}
		require.Eventually(t, func() bool {
			now, err := onreClock(ctx, env.Client)
			return err == nil && now > before.LastAccrualTimestamp
		}, 15*time.Second, 200*time.Millisecond)

		instructions = append(instructions, resolved.Ix)
		return testutils.SendAndConfirmWithLookupTables(ctx, t, env.Client, instructions, user, config.DefaultCommitment, lookupTables, common.AddComputeUnitLimit(600_000))
	}
}

func sendOnreBridge(t *testing.T, env *testutils.TestEnv, fixture *onreFixture, pool tokens.TokenPool,
	submit submitOnreBridge, receiver, destToken []byte) (*protocol.Message, []byte, [32]byte) {
	t.Helper()
	ctx := env.Ctx()
	user := testutils.User
	message := ccip_router.Svm2AnyMessage{
		FeeToken: env.WSOL.Mint,
		Receiver: receiver,
		TokenAmounts: []ccip_router.SvmTokenAmount{
			{Token: pool.Mint, Amount: onreBridgeAmount},
		},
	}
	resolved, err := ccip.ResolveCcipSendV2Accounts(ctx, env.Client, config.CcipRouterProgram,
		config.EvmChainSelector, message, user.PublicKey(), logger.Test(t))
	require.NoError(t, err)
	approval, err := tokens.TokenApproveChecked(onreBridgeAmount, onreMintDecimals, pool.Program,
		fixture.UserTokenAccount, pool.Mint, config.BillingSignerPDA, user.PublicKey(), nil)
	require.NoError(t, err)

	before := fixture.snapshot(t, ctx, env.Client)
	result := submit(t, before, resolved, approval)
	event, err := common.ParseEventFromLogs(result.Meta.LogMessages, base_token_pool.ParseEvent_Burned)
	require.NoError(t, err)
	require.Equal(t, pool.Mint, event.Mint)
	require.Equal(t, pool.RouterSigner, event.Sender)
	require.Equal(t, uint64(onreBridgeAmount), event.Amount)

	tx, err := result.Transaction.GetTransaction()
	require.NoError(t, err)
	sent, err := common.ExtractCPIEvent(tx, result.Meta, config.CcipRouterProgram, ccip_router.ParseEvent_CcipMessageSentV2)
	require.NoError(t, err)
	require.NotEmpty(t, sent.EncodedMessage)
	decoded, err := protocol.DecodeMessage(sent.EncodedMessage)
	require.NoError(t, err)
	require.Equal(t, protocol.ChainSelector(config.SvmChainSelector), decoded.SourceChainSelector)
	require.Equal(t, user.PublicKey().Bytes(), []byte(decoded.Sender))
	require.Equal(t, protocol.ChainSelector(config.EvmChainSelector), decoded.DestChainSelector)
	require.Equal(t, message.Receiver, []byte(decoded.Receiver))
	transfer := decoded.TokenTransfer
	require.NotNil(t, transfer)
	require.Equal(t, uint8(1), transfer.Version)
	require.Equal(t, big.NewInt(onreBridgeAmount), transfer.Amount)
	require.Equal(t, pool.PoolConfig.Bytes(), []byte(transfer.SourcePoolAddress))
	require.Equal(t, pool.Mint.Bytes(), []byte(transfer.SourceTokenAddress))
	// The v2 EVM lane trims the ABI-padded token address to its 20-byte protocol width.
	require.Equal(t, destToken, []byte(transfer.DestTokenAddress))
	require.Equal(t, message.Receiver, []byte(transfer.TokenReceiver))
	decimals := tokens.ToBigEndianU256(onreMintDecimals)
	require.Equal(t, decimals[:], []byte(transfer.ExtraData))

	assertOnreBridge(t, fixture, pool, result, before, fixture.snapshot(t, ctx, env.Client),
		config.CcipRouterProgram, "LockOrBurnTokens", token.Instruction_Burn, -onreBridgeAmount)
	require.Zero(t, env.GetBalance(pool.PoolTokenAccount))
	require.Equal(t, eth.Keccak256(sent.EncodedMessage), sent.MessageId[:], "Router event message ID")
	return decoded, sent.EncodedMessage, sent.MessageId
}

func receiveOnreBridge(t *testing.T, env *testutils.TestEnv, fixture *onreFixture, pool tokens.TokenPool,
	submit submitOnreBridge, encoded []byte) *rpc.GetTransactionResult {
	t.Helper()
	ctx := env.Ctx()
	user := testutils.User
	messageID := [32]byte(eth.Keccak256(encoded))
	verification, err := testutils.SignCommitteeVerifierMessage(messageID, env.Signers, 1)
	require.NoError(t, err)
	inputs := ccip_offramp.ExecutionInputsV2{
		EncodedMessage:  encoded,
		Ccvs:            []solana.PublicKey{config.CommitteeVerifierProgram},
		VerifierResults: [][]byte{verification},
	}
	resolved, err := ccip.ResolveExecAccounts(ctx, env.Client, config.CcipOfframpProgram, inputs, user.PublicKey(), logger.Test(t))
	require.NoError(t, err)

	before := fixture.snapshot(t, ctx, env.Client)
	result := submit(t, before, resolved)
	event, err := common.ParseEventFromLogs(result.Meta.LogMessages, base_token_pool.ParseEvent_Minted)
	require.NoError(t, err)
	require.Equal(t, pool.Mint, event.Mint)
	require.Equal(t, pool.PoolSigner, event.Sender)
	require.Equal(t, user.PublicKey(), event.Recipient)
	require.Equal(t, uint64(onreBridgeAmount), event.Amount)

	assertOnreBridge(t, fixture, pool, result, before, fixture.snapshot(t, ctx, env.Client),
		config.CcipOfframpProgram, "ReleaseOrMintTokens", token.Instruction_MintTo, onreBridgeAmount)
	return result
}

func registerOnrePool(t *testing.T, env *testutils.TestEnv, fixture *onreFixture, pool *tokens.TokenPool, remoteToken, remotePool []byte) {
	t.Helper()
	ctx := env.Ctx()
	admin := testutils.Admin
	registryAdmin := testutils.CcipAdmin
	selector := uint64(config.EvmChainSelector)

	programData := testutils.GetProgramDataAddress(ctx, t, env.Client, pool.PoolProgram)
	initPool, err := burnmint_token_pool.NewInitializeInstruction(pool.PoolConfig, pool.Mint,
		admin.PublicKey(), solana.SystemProgramID, pool.PoolProgram, programData, pool.GlobalConfig)
	require.NoError(t, err)
	createPoolATA, poolATA, err := tokens.CreateAssociatedTokenAccount(pool.Program, pool.Mint, pool.PoolSigner, admin.PublicKey())
	require.NoError(t, err)
	pool.PoolTokenAccount = poolATA

	initRemote, err := burnmint_token_pool.NewInitChainRemoteConfigInstruction(selector, pool.Mint,
		burnmint_token_pool.RemoteConfig{
			TokenAddress: burnmint_token_pool.RemoteAddress{Address: remoteToken},
			Decimals:     onreMintDecimals,
		}, pool.PoolConfig, pool.Chain[selector], admin.PublicKey(), solana.SystemProgramID)
	require.NoError(t, err)
	appendRemote, err := burnmint_token_pool.NewAppendRemotePoolAddressesInstruction(selector, pool.Mint,
		[]burnmint_token_pool.RemoteAddress{{Address: remotePool}},
		pool.PoolConfig, pool.Chain[selector], admin.PublicKey(), solana.SystemProgramID)
	require.NoError(t, err)
	testutils.SendAndConfirm(ctx, t, env.Client, []solana.Instruction{initPool, createPoolATA, initRemote, appendRemote}, admin, config.DefaultCommitment)

	upstreamEntries := len(pool.ToTokenPoolEntries())
	for index, meta := range fixture.Extras {
		if meta.IsWritable {
			pool.WritableIndexes = append(pool.WritableIndexes, uint8(upstreamEntries+index))
		}
		pool.AdditionalAccounts = append(pool.AdditionalAccounts, meta.PublicKey)
	}
	require.Equal(t, []uint8{4, 7, 13, 17, 19, 20, 21, 22, 23}, pool.WritableIndexes)
	require.Contains(t, pool.AdditionalAccounts, fixture.MintMultisig)
	require.NoError(t, pool.SetupLookupTable(ctx, env.Client, admin))
	table, err := common.GetAddressLookupTable(ctx, env.Client, pool.PoolLookupTable)
	require.NoError(t, err)
	require.Equal(t, pool.ToTokenPoolEntries(), table)

	authority := admin.PublicKey()
	if fixture.configureRegistry != nil {
		authority = fixture.registryAuthority
	}
	propose, err := ccip_router.NewCcipAdminProposeAdministratorInstruction(authority,
		config.RouterConfigPDA, pool.AdminRegistryPDA, pool.Mint, registryAdmin.PublicKey(), solana.SystemProgramID)
	require.NoError(t, err)
	accept, err := ccip_router.NewAcceptAdminRoleTokenAdminRegistryInstruction(config.RouterConfigPDA,
		pool.AdminRegistryPDA, pool.Mint, authority)
	require.NoError(t, err)
	setPool, err := ccip_router.NewSetPoolInstruction(pool.WritableIndexes, config.RouterConfigPDA,
		pool.AdminRegistryPDA, pool.Mint, pool.PoolLookupTable, authority)
	require.NoError(t, err)
	setInterface, err := ccip_router.NewSetPoolInterfaceImplementationInstruction(
		ccip_router.SetPoolInterfaceImplementationParams{
			Mint:              pool.Mint,
			InterfaceVersion:  1,
			AccountResolution: ccip_router.ResolutionType_NoResolution,
		}, config.RouterConfigPDA, pool.AdminRegistryPDA, authority,
		config.RouterEventAuthorityPDA, config.CcipRouterProgram)
	require.NoError(t, err)
	if fixture.configureRegistry == nil {
		testutils.SendAndConfirm(ctx, t, env.Client, []solana.Instruction{propose, accept, setPool, setInterface},
			registryAdmin, config.DefaultCommitment, common.AddSigners(admin))
	} else {
		testutils.SendAndConfirm(ctx, t, env.Client, []solana.Instruction{propose}, registryAdmin, config.DefaultCommitment)
		fixture.configureRegistry([]solana.Instruction{accept, setPool, setInterface})
	}
	var registry ccip_router.TokenAdminRegistry
	require.NoError(t, common.GetAccountDataBorshIntoAnchor(ctx, env.Client, pool.AdminRegistryPDA, config.DefaultCommitment, &registry))
	require.Equal(t, authority, registry.Administrator)
	require.True(t, registry.PendingAdministrator.IsZero())
	require.Equal(t, pool.Mint, registry.Mint)
	require.Equal(t, pool.PoolLookupTable, registry.LookupTable)
	require.EqualValues(t, 1, registry.InterfaceVersion)
	require.False(t, registry.AccountResolutionEnabled)
}

func onreEVMAddress(t *testing.T, address []byte) []byte {
	t.Helper()
	if len(address) == 32 {
		require.Equal(t, make([]byte, 12), address[:12])
		address = address[12:]
	}
	require.Len(t, address, 20)
	return address
}

func onreInboundMessage(t *testing.T, message protocol.Message, mint, receiver solana.PublicKey,
	sourcePool, sourceToken, extraData []byte, amount uint64) []byte {
	t.Helper()
	destArgs := ccip.SVMExecutorArgs{SvmDestBlob: ccip_common.SvmDestBlob{
		UseAta: ccip_common.SvmTokenReceiverUsage_DeriveAtaDontCreate,
	}}
	destBlob, err := destArgs.BorshEncode()
	require.NoError(t, err)

	message.Receiver = solana.PublicKey{}.Bytes()
	message.Data = nil
	message.DataLength = 0
	message.CcipReceiveGasLimit = 0
	message.DestBlob = destBlob
	message.DestBlobLength = uint16(len(destBlob))
	message.TokenTransfer = &protocol.TokenTransfer{
		Version:                  1,
		Amount:                   new(big.Int).SetUint64(amount),
		SourcePoolAddress:        sourcePool,
		SourcePoolAddressLength:  uint8(len(sourcePool)),
		SourceTokenAddress:       sourceToken,
		SourceTokenAddressLength: uint8(len(sourceToken)),
		DestTokenAddress:         mint.Bytes(),
		DestTokenAddressLength:   uint8(len(mint)),
		TokenReceiver:            receiver.Bytes(),
		TokenReceiverLength:      uint8(len(receiver)),
		ExtraData:                extraData[:],
		ExtraDataLength:          uint16(len(extraData)),
	}
	message.TokenTransferLength = uint16(len(sourcePool) + len(sourceToken) + len(mint) + len(receiver) + len(extraData))
	encoded, err := message.Encode()
	require.NoError(t, err)
	return encoded
}

func assertOnreBridge(t *testing.T, fixture *onreFixture, pool tokens.TokenPool, result *rpc.GetTransactionResult, before, after onreSnapshot,
	ramp solana.PublicKey, poolInstruction string, tokenOpcode byte, bridgeDelta int64) {
	t.Helper()

	logs := result.Meta.LogMessages
	for _, entry := range []string{
		"Program " + ramp.String() + " invoke [1]",
		"Program " + pool.PoolProgram.String() + " invoke [2]",
		"Program log: Instruction: " + poolInstruction,
		"Program " + fixture.Extras[0].PublicKey.String() + " invoke [3]",
		"Program log: Instruction: SettleManagedTokenBufferForBridge",
		"Program " + fixture.Extras[0].PublicKey.String() + " success",
		"Program " + pool.Program.String() + " invoke [3]",
		"Program " + pool.PoolProgram.String() + " success",
	} {
		i := slices.Index(logs, entry)
		require.NotEqual(t, -1, i, "expected log in sequence: %s\n%v", entry, result.Meta.LogMessages)
		logs = logs[i+1:]
	}

	accrual := assertOnreAccounting(t, fixture, before, after, result.Slot, bridgeDelta)
	tx, err := result.Transaction.GetTransaction()
	require.NoError(t, err)
	keys := common.GetAllKeys(tx, result.Meta)
	accountKeys := func(indices []uint16) []solana.PublicKey {
		accounts := make([]solana.PublicKey, len(indices))
		for i, index := range indices {
			accounts[i] = keys[index]
		}
		return accounts
	}
	mintAuthority, _, err := solana.FindProgramAddress([][]byte{[]byte("mint_authority")}, onreProgramID)
	require.NoError(t, err)
	settledSupplyChange := byte(0)
	bridgeAccounts := []solana.PublicKey{pool.Mint, fixture.UserTokenAccount, fixture.MintMultisig, pool.PoolSigner}
	if tokenOpcode == token.Instruction_Burn {
		settledSupplyChange = 1
		bridgeAccounts = []solana.PublicKey{pool.PoolTokenAccount, pool.Mint, pool.PoolSigner}
	}
	settleData, err := onreInstruction("settle_managed_token_buffer_for_bridge",
		binary.LittleEndian.AppendUint64([]byte{settledSupplyChange}, onreBridgeAmount)).Data()
	require.NoError(t, err)
	settleAccounts := []solana.PublicKey{pool.PoolSigner}
	for _, account := range fixture.Extras[1:] {
		settleAccounts = append(settleAccounts, account.PublicKey)
	}
	expectedMints := make(map[solana.PublicKey]uint64, len(accrual))
	for i, amount := range accrual {
		if amount > 0 {
			expectedMints[after.BufferTokenAccounts[i]] = amount
		}
	}
	settled, bridged := false, false
	for _, group := range result.Meta.InnerInstructions {
		if keys[tx.Message.Instructions[group.Index].ProgramIDIndex] != ramp {
			continue
		}
		for _, ix := range group.Instructions {
			switch {
			case keys[ix.ProgramIDIndex] == onreProgramID && ix.StackHeight == 3:
				require.False(t, settled, "expected exactly one OnRe settlement CPI")
				require.Equal(t, settleData, []byte(ix.Data))
				require.Equal(t, settleAccounts, accountKeys(ix.Accounts))
				settled = true
			case keys[ix.ProgramIDIndex] == pool.Program && ix.StackHeight == 4 && len(ix.Data) == 10 && ix.Data[0] == token.Instruction_MintToChecked:
				require.True(t, settled && !bridged, "BUFFER accrual must run inside bridge settlement")
				accounts := accountKeys(ix.Accounts)
				require.Len(t, accounts, 4)
				require.Equal(t, []solana.PublicKey{pool.Mint, accounts[1], fixture.MintMultisig, mintAuthority}, accounts)
				amount, expected := expectedMints[accounts[1]]
				require.True(t, expected, "unexpected BUFFER mint to %s", accounts[1])
				require.Equal(t, amount, binary.LittleEndian.Uint64(ix.Data[1:9]))
				require.EqualValues(t, onreMintDecimals, ix.Data[9])
				delete(expectedMints, accounts[1])
			case keys[ix.ProgramIDIndex] == pool.Program && ix.StackHeight == 3 && len(ix.Data) == 9 && ix.Data[0] == tokenOpcode:
				require.True(t, settled, "bridge supply change ran before OnRe settlement")
				require.False(t, bridged, "expected exactly one bridge supply change")
				require.Equal(t, uint64(onreBridgeAmount), binary.LittleEndian.Uint64(ix.Data[1:]))
				require.Equal(t, bridgeAccounts, accountKeys(ix.Accounts))
				bridged = true
			}
		}
	}
	require.True(t, bridged, "expected the pool's SPL bridge mint or burn CPI")
	require.Empty(t, expectedMints, "expected every nonzero BUFFER mint through the multisig")
	raw, err := tx.MarshalBinary()
	require.NoError(t, err)
	lookups := tx.Message.GetAddressTableLookups()
	require.Contains(t, lookups.GetTableIDs(), pool.PoolLookupTable)
	require.NotNil(t, result.Meta.ComputeUnitsConsumed)
	t.Logf("signature=%s compute=%d bytes=%d static accounts=%d lookup tables=%d lookup accounts=%d supply=%d to %d reserve accrual=%d management fee=%d performance fee=%d excluded=%d circulating=%d",
		tx.Signatures[0], *result.Meta.ComputeUnitsConsumed, len(raw), len(tx.Message.AccountKeys),
		len(lookups), lookups.NumLookups(), before.Supply, after.Supply, accrual[0], accrual[1], accrual[2], after.ExcludedSupply, after.MarketStats.CirculatingSupply)
}

func assertOnreAccounting(t *testing.T, fixture *onreFixture, before, after onreSnapshot, slot uint64, bridgeDelta int64) [3]uint64 {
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
		require.Equal(t, before.BufferBalances[i]+amount, after.BufferBalances[i], "BUFFER token account %s", after.BufferTokenAccounts[i])
		gross += amount
	}
	if !fixture.mainnet {
		// The synthetic fixture uses a flat Pricer, 100% gross APR and zero fees.
		elapsed := uint64(after.LastAccrualTimestamp - before.LastAccrualTimestamp)
		require.Greater(t, after.BufferBalances[0], before.BufferBalances[0])
		require.Equal(t, before.Supply*elapsed/31_536_000, accrual[0])
		require.Equal(t, onreExcludedFunds, after.ExcludedSupply)
	}
	if fixture.expectFeeAccrual {
		for _, amount := range accrual {
			require.Positive(t, amount, "fork-only policy must mint to all three BUFFER vaults")
		}
	}
	require.Equal(t, int64(before.Supply+gross)+bridgeDelta, int64(after.Supply))
	require.Equal(t, before.ExcludedSupply, after.ExcludedSupply)
	require.Equal(t, after.ExcludedTokenAccountBalance, after.ExcludedSupply)
	require.GreaterOrEqual(t, after.Supply, after.ExcludedSupply)
	require.Equal(t, after.Supply-after.ExcludedSupply, stats.CirculatingSupply)
	require.Equal(t, onreMulDiv(stats.CirculatingSupply, stats.NAV, 1_000_000_000), stats.TVL)
	require.Equal(t, after.LastAccrualTimestamp, stats.LastUpdatedAt)
	require.Equal(t, slot, stats.LastUpdatedSlot)
	require.Equal(t, stats, after.LegacyMarketStats)
	return accrual
}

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
	const secondsPerDay = 86_400
	const secondsPerYear = 365 * secondsPerDay
	const aprScale = 1_000_000
	dailyFactor := 1 + float64(active.APR)/(365*aprScale)
	stepEnd := ((timestamp-active.BaseTime)/active.PriceFixDuration + 1) * active.PriceFixDuration
	dayNAV := math.Round(float64(active.BasePrice) * math.Pow(dailyFactor, float64(stepEnd/secondsPerDay)))
	partialNAV := math.Round((math.Round(dayNAV*dailyFactor) - dayNAV) * float64(stepEnd%secondsPerDay) / secondsPerDay)
	nav := uint64(dayNAV + partialNAV)
	apy := uint64(math.Round((math.Pow(dailyFactor, 365) - 1) * aprScale))

	var gross, management, performance uint64
	elapsed := uint64(now - before.LastAccrualTimestamp)
	if before.GrossAPR > active.APR {
		delta := before.GrossAPR - active.APR
		// Accrue against the previous BUFFER baseline, discounted by target NAV growth.
		gross = onreMulDiv(before.PreviousSupply, delta*elapsed, secondsPerYear*aprScale+active.APR*elapsed)
		management = onreMulDiv(gross, min(uint64(before.ManagementFeeBPS)*100, delta), delta)
		if !before.HighWatermarkEnabled || (before.HighWatermark != 0 && nav >= before.HighWatermark) {
			performance = onreMulDiv(gross-management, uint64(before.PerformanceFeeBPS), 10_000)
		}
	}
	return [3]uint64{gross - management - performance, management, performance}, nav, apy
}

func onreMulDiv(x, y, denominator uint64) uint64 {
	product := new(big.Int).Mul(new(big.Int).SetUint64(x), new(big.Int).SetUint64(y))
	return product.Quo(product, new(big.Int).SetUint64(denominator)).Uint64()
}

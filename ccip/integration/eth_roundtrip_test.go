// Run in the pinned Chainlink CCIP contracts/tests/ccip package.
package contracts

import (
	"fmt"
	"math/big"
	"testing"

	"github.com/gagliardetto/solana-go/rpc"
	"github.com/smartcontractkit/chainlink-ccv/protocol"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_offramp"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils/eth"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

func TestOnReEthereumRoundTrip(t *testing.T) {
	rpcURL := localEthereumAnvil(t)
	env, fixture, pool := newOnreBridge(t, 0)
	runOnReEthereumRoundTrip(t, rpcURL, env, fixture, pool)
}

func runOnReEthereumRoundTrip(t *testing.T, rpcURL string, env *testutils.TestEnv, fixture *onreFixture, pool tokens.TokenPool) {
	t.Helper()
	ctx := env.Ctx()
	user := testutils.User.PublicKey()

	encoded, messageID := sendFromEthereum(t, rpcURL, pool.Mint, pool.PoolConfig, user)
	message := decodeEthereumMessage(t, encoded, messageID, pool)
	transfer := message.TokenTransfer

	remotePool := onreEVMAddress(t, transfer.SourcePoolAddress)
	remoteToken := onreEVMAddress(t, transfer.SourceTokenAddress)
	remoteUser := onreEVMAddress(t, message.Sender)
	registerOnrePool(t, env, fixture, &pool, transfer.SourceTokenAddress, remotePool)
	submit := prepareOnreBridge(t, env, pool)
	require.Zero(t, fixture.snapshot(t, ctx, env.Client).UserBalance)
	result := receiveOnreBridge(t, env, fixture, pool, submit, encoded)
	require.Equal(t, uint64(onreBridgeAmount), fixture.snapshot(t, ctx, env.Client).UserBalance)
	assertSolanaExecuted(t, result, message, messageID)
	t.Logf("Ethereum to Solana message ID 0x%x", messageID)

	decoded, returned, returnID := sendOnreBridge(t, env, fixture, pool, submit, remoteUser, remoteToken)
	require.Zero(t, fixture.snapshot(t, ctx, env.Client).UserBalance)
	require.Equal(t, protocol.SequenceNumber(1), decoded.SequenceNumber)
	require.Equal(t, config.CcipRouterProgram.Bytes(), []byte(decoded.OnRampAddress))
	require.Equal(t, ethOffRamp.Bytes(), []byte(decoded.OffRampAddress))
	t.Logf("Solana to Ethereum message ID 0x%x", returnID)
	receiveOnEthereum(t, rpcURL, encoded, returned, returnID)
}

// decodeEthereumMessage checks the message Solana is about to execute against its own accounts.
func decodeEthereumMessage(t *testing.T, encoded []byte, messageID [32]byte, pool tokens.TokenPool) *protocol.Message {
	t.Helper()
	require.Equal(t, messageID[:], eth.Keccak256(encoded))
	message, err := protocol.DecodeMessage(encoded)
	require.NoError(t, err)
	require.Equal(t, protocol.ChainSelector(ethSourceSelector), message.SourceChainSelector)
	require.Equal(t, protocol.ChainSelector(ethSolanaSelector), message.DestChainSelector)
	require.Equal(t, evmPad(ethereumMainnet.onRamp.Bytes()), []byte(message.OnRampAddress))
	require.Equal(t, config.CcipOfframpProgram.Bytes(), []byte(message.OffRampAddress))
	require.NotZero(t, message.SequenceNumber)
	require.Empty(t, message.Data)
	transfer := message.TokenTransfer
	require.NotNil(t, transfer)
	require.Equal(t, uint8(ccipTokenTransferVersion), transfer.Version)
	require.Equal(t, big.NewInt(onreBridgeAmount), transfer.Amount)
	require.Equal(t, pool.Mint.Bytes(), []byte(transfer.DestTokenAddress))
	require.Equal(t, testutils.User.PublicKey().Bytes(), []byte(transfer.TokenReceiver))
	decimals := tokens.ToBigEndianU256(onreMintDecimals)
	require.Equal(t, decimals[:], []byte(transfer.ExtraData))
	return message
}

// assertSolanaExecuted checks the OffRamp's own event, which carries the source message ID.
func assertSolanaExecuted(t *testing.T, result *rpc.GetTransactionResult, message *protocol.Message, messageID [32]byte) {
	t.Helper()
	tx, err := result.Transaction.GetTransaction()
	require.NoError(t, err)
	executed, err := common.ExtractCPIEvent(tx, result.Meta, config.CcipOfframpProgram, func(data []byte) (*ccip_offramp.ExecutionStateChangedV2, error) {
		event, err := ccip_offramp.ParseEvent_ExecutionStateChangedV2(data)
		if err == nil && event.State != ccip_offramp.MessageExecutionState_Success {
			return nil, fmt.Errorf("execution state %s", event.State)
		}
		return event, err
	})
	require.NoError(t, err)
	require.Equal(t, messageID, executed.MessageId)
	require.Equal(t, uint64(message.SourceChainSelector), executed.SourceChainSelector)
	require.Equal(t, uint64(message.SequenceNumber), executed.MessageNumber)
}

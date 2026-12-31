// run.sh copies these files into the pinned Chainlink CCIP contracts/tests/ccip package.
package contracts

import (
	"fmt"
	"math/big"
	"testing"

	"github.com/gagliardetto/solana-go/rpc"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccv/protocol"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/gobindings/v2/latest/ccip_offramp"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils/eth"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

// TestOnReMainnetRoundTrip starts from the programs and accounts deployed on mainnet, upgrades
// onreapp, takes ONyc through the transition checklist, then bridges 1 ONyc from Ethereum to
// Solana and back on CCIP pool interface 1, on interface 2 and back on interface 1. The step
// numbers are those of docs/MODULAR_TRANSITION_CHECKLIST.md.
func TestOnReMainnetRoundTrip(t *testing.T) {
	ethereumURL := startEthereumFork(t)
	prepareMainnetFork(t)
	env := newOnreBridgeEnv(t)

	upgradeOnreapp(t, env) // Step 2.

	transition := newOnreTransition(t, env)
	transition.registerWithMintLimits()      // Steps 3 and 4.
	transition.createPricerFromMainOffer()   // Step 5.
	transition.createPerMintAccounts()       // Steps 6, 7 and 8.
	transition.createMintMultisig()          // Step 9.
	transition.switchBufferAndRetireOffers() // Steps 18, 19 and 20.

	lane := connectEthereum(t, ethereumURL, transition.pool.Mint, transition.pool.PoolConfig)
	transition.connectPool(lane.poolAddress) // Step 26.
	transition.moveMintAuthorityToMultisig() // Step 27.
	transition.createUserTokenAccount()      // Refreshes the market stats, step 21.
	transition.assertStartingState()         // Part of step 25; each transfer checks the NAV.
	transition.enableBufferAccrual()         // The settings instruction of step 22.

	transition.trustInboundVerifier()
	bridgeRoundTrip(t, transition.onreFork, lane, ethereumURL, 1)
	transition.moveToInterfaceV2()
	bridgeRoundTrip(t, transition.onreFork, lane, ethereumURL, 2)
	transition.returnToInterfaceV1()
	bridgeRoundTrip(t, transition.onreFork, lane, ethereumURL, 3)
}

// bridgeRoundTrip expects the Solana Router to give its message the sequence number.
func bridgeRoundTrip(t *testing.T, fork *onreFork, lane *ethereumLane, ethereumURL string, sequence protocol.SequenceNumber) {
	t.Helper()
	encoded, messageID := lane.send(testutils.User.PublicKey())
	message := decodeEthereumMessage(t, encoded, messageID, fork.pool)
	remotePool := trimEVMAddress(t, message.TokenTransfer.SourcePoolAddress)
	require.Equal(t, lane.poolAddress.Bytes(), remotePool)
	remoteToken := trimEVMAddress(t, message.TokenTransfer.SourceTokenAddress)
	remoteUser := trimEVMAddress(t, message.Sender)

	require.Zero(t, fork.snapshot().UserBalance)
	result := fork.receive(encoded)
	require.Equal(t, uint64(onreBridgeAmount), fork.snapshot().UserBalance)
	assertSolanaExecuted(t, result, message, messageID)
	t.Logf("Ethereum to Solana message ID 0x%x execution gas limit %d", messageID, message.ExecutionGasLimit)

	if fork.poolInterface == onrePoolInterfaceV2 {
		fork.simulateLegacySend(remoteUser)
	}
	decoded, returned, returnID := fork.send(remoteUser, remoteToken)
	require.Zero(t, fork.snapshot().UserBalance)
	require.Equal(t, sequence, decoded.SequenceNumber)
	require.Equal(t, config.CcipRouterProgram.Bytes(), []byte(decoded.OnRampAddress))
	require.Equal(t, ethOffRamp.Bytes(), []byte(decoded.OffRampAddress))
	t.Logf("Solana to Ethereum message ID 0x%x execution gas limit %d", returnID, decoded.ExecutionGasLimit)
	receiveOnEthereum(t, ethereumURL, encoded, returned, returnID)
}

// decodeEthereumMessage checks the message Solana is about to execute against its own accounts.
func decodeEthereumMessage(t *testing.T, encoded []byte, messageID [32]byte, pool tokens.TokenPool) *protocol.Message {
	t.Helper()
	require.Equal(t, messageID[:], eth.Keccak256(encoded))
	message, err := protocol.DecodeMessage(encoded)
	require.NoError(t, err)
	require.Equal(t, protocol.ChainSelector(ethereumSelector), message.SourceChainSelector)
	require.Equal(t, protocol.ChainSelector(solanaSelector), message.DestChainSelector)
	require.Equal(t, evmPad(ethOnRamp.Bytes()), []byte(message.OnRampAddress))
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

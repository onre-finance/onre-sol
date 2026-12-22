package contracts

import (
	"testing"

	"github.com/smartcontractkit/chainlink-ccv/protocol"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

// CCIP chain selectors of the public testnet lane that the Base fork uses. The Solana side of
// this test keeps upstream's local fixture selectors.
const (
	onreBaseSepoliaSelector  uint64 = 10_344_971_235_874_465_080
	onreSolanaDevnetSelector uint64 = 16_423_721_717_087_811_551
)

// baseTransfer is what one direction of the bridge hands to the other. Addresses keep the
// width their source chain emits.
type baseTransfer struct {
	Token, Pool, Sender, Receiver, DestToken, ExtraData, MessageID, OnRamp []byte
	Amount, SourceSelector, DestSelector, Sequence                         uint64
}

func TestOnReRoundTrip(t *testing.T) {
	rpcURL := localBaseAnvil(t)
	env, fixture, pool := newOnreBridge(t, 0)
	ctx := env.Ctx()
	user := testutils.User.PublicKey()

	sent := sendFromBase(t, rpcURL, pool.Mint, pool.PoolConfig, user)
	require.Equal(t, onreBaseSepoliaSelector, sent.SourceSelector)
	require.Equal(t, onreSolanaDevnetSelector, sent.DestSelector)
	require.Equal(t, uint64(onreBridgeAmount), sent.Amount)
	require.Equal(t, pool.Mint.Bytes(), sent.DestToken)
	require.Equal(t, user.Bytes(), sent.Receiver)
	require.Len(t, sent.MessageID, 32)
	require.NotZero(t, sent.Sequence)
	decimals := tokens.ToBigEndianU256(onreMintDecimals)
	require.Equal(t, decimals[:], sent.ExtraData)

	// A v1.6 source encodes its EVM pool address as a 32-byte ABI word. The
	// Solana registry stores the native 20-byte pool address for matching.
	poolAddress := onreEVMAddress(t, sent.Pool)
	tokenAddress := onreEVMAddress(t, sent.Token)
	receiverAddress := onreEVMAddress(t, sent.Sender)
	registerOnrePool(t, env, fixture, &pool, sent.Token, poolAddress)
	submit := prepareOnreBridge(t, env, pool)

	// Relay the Base v1.6 event into the local v2 verifier envelope. The
	// selectors and ramps are local fixture values, and v2 hashes its own
	// message envelope. The source sequence, sender and token fields come
	// from the EVM receipt. This is a token-only transfer to an existing ATA.
	message := testutils.MinimalMessageV1(config.EvmChainSelector)
	message.SequenceNumber = protocol.SequenceNumber(sent.Sequence)
	message.Sender = sent.Sender
	message.SenderLength = uint8(len(sent.Sender))
	encoded := onreInboundMessage(t, message, pool.Mint, user, sent.Pool, sent.Token, sent.ExtraData, sent.Amount)
	require.Zero(t, fixture.snapshot(t, ctx, env.Client).UserBalance)
	receiveOnreBridge(t, env, fixture, pool, submit, encoded)
	require.Equal(t, sent.Amount, fixture.snapshot(t, ctx, env.Client).UserBalance)

	// Relay the actual Router event in the other direction. sendOnreBridge
	// verifies the fixture selectors before mapping them to the fork lane.
	decoded, _, messageID := sendOnreBridge(t, env, fixture, pool, submit, receiverAddress, tokenAddress)
	require.Zero(t, fixture.snapshot(t, ctx, env.Client).UserBalance)
	require.Zero(t, env.GetBalance(pool.PoolTokenAccount))
	require.Equal(t, protocol.SequenceNumber(1), decoded.SequenceNumber)
	transfer := decoded.TokenTransfer
	back := baseTransfer{
		Token: transfer.SourceTokenAddress, Pool: transfer.SourcePoolAddress,
		Sender: decoded.Sender, Receiver: transfer.TokenReceiver,
		DestToken: transfer.DestTokenAddress, ExtraData: transfer.ExtraData,
		MessageID: messageID[:], OnRamp: decoded.OnRampAddress, Amount: transfer.Amount.Uint64(),
		SourceSelector: onreSolanaDevnetSelector, DestSelector: onreBaseSepoliaSelector,
		Sequence: uint64(decoded.SequenceNumber),
	}
	receiveOnBase(t, rpcURL, sent, back)
}

package contracts

import (
	"encoding/binary"
	"math/big"
	"testing"

	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/gagliardetto/solana-go"
	"github.com/stretchr/testify/require"

	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/burn_mint_token_pool"
	onrampbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/onramp"
	"github.com/smartcontractkit/chainlink-ccv/protocol"
)

// CCIP chain selectors of the Ethereum to Solana mainnet lane. ethereum.patch gives the
// local Solana programs the same selectors.
const (
	ethSourceSelector uint64 = 5_009_297_550_715_157_269
	ethSolanaSelector uint64 = 124_615_329_519_749_607
)

const (
	ethOnRampVersion = "OnRamp 2.0.0"
	ethPoolVersion   = "BurnMintTokenPool 2.0.0"

	// Test yield of the forked BUFFER: 20% a year at the 6-decimal APR scale.
	ethBufferGrossAPR = 200_000

	// Tags of upstream's ExtraArgsCodec.sol. The codec packs its fields without ABI padding.
	genericExtraArgsV3Tag = "0xa69dd4aa"
	svmExecutorArgsV1Tag  = "0x1a2b3c4d"
	// gasLimit (4), requestedFinalityConfig (4), ccvsLength (1) and executorLength (1).
	genericExtraArgsV3HeadBytes = 4 + 4 + 1 + 1
	// useATA (1), accountIsWritableBitmap (8) and accountsLength (1).
	svmExecutorArgsV1BodyBytes = 1 + 8 + 1

	// Version byte that leads an encoded CCIP v2 message.
	ccipMessageVersion = 1
)

var ethereumMainnet = evmNetwork{
	name: "Ethereum", chainID: 1,
	envPrefix: "CCIP_ETHEREUM", defaultRPC: "https://ethereum-rpc.publicnode.com", defaultBlock: "26679399",
	selector: ethSourceSelector, solanaSelector: ethSolanaSelector,
	token:          common.HexToAddress("0xaD6cbfC79DA040713BFFB939f16927c15BAdc837"),
	controller:     common.HexToAddress("0xf199FC4f70a020745c41aa452A0dc43DB9a2ca2D"),
	admin:          common.HexToAddress("0xbD590530dC8AD7427a526Bd071e4f3B6047B605E"),
	router:         common.HexToAddress("0x80226fc0Ee2b096224EeAc085Bb9a8cba1146f7D"),
	onRamp:         common.HexToAddress("0xc3423F3FB30857D9C14717b119884b1B63d250b7"),
	registryModule: common.HexToAddress("0x4855174E9479E211337832E109E7721d43A4CA64"),
	wrappedNative:  common.HexToAddress("0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2"),
}

func localEthereumAnvil(t *testing.T) string {
	t.Helper()
	localURL := startAnvilFork(t, ethereumMainnet)
	// ONyc's controller is unset at the pinned block. The test configures it on the fork.
	checkAnvilContracts(t, localURL, ethereumMainnet, common.Address{})
	return localURL
}

// sendFromEthereum bridges 1 ONyc from an Ethereum fork towards Solana over the CCIP 2.0
// lane. The fork predates ONyc's onboarding, so it first activates the BUFFER and deploys
// and registers a pool.
func sendFromEthereum(t *testing.T, rpcURL string, mint, poolConfig, receiver solana.PublicKey) (encoded []byte, messageID [32]byte) {
	t.Helper()
	send := newEVMSend(t, rpcURL, ethereumMainnet, mint, poolConfig)
	send.assertTokenAdmin()
	require.Equal(t, int64(onreMintDecimals), send.callUint(send.address, "decimals()").Int64())
	ramp, lane := openEthereumOnRamp(t, send)

	send.impersonateActors()
	activateEthereumBuffer(t, send)
	pool := deployEthereumPool(t, send)
	send.authorizePool()
	connectEthereumPool(t, send, pool, ramp)
	send.fundSender()

	destBlob := encodeSVMExecutorArgsV1()
	message := send.message(encodeGenericExtraArgsV3(destBlob, receiver))
	quote := send.quote(message)
	send.advanceNextBlock()
	receipt, bufferMinted := send.ccipSend(message, quote)
	require.Positive(t, bufferMinted.Sign(), "Ethereum BUFFER accrued before the bridge burn")

	sent := parseEthereumMessageSent(t, send, ramp, receipt)
	decoded := assertEthereumMessage(t, send, lane, sent, message.Receiver, destBlob, receiver)
	t.Logf("Ethereum Router send %s message %x sequence %d gas %d", receipt.TxHash, sent.MessageId, decoded.SequenceNumber, receipt.GasUsed)
	return sent.EncodedMessage, sent.MessageId
}

// openEthereumOnRamp checks the deployed lane and finds the registry through its OnRamp.
func openEthereumOnRamp(t *testing.T, send *evmSend) (*onrampbinding.OnRamp, onrampbinding.OnRampDestChainConfig) {
	t.Helper()
	opts := send.callOpts()
	ramp, err := onrampbinding.NewOnRamp(send.network.onRamp, send.eth)
	require.NoError(t, err)
	version, err := ramp.TypeAndVersion(opts)
	require.NoError(t, err)
	require.Equal(t, ethOnRampVersion, version)
	static, err := ramp.GetStaticConfig(opts)
	require.NoError(t, err)
	require.Equal(t, send.network.selector, static.ChainSelector)
	lane, err := ramp.GetDestChainConfig(opts, send.network.solanaSelector)
	require.NoError(t, err)
	require.Equal(t, send.network.router, lane.Router)
	require.Equal(t, uint8(solana.PublicKeyLength), lane.AddressBytesLength)
	require.True(t, lane.TokenReceiverAllowed)
	require.Len(t, lane.OffRamp, solana.PublicKeyLength)
	send.useRegistry(static.TokenAdminRegistry)
	return ramp, lane
}

// activateEthereumBuffer connects ONyc to the deployed Diamond, which it does not have as a
// controller at the pinned block.
func activateEthereumBuffer(t *testing.T, send *evmSend) {
	t.Helper()
	admin := send.network.admin
	require.Equal(t, common.Address{}, send.callAddress(send.address, "bufferController()"))
	send.tx(admin, &send.controller, evmCalldata("initializeBuffer(address)", send.address.Bytes()), nil)
	send.tx(admin, &send.address, evmCalldata("setBufferController(address)", send.controller.Bytes()), nil)
	send.tx(admin, &send.controller, evmCalldata("setBufferGrossApr(address,uint64)", send.address.Bytes(), big.NewInt(ethBufferGrossAPR).Bytes()), nil)
	require.Equal(t, send.controller, send.callAddress(send.address, "bufferController()"))
}

func deployEthereumPool(t *testing.T, send *evmSend) *poolbinding.BurnMintTokenPool {
	t.Helper()
	noPoolHooks := common.Address{}
	send.deployPool(poolbinding.BurnMintTokenPoolMetaData, send.address, uint8(onreMintDecimals), noPoolHooks, send.rmn, send.network.router)
	pool, err := poolbinding.NewBurnMintTokenPool(send.pool, send.eth)
	require.NoError(t, err)
	version, err := pool.TypeAndVersion(send.callOpts())
	require.NoError(t, err)
	require.Equal(t, ethPoolVersion, version)
	return pool
}

// connectEthereumPool points the pool at Solana, makes it the token's pool and reads both back.
func connectEthereumPool(t *testing.T, send *evmSend, pool *poolbinding.BurnMintTokenPool, ramp *onrampbinding.OnRamp) {
	t.Helper()
	rateLimit := poolbinding.RateLimiterConfig{IsEnabled: true, Capacity: big.NewInt(evmRateLimitCapacity), Rate: big.NewInt(evmRateLimitRate)}
	update := poolbinding.TokenPoolChainUpdate{
		RemoteChainSelector:       send.network.solanaSelector,
		RemotePoolAddresses:       [][]byte{send.solanaPool[:]},
		RemoteTokenAddress:        send.solanaMint[:],
		OutboundRateLimiterConfig: rateLimit,
		InboundRateLimiterConfig:  rateLimit,
	}
	send.tx(send.sender, &send.pool, evmPack(t, poolbinding.BurnMintTokenPoolMetaData, "applyChainUpdates", []uint64{}, []poolbinding.TokenPoolChainUpdate{update}), nil)
	send.registerPool()

	opts := send.callOpts()
	registeredPool, err := ramp.GetPoolBySourceToken(opts, send.network.solanaSelector, send.address)
	require.NoError(t, err)
	require.Equal(t, send.pool, registeredPool)
	remoteToken, err := pool.GetRemoteToken(opts, send.network.solanaSelector)
	require.NoError(t, err)
	require.Equal(t, send.solanaMint[:], remoteToken)
	remotePools, err := pool.GetRemotePools(opts, send.network.solanaSelector)
	require.NoError(t, err)
	require.Equal(t, [][]byte{send.solanaPool[:]}, remotePools)
}

// encodeSVMExecutorArgsV1 leaves every field zero: derive the receiver's ATA and pass no
// callback accounts.
func encodeSVMExecutorArgsV1() []byte {
	return append(common.FromHex(svmExecutorArgsV1Tag), make([]byte, svmExecutorArgsV1BodyBytes)...)
}

// encodeGenericExtraArgsV3 uses no callback gas and the lane's default finality, verifiers
// and executor.
func encodeGenericExtraArgsV3(executorArgs []byte, tokenReceiver solana.PublicKey) []byte {
	encoded := append(common.FromHex(genericExtraArgsV3Tag), make([]byte, genericExtraArgsV3HeadBytes)...)
	encoded = binary.BigEndian.AppendUint16(encoded, uint16(len(executorArgs)))
	encoded = append(encoded, executorArgs...)
	encoded = append(encoded, byte(len(tokenReceiver)))
	encoded = append(encoded, tokenReceiver[:]...)
	return binary.BigEndian.AppendUint16(encoded, 0) // No token args.
}

func parseEthereumMessageSent(t *testing.T, send *evmSend, ramp *onrampbinding.OnRamp, receipt *types.Receipt) *onrampbinding.OnRampCCIPMessageSent {
	t.Helper()
	rampABI, err := onrampbinding.OnRampMetaData.GetAbi()
	require.NoError(t, err)
	log := requireSingleLog(t, receipt, send.network.onRamp, rampABI.Events["CCIPMessageSent"].ID, "v2 CCIPMessageSent")
	sent, err := ramp.ParseCCIPMessageSent(*log)
	require.NoError(t, err)
	require.Equal(t, send.network.solanaSelector, sent.DestChainSelector)
	require.Equal(t, send.sender, sent.Sender)
	require.Zero(t, sent.TokenAmountBeforeTokenPoolFees.Cmp(send.amount))
	require.Equal(t, sent.MessageId, [32]byte(crypto.Keccak256Hash(sent.EncodedMessage)))
	return sent
}

// assertEthereumMessage checks the encoded v2 message, which Solana receives unchanged. lane
// is the OnRamp's configuration before the send.
func assertEthereumMessage(t *testing.T, send *evmSend, lane onrampbinding.OnRampDestChainConfig, sent *onrampbinding.OnRampCCIPMessageSent, receiver, destBlob []byte, tokenReceiver solana.PublicKey) *protocol.Message {
	t.Helper()
	decoded, err := protocol.DecodeMessage(sent.EncodedMessage)
	require.NoError(t, err)
	require.Equal(t, uint8(ccipMessageVersion), decoded.Version)
	require.Equal(t, send.network.selector, uint64(decoded.SourceChainSelector))
	require.Equal(t, send.network.solanaSelector, uint64(decoded.DestChainSelector))
	require.Equal(t, lane.MessageNumber+1, uint64(decoded.SequenceNumber))
	require.Equal(t, evmPad(send.network.onRamp.Bytes()), []byte(decoded.OnRampAddress))
	require.Equal(t, lane.OffRamp, []byte(decoded.OffRampAddress))
	require.Equal(t, evmPad(send.sender.Bytes()), []byte(decoded.Sender))
	require.Equal(t, receiver, []byte(decoded.Receiver))
	require.Equal(t, destBlob, []byte(decoded.DestBlob))
	require.Zero(t, decoded.CcipReceiveGasLimit)
	require.Empty(t, decoded.Data)
	transfer := decoded.TokenTransfer
	require.NotNil(t, transfer)
	require.Equal(t, evmPad(send.pool.Bytes()), []byte(transfer.SourcePoolAddress))
	require.Equal(t, evmPad(send.address.Bytes()), []byte(transfer.SourceTokenAddress))
	require.Equal(t, send.solanaMint[:], []byte(transfer.DestTokenAddress))
	require.Equal(t, tokenReceiver[:], []byte(transfer.TokenReceiver))
	require.Zero(t, transfer.Amount.Cmp(send.amount))
	require.Equal(t, evmPad([]byte{onreMintDecimals}), []byte(transfer.ExtraData), "pool-encoded decimals")
	return decoded
}

package contracts

import (
	"crypto/rand"
	"encoding/binary"
	"math/big"
	"testing"

	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/gagliardetto/solana-go"
	"github.com/stretchr/testify/require"

	routerbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	registrybinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_5_0/token_admin_registry"
	registrymodulebinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/registry_module_owner_custom"
	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/burn_mint_token_pool"
	onrampbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/onramp"
	"github.com/smartcontractkit/chainlink-ccv/protocol"
)

const (
	ethOnRampVersion = "OnRamp 2.0.0"
	ethPoolVersion   = "BurnMintTokenPool 2.0.0"

	// Test yield of the forked BUFFER: 20% a year at the 6-decimal APR scale.
	ethBufferGrossAPR = 200_000

	// Rate limits of the test pool, in ONyc base units: a bucket of 10 ONyc that refills
	// 1 ONyc per second. One transfer moves 1 ONyc.
	ethRateLimitCapacity = 10 * onreBridgeAmount
	ethRateLimitRate     = onreBridgeAmount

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

// ethereumLane sends 1 ONyc from the Ethereum fork to Solana through the deployed CCIP 2.0
// Router and OnRamp, with a pool deployed for it.
type ethereumLane struct {
	*ethereumFork
	solanaMint, solanaPool solana.PublicKey
	amount                 *big.Int
	sender                 common.Address // Also owns the pool.

	router          *routerbinding.Router
	onRamp          *onrampbinding.OnRamp
	config          onrampbinding.OnRampDestChainConfig // Before the send.
	rmn             common.Address
	registryAddress common.Address
	poolAddress     common.Address
	pool            *poolbinding.BurnMintTokenPool
}

// connectEthereum activates ONyc's BUFFER, which the forked block has not, and deploys and
// registers its pool for the given Solana mint and pool.
func connectEthereum(t *testing.T, rpcURL string, mint, poolConfig solana.PublicKey) *ethereumLane {
	t.Helper()
	l := openEthereumLane(t, rpcURL, mint, poolConfig)
	l.assertTokenAdmin()
	require.Equal(t, int64(onreMintDecimals), l.callUint(ethONyc, "decimals()").Int64())
	l.openOnRamp()

	l.impersonate(l.sender)
	l.impersonate(ethAdmin)
	l.activateBuffer()
	l.deployPool()
	l.authorizePool()
	l.connectPool()
	return l
}

// send bridges the amount to receiver and returns the encoded message, which Solana executes
// unchanged.
func (l *ethereumLane) send(receiver solana.PublicKey) (encoded []byte, messageID [32]byte) {
	l.t.Helper()
	l.fundSender()
	var err error
	l.config, err = l.onRamp.GetDestChainConfig(l.callOpts(), solanaSelector)
	require.NoError(l.t, err)

	destBlob := encodeSVMExecutorArgsV1()
	message := l.message(encodeGenericExtraArgsV3(destBlob, receiver))
	quote := l.quote(message)
	l.advanceNextBlock()
	receipt, bufferMinted := l.ccipSend(message, quote)
	require.Positive(l.t, bufferMinted.Sign(), "Ethereum BUFFER accrued before the bridge burn")

	sent := l.parseMessageSent(receipt)
	decoded := l.assertMessage(sent, message.Receiver, destBlob, receiver)
	l.t.Logf("Ethereum Router send %s message %x sequence %d gas %d", receipt.TxHash, sent.MessageId, decoded.SequenceNumber, receipt.GasUsed)
	return sent.EncodedMessage, sent.MessageId
}

// openEthereumLane picks a random sender and checks the Router's OnRamp for Solana.
func openEthereumLane(t *testing.T, rpcURL string, mint, poolConfig solana.PublicKey) *ethereumLane {
	t.Helper()
	l := &ethereumLane{
		ethereumFork: connectEthereumFork(t, rpcURL),
		solanaMint:   mint, solanaPool: poolConfig,
		amount: big.NewInt(onreBridgeAmount),
	}
	_, err := rand.Read(l.sender[:])
	require.NoError(t, err)
	l.router, err = routerbinding.NewRouter(ethRouter, l.eth)
	require.NoError(t, err)
	onRamp, err := l.router.GetOnRamp(l.callOpts(), solanaSelector)
	require.NoError(t, err)
	require.Equal(t, ethOnRamp, onRamp)
	l.rmn, err = l.router.GetArmProxy(l.callOpts())
	require.NoError(t, err)
	require.NotEqual(t, common.Address{}, l.rmn)
	return l
}

func (l *ethereumLane) assertTokenAdmin() {
	l.t.Helper()
	require.Equal(l.t, ethAdmin, l.callAddress(ethONyc, "getCCIPAdmin()"))
	// A nil word is OpenZeppelin's DEFAULT_ADMIN_ROLE.
	require.Equal(l.t, evmTrue, l.callUint(ethONyc, "hasRole(bytes32,address)", nil, ethAdmin.Bytes()).Int64(), "ONyc admin")
}

// openOnRamp checks the deployed lane and finds the token registry through its OnRamp. ONyc
// must not be registered yet.
func (l *ethereumLane) openOnRamp() {
	l.t.Helper()
	opts := l.callOpts()
	ramp, err := onrampbinding.NewOnRamp(ethOnRamp, l.eth)
	require.NoError(l.t, err)
	version, err := ramp.TypeAndVersion(opts)
	require.NoError(l.t, err)
	require.Equal(l.t, ethOnRampVersion, version)
	static, err := ramp.GetStaticConfig(opts)
	require.NoError(l.t, err)
	require.Equal(l.t, ethereumSelector, static.ChainSelector)
	lane, err := ramp.GetDestChainConfig(opts, solanaSelector)
	require.NoError(l.t, err)
	require.Equal(l.t, ethRouter, lane.Router)
	require.Equal(l.t, uint8(solana.PublicKeyLength), lane.AddressBytesLength)
	require.True(l.t, lane.TokenReceiverAllowed)
	require.Len(l.t, lane.OffRamp, solana.PublicKeyLength)

	registry, err := registrybinding.NewTokenAdminRegistry(static.TokenAdminRegistry, l.eth)
	require.NoError(l.t, err)
	registration, err := registry.GetTokenConfig(opts, ethONyc)
	require.NoError(l.t, err)
	require.Equal(l.t, registrybinding.TokenAdminRegistryTokenConfig{}, registration)
	l.onRamp, l.config, l.registryAddress = ramp, lane, static.TokenAdminRegistry
}

// activateBuffer connects ONyc to the deployed Diamond.
func (l *ethereumLane) activateBuffer() {
	l.t.Helper()
	controller, token := ethController, ethONyc
	require.Equal(l.t, common.Address{}, l.callAddress(ethONyc, "bufferController()"))
	l.tx(ethAdmin, &controller, evmCalldata("initializeBuffer(address)", ethONyc.Bytes()), nil)
	l.tx(ethAdmin, &token, evmCalldata("setBufferController(address)", ethController.Bytes()), nil)
	l.tx(ethAdmin, &controller, evmCalldata("setBufferGrossApr(address,uint64)", ethONyc.Bytes(), big.NewInt(ethBufferGrossAPR).Bytes()), nil)
	require.Equal(l.t, ethController, l.callAddress(ethONyc, "bufferController()"))
}

func (l *ethereumLane) deployPool() {
	l.t.Helper()
	noPoolHooks := common.Address{}
	metadata := poolbinding.BurnMintTokenPoolMetaData
	code := append(common.FromHex(metadata.Bin), evmPack(l.t, metadata, "", ethONyc, uint8(onreMintDecimals), noPoolHooks, l.rmn, ethRouter)...)
	l.poolAddress = l.tx(l.sender, nil, code, nil).ContractAddress
	var err error
	l.pool, err = poolbinding.NewBurnMintTokenPool(l.poolAddress, l.eth)
	require.NoError(l.t, err)
	version, err := l.pool.TypeAndVersion(l.callOpts())
	require.NoError(l.t, err)
	require.Equal(l.t, ethPoolVersion, version)
}

// authorizePool makes the token admin its CCIP administrator, as the production Safe
// will, and lets the pool mint and burn.
func (l *ethereumLane) authorizePool() {
	l.t.Helper()
	token, module := ethONyc, ethRegistryModule
	l.tx(ethAdmin, &module, evmPack(l.t, registrymodulebinding.RegistryModuleOwnerCustomMetaData, "registerAdminViaGetCCIPAdmin", ethONyc), nil)
	l.tx(ethAdmin, &l.registryAddress, evmPack(l.t, registrybinding.TokenAdminRegistryMetaData, "acceptAdminRole", ethONyc), nil)
	l.tx(ethAdmin, &token, evmCalldata("grantMintAndBurnRoles(address)", l.poolAddress.Bytes()), nil)
	for _, role := range []string{"isMinter(address)", "isBurner(address)"} {
		require.Equal(l.t, evmTrue, l.callUint(ethONyc, role, l.poolAddress.Bytes()).Int64(), role)
	}
}

// connectPool points the pool at Solana, makes it the token's pool and reads both back.
func (l *ethereumLane) connectPool() {
	l.t.Helper()
	rateLimit := poolbinding.RateLimiterConfig{IsEnabled: true, Capacity: big.NewInt(ethRateLimitCapacity), Rate: big.NewInt(ethRateLimitRate)}
	update := poolbinding.TokenPoolChainUpdate{
		RemoteChainSelector:       solanaSelector,
		RemotePoolAddresses:       [][]byte{l.solanaPool[:]},
		RemoteTokenAddress:        l.solanaMint[:],
		OutboundRateLimiterConfig: rateLimit,
		InboundRateLimiterConfig:  rateLimit,
	}
	l.tx(l.sender, &l.poolAddress, evmPack(l.t, poolbinding.BurnMintTokenPoolMetaData, "applyChainUpdates", []uint64{}, []poolbinding.TokenPoolChainUpdate{update}), nil)
	l.tx(ethAdmin, &l.registryAddress, evmPack(l.t, registrybinding.TokenAdminRegistryMetaData, "setPool", ethONyc, l.poolAddress), nil)

	opts := l.callOpts()
	registeredPool, err := l.onRamp.GetPoolBySourceToken(opts, solanaSelector, ethONyc)
	require.NoError(l.t, err)
	require.Equal(l.t, l.poolAddress, registeredPool)
	remoteToken, err := l.pool.GetRemoteToken(opts, solanaSelector)
	require.NoError(l.t, err)
	require.Equal(l.t, l.solanaMint[:], remoteToken)
	remotePools, err := l.pool.GetRemotePools(opts, solanaSelector)
	require.NoError(l.t, err)
	require.Equal(l.t, [][]byte{l.solanaPool[:]}, remotePools)
}

// fundSender approves the transfer amount. It mints the amount first, through a mint role that
// lasts one transaction, unless a previous round trip returned it.
func (l *ethereumLane) fundSender() {
	l.t.Helper()
	token := ethONyc
	if l.balance(l.sender).Sign() == 0 {
		l.tx(ethAdmin, &token, evmCalldata("grantMintRole(address)", l.sender.Bytes()), nil)
		l.tx(l.sender, &token, evmCalldata("mint(address,uint256)", l.sender.Bytes(), l.amount.Bytes()), nil)
		l.tx(ethAdmin, &token, evmCalldata("revokeMintRole(address)", l.sender.Bytes()), nil)
	}
	l.tx(l.sender, &token, evmCalldata("approve(address,uint256)", ethRouter.Bytes(), l.amount.Bytes()), nil)
}

// message is a token-only transfer. The zero receiver means no Solana program is called;
// the token receiver is in extraArgs.
func (l *ethereumLane) message(extraArgs []byte) routerbinding.ClientEVM2AnyMessage {
	return routerbinding.ClientEVM2AnyMessage{
		Receiver:     make([]byte, solana.PublicKeyLength),
		TokenAmounts: []routerbinding.ClientEVMTokenAmount{{Token: ethONyc, Amount: l.amount}},
		ExtraArgs:    extraArgs,
	}
}

// ethereumQuote is the Router's fee and the token state right before a send.
type ethereumQuote struct {
	fee, supply     *big.Int
	bufferTimestamp uint64
}

func (l *ethereumLane) quote(message routerbinding.ClientEVM2AnyMessage) ethereumQuote {
	l.t.Helper()
	balance, supply := l.balance(l.sender), l.supply()
	_, timestamp := l.bufferState()
	require.Zero(l.t, balance.Cmp(l.amount), "funded Ethereum balance")
	fee, err := l.router.GetFee(l.callOpts(), solanaSelector, message)
	require.NoError(l.t, err)
	return ethereumQuote{fee: fee, supply: supply, bufferTimestamp: timestamp}
}

// ccipSend returns the receipt and the amount BUFFER accrued before the burn.
func (l *ethereumLane) ccipSend(message routerbinding.ClientEVM2AnyMessage, quote ethereumQuote) (*types.Receipt, *big.Int) {
	l.t.Helper()
	router := ethRouter
	receipt := l.tx(l.sender, &router, evmPack(l.t, routerbinding.RouterMetaData, "ccipSend", solanaSelector, message), quote.fee)
	require.Zero(l.t, l.balance(l.sender).Sign(), "Ethereum user debit")
	return receipt, l.assertBurn(l.poolAddress, receipt, l.amount, quote.supply, quote.bufferTimestamp)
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

func (l *ethereumLane) parseMessageSent(receipt *types.Receipt) *onrampbinding.OnRampCCIPMessageSent {
	l.t.Helper()
	rampABI, err := onrampbinding.OnRampMetaData.GetAbi()
	require.NoError(l.t, err)
	var found *types.Log
	for _, log := range receipt.Logs {
		if log.Address == ethOnRamp && evmHasTopic(log, rampABI.Events["CCIPMessageSent"].ID) {
			require.Nil(l.t, found, "one v2 CCIPMessageSent per transaction")
			found = log
		}
	}
	require.NotNil(l.t, found, "missing v2 CCIPMessageSent")
	sent, err := l.onRamp.ParseCCIPMessageSent(*found)
	require.NoError(l.t, err)
	require.Equal(l.t, solanaSelector, sent.DestChainSelector)
	require.Equal(l.t, l.sender, sent.Sender)
	require.Zero(l.t, sent.TokenAmountBeforeTokenPoolFees.Cmp(l.amount))
	require.Equal(l.t, sent.MessageId, [32]byte(crypto.Keccak256Hash(sent.EncodedMessage)))
	return sent
}

func (l *ethereumLane) assertMessage(sent *onrampbinding.OnRampCCIPMessageSent, receiver, destBlob []byte, tokenReceiver solana.PublicKey) *protocol.Message {
	l.t.Helper()
	t := l.t
	decoded, err := protocol.DecodeMessage(sent.EncodedMessage)
	require.NoError(t, err)
	require.Equal(t, uint8(ccipMessageVersion), decoded.Version)
	require.Equal(t, ethereumSelector, uint64(decoded.SourceChainSelector))
	require.Equal(t, solanaSelector, uint64(decoded.DestChainSelector))
	require.Equal(t, l.config.MessageNumber+1, uint64(decoded.SequenceNumber))
	require.Equal(t, evmPad(ethOnRamp.Bytes()), []byte(decoded.OnRampAddress))
	require.Equal(t, l.config.OffRamp, []byte(decoded.OffRampAddress))
	require.Equal(t, evmPad(l.sender.Bytes()), []byte(decoded.Sender))
	require.Equal(t, receiver, []byte(decoded.Receiver))
	require.Equal(t, destBlob, []byte(decoded.DestBlob))
	require.Zero(t, decoded.CcipReceiveGasLimit)
	require.Empty(t, decoded.Data)
	transfer := decoded.TokenTransfer
	require.NotNil(t, transfer)
	require.Equal(t, evmPad(l.poolAddress.Bytes()), []byte(transfer.SourcePoolAddress))
	require.Equal(t, evmPad(ethONyc.Bytes()), []byte(transfer.SourceTokenAddress))
	require.Equal(t, l.solanaMint[:], []byte(transfer.DestTokenAddress))
	require.Equal(t, tokenReceiver[:], []byte(transfer.TokenReceiver))
	require.Zero(t, transfer.Amount.Cmp(l.amount))
	require.Equal(t, evmPad([]byte{onreMintDecimals}), []byte(transfer.ExtraData), "pool-encoded decimals")
	return decoded
}

package contracts

import (
	"crypto/rand"
	"math/big"
	"testing"

	"github.com/ethereum/go-ethereum/accounts/abi"
	"github.com/ethereum/go-ethereum/accounts/abi/bind"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/gagliardetto/solana-go"
	"github.com/stretchr/testify/require"

	routerbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	registrybinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_5_0/token_admin_registry"
	onrampbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/onramp"
	registrymodulebinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/registry_module_owner_custom"
	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_1/burn_mint_token_pool"
)

const (
	basePoolVersion = "BurnMintTokenPool 1.6.1"

	// Client.SVM_EXTRA_ARGS_V1_TAG: bytes4(keccak256("CCIP SVMExtraArgsV1")).
	svmExtraArgsV1Tag = "0x1f3b3aba"
	// Word of tokenReceiver in the encoded SVMExtraArgsV1, after the offset of the dynamic
	// tuple, computeUnits, accountIsWritableBitmap and allowOutOfOrderExecution.
	svmExtraArgsTokenReceiverWord = 4

	// Rate limits of the test pools, in ONyc base units: a bucket of 10 ONyc that refills
	// 1 ONyc per second. One transfer moves 1 ONyc.
	evmRateLimitCapacity = 10 * onreBridgeAmount
	evmRateLimitRate     = onreBridgeAmount
)

// sendFromBase bridges 1 mONyc from a Base Sepolia fork towards Solana over the CCIP 1.6
// lane. The fork predates mONyc's onboarding, so it first deploys and registers a pool.
func sendFromBase(t *testing.T, rpcURL string, mint, poolConfig, receiver solana.PublicKey) baseTransfer {
	t.Helper()
	send := newEVMSend(t, rpcURL, baseSepolia, mint, poolConfig)
	require.Equal(t, send.controller, send.callAddress(send.address, "bufferController()"))
	send.assertTokenAdmin()
	ramp := openBaseOnRamp(t, send)

	send.impersonateActors()
	pool := deployBasePool(t, send)
	send.authorizePool()
	connectBasePool(t, send, pool)
	send.fundSender()

	message := send.message(encodeSVMExtraArgsV1(t, receiver))
	quote := send.quote(message)
	receipt, _ := send.ccipSend(message, quote)
	return parseBaseMessageSent(t, send, ramp, receipt, message, quote.fee)
}

// openBaseOnRamp checks the deployed lane and finds the registry through its OnRamp.
func openBaseOnRamp(t *testing.T, send *evmSend) *onrampbinding.OnRamp {
	t.Helper()
	ramp, err := onrampbinding.NewOnRamp(send.network.onRamp, send.eth)
	require.NoError(t, err)
	static, err := ramp.GetStaticConfig(send.callOpts())
	require.NoError(t, err)
	require.Equal(t, send.network.selector, static.ChainSelector)
	send.useRegistry(static.TokenAdminRegistry)
	return ramp
}

func deployBasePool(t *testing.T, send *evmSend) *poolbinding.BurnMintTokenPool {
	t.Helper()
	send.deployPool(poolbinding.BurnMintTokenPoolMetaData, send.address, uint8(onreMintDecimals), []common.Address{}, send.rmn, send.network.router)
	pool, err := poolbinding.NewBurnMintTokenPool(send.pool, send.eth)
	require.NoError(t, err)
	version, err := pool.TypeAndVersion(send.callOpts())
	require.NoError(t, err)
	require.Equal(t, basePoolVersion, version)
	owner, err := pool.Owner(send.callOpts())
	require.NoError(t, err)
	require.Equal(t, send.sender, owner)
	return pool
}

// connectBasePool points the pool at Solana, makes it the token's pool and reads both back.
func connectBasePool(t *testing.T, send *evmSend, pool *poolbinding.BurnMintTokenPool) {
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
	registration, err := send.registry.GetTokenConfig(opts, send.address)
	require.NoError(t, err)
	require.Equal(t, registrybinding.TokenAdminRegistryTokenConfig{Administrator: send.network.admin, TokenPool: send.pool}, registration)
	remoteToken, err := pool.GetRemoteToken(opts, send.network.solanaSelector)
	require.NoError(t, err)
	require.Equal(t, send.solanaMint[:], remoteToken)
	remotePools, err := pool.GetRemotePools(opts, send.network.solanaSelector)
	require.NoError(t, err)
	require.Equal(t, [][]byte{send.solanaPool[:]}, remotePools)
}

// encodeSVMExtraArgsV1 encodes the tagged Client.SVMExtraArgsV1 the 1.6 Router takes, for a
// token-only transfer to receiver.
func encodeSVMExtraArgsV1(t *testing.T, receiver solana.PublicKey) []byte {
	t.Helper()
	svmType, err := abi.NewType("tuple", "", []abi.ArgumentMarshaling{
		{Name: "computeUnits", Type: "uint32"},
		{Name: "accountIsWritableBitmap", Type: "uint64"},
		{Name: "allowOutOfOrderExecution", Type: "bool"},
		{Name: "tokenReceiver", Type: "bytes32"},
		{Name: "accounts", Type: "bytes32[]"},
	})
	require.NoError(t, err)
	svmArgs := abi.Arguments{{Type: svmType}}
	encoded, err := svmArgs.Pack(struct {
		ComputeUnits             uint32
		AccountIsWritableBitmap  uint64
		AllowOutOfOrderExecution bool
		TokenReceiver            [32]byte
		Accounts                 [][32]byte
	}{AllowOutOfOrderExecution: true, TokenReceiver: receiver})
	require.NoError(t, err)
	return append(common.FromHex(svmExtraArgsV1Tag), encoded...)
}

// parseBaseMessageSent checks the OnRamp's event and returns what the relay carries to Solana.
func parseBaseMessageSent(t *testing.T, send *evmSend, ramp *onrampbinding.OnRamp, receipt *types.Receipt, message routerbinding.ClientEVM2AnyMessage, fee *big.Int) baseTransfer {
	t.Helper()
	rampABI, err := onrampbinding.OnRampMetaData.GetAbi()
	require.NoError(t, err)
	log := requireSingleLog(t, receipt, send.network.onRamp, rampABI.Events["CCIPMessageSent"].ID, "CCIPMessageSent")
	sent, err := ramp.ParseCCIPMessageSent(*log)
	require.NoError(t, err)

	header := sent.Message.Header
	require.NotEqual(t, [32]byte{}, header.MessageId)
	require.Positive(t, header.SequenceNumber)
	require.Equal(t, sent.SequenceNumber, header.SequenceNumber)
	require.Equal(t, send.network.selector, header.SourceChainSelector)
	require.Equal(t, send.network.solanaSelector, header.DestChainSelector)
	require.Equal(t, send.network.solanaSelector, sent.DestChainSelector)
	require.Equal(t, uint64(0), header.Nonce, "out-of-order message")
	require.Equal(t, send.sender, sent.Message.Sender)
	require.Equal(t, message.Receiver, sent.Message.Receiver)
	require.Empty(t, sent.Message.Data)
	require.Equal(t, message.ExtraArgs, sent.Message.ExtraArgs)
	require.Zero(t, sent.Message.FeeTokenAmount.Cmp(fee), "Router charged its quoted fee")
	require.Len(t, sent.Message.TokenAmounts, 1)
	transfer := sent.Message.TokenAmounts[0]
	require.Equal(t, send.pool, transfer.SourcePoolAddress)
	require.Equal(t, send.solanaMint[:], transfer.DestTokenAddress)
	require.Zero(t, transfer.Amount.Cmp(send.amount))
	require.Equal(t, evmPad([]byte{onreMintDecimals}), transfer.ExtraData, "pool-encoded decimals")
	t.Logf("Base Router send %s message %x sequence %d gas %d", receipt.TxHash, header.MessageId, header.SequenceNumber, receipt.GasUsed)
	// The v2 Solana relay represents EVM token and pool addresses as ABI words.
	return baseTransfer{
		Token: evmPad(send.address.Bytes()), Pool: evmPad(transfer.SourcePoolAddress.Bytes()),
		Sender: sent.Message.Sender.Bytes(), OnRamp: send.network.onRamp.Bytes(),
		Receiver:  evmWord(sent.Message.ExtraArgs[evmSelectorBytes:], svmExtraArgsTokenReceiverWord),
		DestToken: transfer.DestTokenAddress, ExtraData: transfer.ExtraData,
		MessageID: header.MessageId[:], Amount: transfer.Amount.Uint64(),
		SourceSelector: header.SourceChainSelector, DestSelector: header.DestChainSelector, Sequence: header.SequenceNumber,
	}
}

// The rest of this file is shared with the Ethereum send. The CCIP 1.6 and 2.0 lanes use the
// same Router, registry and token calls, and differ in the pool, OnRamp and extra args.

// evmSend is one transfer of ONyc from an EVM fork to Solana, with a pool deployed for it.
type evmSend struct {
	evmToken
	solanaMint, solanaPool solana.PublicKey
	amount                 *big.Int
	sender                 common.Address // Also owns the pool.

	router          *routerbinding.Router
	rmn             common.Address
	registryAddress common.Address
	registry        *registrybinding.TokenAdminRegistry
	pool            common.Address
}

// newEVMSend picks a random sender and checks the Router's OnRamp for the Solana lane.
func newEVMSend(t *testing.T, rpcURL string, network evmNetwork, mint, poolConfig solana.PublicKey) *evmSend {
	t.Helper()
	fork := connectEVMFork(t, rpcURL, network)
	send := &evmSend{
		evmToken:   evmToken{evmFork: fork, address: network.token, controller: network.controller},
		solanaMint: mint, solanaPool: poolConfig,
		amount: big.NewInt(onreBridgeAmount),
	}
	_, err := rand.Read(send.sender[:])
	require.NoError(t, err)
	send.router, err = routerbinding.NewRouter(network.router, fork.eth)
	require.NoError(t, err)
	onRamp, err := send.router.GetOnRamp(fork.callOpts(), network.solanaSelector)
	require.NoError(t, err)
	require.Equal(t, network.onRamp, onRamp)
	send.rmn, err = send.router.GetArmProxy(fork.callOpts())
	require.NoError(t, err)
	require.NotEqual(t, common.Address{}, send.rmn)
	return send
}

func (s *evmSend) assertTokenAdmin() {
	s.t.Helper()
	admin := s.network.admin
	require.Equal(s.t, admin, s.callAddress(s.address, "getCCIPAdmin()"))
	// A nil word is OpenZeppelin's DEFAULT_ADMIN_ROLE.
	require.Equal(s.t, evmTrue, s.callUint(s.address, "hasRole(bytes32,address)", nil, admin.Bytes()).Int64(), "ONyc admin")
}

// useRegistry expects a token that has never been registered.
func (s *evmSend) useRegistry(address common.Address) {
	s.t.Helper()
	registry, err := registrybinding.NewTokenAdminRegistry(address, s.eth)
	require.NoError(s.t, err)
	registration, err := registry.GetTokenConfig(s.callOpts(), s.address)
	require.NoError(s.t, err)
	require.Equal(s.t, registrybinding.TokenAdminRegistryTokenConfig{}, registration)
	s.registryAddress, s.registry = address, registry
}

func (s *evmSend) impersonateActors() {
	s.t.Helper()
	s.impersonate(s.sender)
	s.impersonate(s.network.admin)
}

func (s *evmSend) deployPool(metadata *bind.MetaData, constructorArgs ...any) {
	s.t.Helper()
	code := append(common.FromHex(metadata.Bin), evmPack(s.t, metadata, "", constructorArgs...)...)
	s.pool = s.tx(s.sender, nil, code, nil).ContractAddress
}

// authorizePool makes the token admin its CCIP administrator, as the production Safe
// will, and lets the pool mint and burn.
func (s *evmSend) authorizePool() {
	s.t.Helper()
	admin := s.network.admin
	s.tx(admin, &s.network.registryModule, evmPack(s.t, registrymodulebinding.RegistryModuleOwnerCustomMetaData, "registerAdminViaGetCCIPAdmin", s.address), nil)
	s.tx(admin, &s.registryAddress, evmPack(s.t, registrybinding.TokenAdminRegistryMetaData, "acceptAdminRole", s.address), nil)
	s.tx(admin, &s.address, evmCalldata("grantMintAndBurnRoles(address)", s.pool.Bytes()), nil)
	for _, role := range []string{"isMinter(address)", "isBurner(address)"} {
		require.Equal(s.t, evmTrue, s.callUint(s.address, role, s.pool.Bytes()).Int64(), role)
	}
}

func (s *evmSend) registerPool() {
	s.t.Helper()
	s.tx(s.network.admin, &s.registryAddress, evmPack(s.t, registrybinding.TokenAdminRegistryMetaData, "setPool", s.address, s.pool), nil)
}

// fundSender mints the transfer amount through a mint role that lasts one transaction.
func (s *evmSend) fundSender() {
	s.t.Helper()
	admin := s.network.admin
	s.tx(admin, &s.address, evmCalldata("grantMintRole(address)", s.sender.Bytes()), nil)
	s.tx(s.sender, &s.address, evmCalldata("mint(address,uint256)", s.sender.Bytes(), s.amount.Bytes()), nil)
	s.tx(admin, &s.address, evmCalldata("revokeMintRole(address)", s.sender.Bytes()), nil)
	s.tx(s.sender, &s.address, evmCalldata("approve(address,uint256)", s.network.router.Bytes(), s.amount.Bytes()), nil)
}

// message is a token-only transfer. The zero receiver means no Solana program is called;
// the token receiver is in extraArgs.
func (s *evmSend) message(extraArgs []byte) routerbinding.ClientEVM2AnyMessage {
	return routerbinding.ClientEVM2AnyMessage{
		Receiver:     make([]byte, solana.PublicKeyLength),
		TokenAmounts: []routerbinding.ClientEVMTokenAmount{{Token: s.address, Amount: s.amount}},
		ExtraArgs:    extraArgs,
	}
}

// evmSendQuote is the Router's fee and the token state right before a send.
type evmSendQuote struct {
	fee, supply     *big.Int
	bufferTimestamp uint64
}

func (s *evmSend) quote(message routerbinding.ClientEVM2AnyMessage) evmSendQuote {
	s.t.Helper()
	balance, supply := s.balance(s.sender), s.supply()
	_, timestamp := s.bufferState()
	require.Zero(s.t, balance.Cmp(s.amount), "funded %s balance", s.network.name)
	fee, err := s.router.GetFee(s.callOpts(), s.network.solanaSelector, message)
	require.NoError(s.t, err)
	return evmSendQuote{fee: fee, supply: supply, bufferTimestamp: timestamp}
}

// ccipSend returns the receipt and the amount BUFFER accrued before the burn.
func (s *evmSend) ccipSend(message routerbinding.ClientEVM2AnyMessage, quote evmSendQuote) (*types.Receipt, *big.Int) {
	s.t.Helper()
	receipt := s.tx(s.sender, &s.network.router, evmPack(s.t, routerbinding.RouterMetaData, "ccipSend", s.network.solanaSelector, message), quote.fee)
	require.Zero(s.t, s.balance(s.sender).Sign(), "%s user debit", s.network.name)
	return receipt, assertEVMBurn(s.t, s.evmToken, s.pool, receipt, s.amount, quote.supply, quote.bufferTimestamp)
}

// evmToken is ONyc on an EVM fork, with the controller that keeps its BUFFER.
type evmToken struct {
	*evmFork
	address, controller common.Address
}

func (f evmToken) balance(account common.Address) *big.Int {
	f.t.Helper()
	return f.callUint(f.address, "balanceOf(address)", account.Bytes())
}

func (f evmToken) supply() *big.Int {
	f.t.Helper()
	return f.callUint(f.address, "totalSupply()")
}

// Words of the BufferState returned by getBufferState (onre-evm src/types/OnReTypes.sol).
const (
	bufferStatePreviousSupplyWord = 3
	bufferStateTimestampWord      = 5
	bufferStateExistsWord         = 10
	bufferStateWords              = 11
)

func (f evmToken) bufferState() (previousSupply *big.Int, lastAccrual uint64) {
	f.t.Helper()
	state := f.call(f.controller, "getBufferState(address)", f.address.Bytes())
	require.Len(f.t, state, bufferStateWords*evmWordBytes)
	require.Equal(f.t, evmTrue, evmWordUint(state, bufferStateExistsWord).Int64(), "initialized BUFFER")
	return evmWordUint(state, bufferStatePreviousSupplyWord), evmWordUint(state, bufferStateTimestampWord).Uint64()
}

// Events the token and its controller emit, and the words of their data
// (onre-evm src/types/OnReAppEvents.sol).
var (
	erc20TransferTopic      = crypto.Keccak256Hash([]byte("Transfer(address,address,uint256)"))
	bufferAccruedTopic      = crypto.Keccak256Hash([]byte("BufferAccrued(address,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint64)"))
	bufferSupplyChangeTopic = crypto.Keccak256Hash([]byte("BufferSupplyChangeRecorded(address,bool,uint256,uint256,uint256)"))
)

const (
	accruedSecondsWord        = 0
	accruedMintAmountWord     = 2
	accruedPreviousSupplyWord = 6
	accruedWords              = 12

	supplyChangeAmountWord = 0
	supplyChangeOldWord    = 1
	supplyChangeNewWord    = 2
	supplyChangeWords      = 3
)

// evmBurnLogs are the logs of a bridge burn, plus the total BUFFER minted to the controller.
type evmBurnLogs struct {
	accrual, supplyChange, burn *types.Log
	bufferMinted                *big.Int
}

func findEVMBurnLogs(t *testing.T, token evmToken, pool common.Address, receipt *types.Receipt) evmBurnLogs {
	t.Helper()
	zero := common.Hash{} // The null address of a mint or burn, and isMint=false.
	tokenTopic, controllerTopic, poolTopic := common.BytesToHash(token.address.Bytes()), common.BytesToHash(token.controller.Bytes()), common.BytesToHash(pool.Bytes())
	found := evmBurnLogs{bufferMinted: new(big.Int)}
	for _, log := range receipt.Logs {
		if log.Address == token.controller && len(log.Topics) == 2 && log.Topics[0] == bufferAccruedTopic && log.Topics[1] == tokenTopic {
			require.Nil(t, found.accrual, "one BUFFER accrual")
			found.accrual = log
		}
		if len(log.Topics) != 3 {
			continue
		}
		if log.Address == token.controller && log.Topics[0] == bufferSupplyChangeTopic && log.Topics[1] == tokenTopic && log.Topics[2] == zero {
			require.Nil(t, found.supplyChange, "one BUFFER supply change")
			found.supplyChange = log
		}
		if log.Address == token.address && log.Topics[0] == erc20TransferTopic {
			if log.Topics[1] == zero && log.Topics[2] == controllerTopic {
				found.bufferMinted.Add(found.bufferMinted, new(big.Int).SetBytes(log.Data))
			}
			if log.Topics[1] == poolTopic && log.Topics[2] == zero {
				require.Nil(t, found.burn, "one pool burn")
				found.burn = log
			}
		}
	}
	require.NotNil(t, found.accrual)
	require.NotNil(t, found.supplyChange)
	require.NotNil(t, found.burn)
	return found
}

// assertEVMBurn checks that BUFFER accrued on the supply before the burn and then recorded
// the burn. It returns the amount BUFFER minted.
func assertEVMBurn(t *testing.T, token evmToken, pool common.Address, receipt *types.Receipt, amount, supplyBefore *big.Int, timestampBefore uint64) *big.Int {
	t.Helper()
	logs := findEVMBurnLogs(t, token, pool, receipt)
	accrual, supplyChange, bufferMinted := logs.accrual.Data, logs.supplyChange.Data, logs.bufferMinted
	require.Less(t, logs.accrual.Index, logs.supplyChange.Index, "BUFFER accrues before recording the bridge burn")
	require.Len(t, accrual, accruedWords*evmWordBytes)
	require.Equal(t, supplyBefore, evmWordUint(accrual, accruedPreviousSupplyWord), "pre-burn BUFFER baseline")
	require.Zero(t, evmWordUint(accrual, accruedMintAmountWord).Cmp(bufferMinted), "BUFFER mint reconciles token transfers")
	require.Less(t, logs.supplyChange.Index, logs.burn.Index, "BUFFER updates before token burn")
	require.Len(t, supplyChange, supplyChangeWords*evmWordBytes)
	require.Equal(t, evmPad(amount.Bytes()), evmWord(supplyChange, supplyChangeAmountWord))
	require.Equal(t, evmPad(amount.Bytes()), logs.burn.Data, "pool burned exact amount")
	require.Zero(t, token.balance(pool).Sign(), "burn did not leave tokens in the pool")

	supplyAfter := token.supply()
	settledSupply := new(big.Int).Add(supplyBefore, bufferMinted)
	require.Zero(t, evmWordUint(supplyChange, supplyChangeOldWord).Cmp(settledSupply), "BUFFER baseline after settlement and before burn")
	expected := new(big.Int).Sub(settledSupply, amount)
	require.Zero(t, supplyAfter.Cmp(expected), "EVM supply including BUFFER mint")
	previousSupply, timestamp := token.bufferState()
	require.Zero(t, previousSupply.Cmp(supplyAfter), "EVM BUFFER supply baseline")
	require.Zero(t, evmWordUint(supplyChange, supplyChangeNewWord).Cmp(previousSupply), "EVM BUFFER event supply baseline")

	require.GreaterOrEqual(t, timestamp, timestampBefore, "EVM BUFFER timestamp")
	token.assertBlockTime(receipt, timestamp)
	require.Equal(t, timestamp-timestampBefore, evmWordUint(accrual, accruedSecondsWord).Uint64(), "BUFFER accrual interval")
	t.Logf("EVM burn amount=%s bufferMint=%s supply=%s to %s", amount, bufferMinted, supplyBefore, supplyAfter)
	return bufferMinted
}

// assertBlockTime checks that BUFFER last accrued in the receipt's block.
func (f evmToken) assertBlockTime(receipt *types.Receipt, bufferTimestamp uint64) {
	f.t.Helper()
	block, err := f.eth.HeaderByNumber(f.ctx, receipt.BlockNumber)
	require.NoError(f.t, err)
	require.Equal(f.t, block.Time, bufferTimestamp, "BUFFER accrual timestamp")
}

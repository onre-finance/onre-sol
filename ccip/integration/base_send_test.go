package contracts

import (
	"context"
	"crypto/rand"
	"math/big"
	"net"
	"net/http"
	"net/url"
	"testing"
	"time"

	"github.com/ethereum/go-ethereum"
	"github.com/ethereum/go-ethereum/accounts/abi"
	"github.com/ethereum/go-ethereum/accounts/abi/bind"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/common/hexutil"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/ethereum/go-ethereum/ethclient"
	"github.com/ethereum/go-ethereum/rpc"
	"github.com/gagliardetto/solana-go"
	"github.com/stretchr/testify/require"

	baseRouterABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	baseRegistryABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_5_0/token_admin_registry"
	baseOnRampABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/onramp"
	baseRegistryModuleABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/registry_module_owner_custom"
	basePoolABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_1/burn_mint_token_pool"
)

const (
	baseRouterHex         = "0xD3b06cEbF099CE7DA4AcCf578aaebFDBd6e88a93"
	baseOnRampHex         = "0x28A025d34c830BF212f5D2357C8DcAB32dD92A20"
	baseRegistryModuleHex = "0x176ae8C6C11DD2c031B924CE1A0A43188035f3f6"
	baseTokenHex          = "0x3D6b4235A796563781ADf6505882e5d45867FE49"
	baseControllerHex     = "0x3DBd1B71332f7935dc2DAeFD16C353Ba055d690D"
	baseAdminHex          = "0x99CDC01fF619EB512F50161B296D0910a5b06738"
)

var baseAccrualTopic = crypto.Keccak256Hash([]byte("BufferAccrued(address,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint256,uint64)"))

type baseFork struct {
	t   *testing.T
	ctx context.Context
	rpc *rpc.Client
	eth *ethclient.Client
}

func baseLogin(t *testing.T, rpcURL string) *baseFork {
	t.Helper()
	return evmForkLogin(t, rpcURL, 84532)
}

func evmForkLogin(t *testing.T, rpcURL string, chain uint64) *baseFork {
	t.Helper()
	endpoint, err := url.Parse(rpcURL)
	require.NoError(t, err)
	require.Equal(t, "http", endpoint.Scheme)
	require.Nil(t, endpoint.User)
	require.True(t, net.ParseIP(endpoint.Hostname()).IsLoopback(), "EVM fork RPC must be on loopback")
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Minute)
	t.Cleanup(cancel)
	client, err := rpc.DialOptions(ctx, rpcURL, rpc.WithHTTPClient(&http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}))
	require.NoError(t, err)
	t.Cleanup(client.Close)
	fork := &baseFork{t: t, ctx: ctx, rpc: client, eth: ethclient.NewClient(client)}
	var version string
	require.NoError(t, client.CallContext(ctx, &version, "web3_clientVersion"))
	require.Contains(t, version, "anvil")
	chainID, err := fork.eth.ChainID(ctx)
	require.NoError(t, err)
	require.Equal(t, new(big.Int).SetUint64(chain), chainID)
	return fork
}

func (f *baseFork) impersonate(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_impersonateAccount", account))
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_setBalance", account, "0x56bc75e2d63100000"))
}

func (f *baseFork) tx(from common.Address, to *common.Address, data []byte, value *big.Int) *types.Receipt {
	f.t.Helper()
	gas, err := f.eth.EstimateGas(f.ctx, ethereum.CallMsg{From: from, To: to, Data: data, Value: value})
	require.NoError(f.t, err, "estimate EVM transaction from %s to %v (calldata %.8x)", from, to, data)
	args := map[string]any{"from": from, "data": hexutil.Bytes(data), "gas": hexutil.Uint64(gas + gas/4)}
	if to != nil {
		args["to"] = *to
	}
	if value != nil {
		args["value"] = (*hexutil.Big)(value)
	}
	var hash common.Hash
	require.NoError(f.t, f.rpc.CallContext(f.ctx, &hash, "eth_sendTransaction", args), "send EVM transaction from %s to %v", from, to)
	receipt, err := bind.WaitMinedHash(f.ctx, f.eth, hash)
	require.NoError(f.t, err)
	require.Equal(f.t, types.ReceiptStatusSuccessful, receipt.Status, "EVM transaction %s", hash)
	return receipt
}

func (f *baseFork) call(to common.Address, data []byte) []byte {
	f.t.Helper()
	out, err := f.eth.CallContract(f.ctx, ethereum.CallMsg{To: &to, Data: data}, nil)
	require.NoError(f.t, err, "EVM call to %s (calldata %.8x)", to, data)
	return out
}

func baseCalldata(signature string, words ...[]byte) []byte {
	data := crypto.Keccak256([]byte(signature))[:4:4]
	for _, word := range words {
		data = append(data, common.LeftPadBytes(word, 32)...)
	}
	return data
}

func (f *baseFork) balance(token, account common.Address) *big.Int {
	return new(big.Int).SetBytes(f.call(token, baseCalldata("balanceOf(address)", account.Bytes())))
}

func (f *baseFork) supply(token common.Address) *big.Int {
	return new(big.Int).SetBytes(f.call(token, baseCalldata("totalSupply()")))
}

func (f *baseFork) buffer(token, controller common.Address) (*big.Int, uint64) {
	f.t.Helper()
	state := f.call(controller, baseCalldata("getBufferState(address)", token.Bytes()))
	require.Len(f.t, state, 11*32)
	require.Equal(f.t, int64(1), new(big.Int).SetBytes(state[10*32:]).Int64(), "initialized BUFFER")
	return new(big.Int).SetBytes(state[3*32 : 4*32]), new(big.Int).SetBytes(state[5*32 : 6*32]).Uint64()
}

func basePack(t *testing.T, metadata *bind.MetaData, method string, args ...any) []byte {
	t.Helper()
	contractABI, err := metadata.GetAbi()
	require.NoError(t, err)
	data, err := contractABI.Pack(method, args...)
	require.NoError(t, err, "%s", method)
	return data
}

func sendFromBase(t *testing.T, rpcURL string, mint, poolConfig, receiver solana.PublicKey) baseTransfer {
	t.Helper()
	const source uint64 = 10_344_971_235_874_465_080
	const dest uint64 = 16_423_721_717_087_811_551
	amount := big.NewInt(1_000_000_000)
	f := baseLogin(t, rpcURL)
	token := common.HexToAddress(baseTokenHex)
	controller := common.HexToAddress(baseControllerHex)
	router := common.HexToAddress(baseRouterHex)
	admin := common.HexToAddress(baseAdminHex)
	module := common.HexToAddress(baseRegistryModuleHex)

	require.Equal(t, controller, common.BytesToAddress(f.call(token, baseCalldata("bufferController()"))))
	require.Equal(t, admin, common.BytesToAddress(f.call(token, baseCalldata("getCCIPAdmin()"))))
	require.Equal(t, int64(1), new(big.Int).SetBytes(f.call(token, baseCalldata("hasRole(bytes32,address)", nil, admin.Bytes()))).Int64())

	opts := &bind.CallOpts{Context: f.ctx}
	localRouter, err := baseRouterABI.NewRouter(router, f.eth)
	require.NoError(t, err)
	onRamp, err := localRouter.GetOnRamp(opts, dest)
	require.NoError(t, err)
	require.Equal(t, common.HexToAddress(baseOnRampHex), onRamp)
	ramp, err := baseOnRampABI.NewOnRamp(onRamp, f.eth)
	require.NoError(t, err)
	static, err := ramp.GetStaticConfig(opts)
	require.NoError(t, err)
	require.Equal(t, source, static.ChainSelector)
	registry := static.TokenAdminRegistry
	localRegistry, err := baseRegistryABI.NewTokenAdminRegistry(registry, f.eth)
	require.NoError(t, err)
	beforeRegistration, err := localRegistry.GetTokenConfig(opts, token)
	require.NoError(t, err)
	require.Equal(t, baseRegistryABI.TokenAdminRegistryTokenConfig{}, beforeRegistration)
	rmn, err := localRouter.GetArmProxy(opts)
	require.NoError(t, err)
	require.NotEqual(t, common.Address{}, rmn)

	var sender common.Address
	_, err = rand.Read(sender[:])
	require.NoError(t, err)
	f.impersonate(sender)
	f.impersonate(admin)
	poolArgs := basePack(t, basePoolABI.BurnMintTokenPoolMetaData, "", token, uint8(9), []common.Address{}, rmn, router)
	pool := f.tx(sender, nil, append(common.FromHex(basePoolABI.BurnMintTokenPoolMetaData.Bin), poolArgs...), nil).ContractAddress
	localPool, err := basePoolABI.NewBurnMintTokenPool(pool, f.eth)
	require.NoError(t, err)
	poolVersion, err := localPool.TypeAndVersion(opts)
	require.NoError(t, err)
	require.Equal(t, "BurnMintTokenPool 1.6.1", poolVersion)
	poolOwner, err := localPool.Owner(opts)
	require.NoError(t, err)
	require.Equal(t, sender, poolOwner)

	// The fork starts before mONyc onboarding. Apply the same privileged calls on the local fork.
	f.tx(admin, &module, basePack(t, baseRegistryModuleABI.RegistryModuleOwnerCustomMetaData, "registerAdminViaGetCCIPAdmin", token), nil)
	f.tx(admin, &registry, basePack(t, baseRegistryABI.TokenAdminRegistryMetaData, "acceptAdminRole", token), nil)
	f.tx(admin, &token, baseCalldata("grantMintAndBurnRoles(address)", pool.Bytes()), nil)
	for _, role := range []string{"isMinter(address)", "isBurner(address)"} {
		require.Equal(t, int64(1), new(big.Int).SetBytes(f.call(token, baseCalldata(role, pool.Bytes()))).Int64(), role)
	}

	rateLimit := basePoolABI.RateLimiterConfig{IsEnabled: true, Capacity: big.NewInt(10_000_000_000), Rate: big.NewInt(1_000_000_000)}
	update := basePoolABI.TokenPoolChainUpdate{
		RemoteChainSelector:       dest,
		RemotePoolAddresses:       [][]byte{poolConfig[:]},
		RemoteTokenAddress:        mint[:],
		OutboundRateLimiterConfig: rateLimit,
		InboundRateLimiterConfig:  rateLimit,
	}
	f.tx(sender, &pool, basePack(t, basePoolABI.BurnMintTokenPoolMetaData, "applyChainUpdates", []uint64{}, []basePoolABI.TokenPoolChainUpdate{update}), nil)
	f.tx(admin, &registry, basePack(t, baseRegistryABI.TokenAdminRegistryMetaData, "setPool", token, pool), nil)
	registration, err := localRegistry.GetTokenConfig(opts, token)
	require.NoError(t, err)
	require.Equal(t, baseRegistryABI.TokenAdminRegistryTokenConfig{Administrator: admin, TokenPool: pool}, registration)
	remoteToken, err := localPool.GetRemoteToken(opts, dest)
	require.NoError(t, err)
	require.Equal(t, mint[:], remoteToken)
	remotePools, err := localPool.GetRemotePools(opts, dest)
	require.NoError(t, err)
	require.Equal(t, [][]byte{poolConfig[:]}, remotePools)

	f.tx(admin, &token, baseCalldata("grantMintRole(address)", sender.Bytes()), nil)
	f.tx(sender, &token, baseCalldata("mint(address,uint256)", sender.Bytes(), amount.Bytes()), nil)
	f.tx(admin, &token, baseCalldata("revokeMintRole(address)", sender.Bytes()), nil)
	f.tx(sender, &token, baseCalldata("approve(address,uint256)", router.Bytes(), amount.Bytes()), nil)

	// The Router takes ABI-encoded Client.SVMExtraArgsV1 plus its four-byte tag.
	svmType, err := abi.NewType("tuple", "", []abi.ArgumentMarshaling{
		{Name: "computeUnits", Type: "uint32"},
		{Name: "accountIsWritableBitmap", Type: "uint64"},
		{Name: "allowOutOfOrderExecution", Type: "bool"},
		{Name: "tokenReceiver", Type: "bytes32"},
		{Name: "accounts", Type: "bytes32[]"},
	})
	require.NoError(t, err)
	svmArgs := abi.Arguments{{Type: svmType}}
	svmData, err := svmArgs.Pack(struct {
		ComputeUnits             uint32
		AccountIsWritableBitmap  uint64
		AllowOutOfOrderExecution bool
		TokenReceiver            [32]byte
		Accounts                 [][32]byte
	}{AllowOutOfOrderExecution: true, TokenReceiver: receiver})
	require.NoError(t, err)
	extraArgs := append(common.FromHex("0x1f3b3aba"), svmData...)
	message := baseRouterABI.ClientEVM2AnyMessage{
		Receiver:     make([]byte, 32),
		TokenAmounts: []baseRouterABI.ClientEVMTokenAmount{{Token: token, Amount: amount}},
		ExtraArgs:    extraArgs,
	}
	balanceBefore, supplyBefore := f.balance(token, sender), f.supply(token)
	_, timestampBefore := f.buffer(token, controller)
	require.Zero(t, balanceBefore.Cmp(amount), "funded Base balance")
	fee, err := localRouter.GetFee(opts, dest, message)
	require.NoError(t, err)
	receipt := f.tx(sender, &router, basePack(t, baseRouterABI.RouterMetaData, "ccipSend", dest, message), fee)
	require.Zero(t, f.balance(token, sender).Sign(), "Base user debit")
	assertEVMBurn(t, f, token, controller, pool, receipt, amount, supplyBefore, timestampBefore)

	rampABI, err := baseOnRampABI.OnRampMetaData.GetAbi()
	require.NoError(t, err)
	var sent *baseOnRampABI.OnRampCCIPMessageSent
	for _, log := range receipt.Logs {
		if log.Address == onRamp && len(log.Topics) > 0 && log.Topics[0] == rampABI.Events["CCIPMessageSent"].ID {
			require.Nil(t, sent, "one CCIPMessageSent per transfer")
			sent, err = ramp.ParseCCIPMessageSent(*log)
			require.NoError(t, err)
		}
	}
	require.NotNil(t, sent)
	header := sent.Message.Header
	require.NotEqual(t, [32]byte{}, header.MessageId)
	require.Positive(t, header.SequenceNumber)
	require.Equal(t, sent.SequenceNumber, header.SequenceNumber)
	require.Equal(t, source, header.SourceChainSelector)
	require.Equal(t, dest, header.DestChainSelector)
	require.Equal(t, dest, sent.DestChainSelector)
	require.Equal(t, uint64(0), header.Nonce, "out-of-order message")
	require.Equal(t, sender, sent.Message.Sender)
	require.Equal(t, message.Receiver, sent.Message.Receiver)
	require.Empty(t, sent.Message.Data)
	require.Equal(t, extraArgs, sent.Message.ExtraArgs)
	require.Zero(t, sent.Message.FeeTokenAmount.Cmp(fee), "Router charged its quoted fee")
	require.Len(t, sent.Message.TokenAmounts, 1)
	transfer := sent.Message.TokenAmounts[0]
	require.Equal(t, pool, transfer.SourcePoolAddress)
	require.Equal(t, mint[:], transfer.DestTokenAddress)
	require.Zero(t, transfer.Amount.Cmp(amount))
	require.Equal(t, common.LeftPadBytes([]byte{9}, 32), transfer.ExtraData, "pool-encoded decimals")
	t.Logf("Base Router send %s message %x sequence %d gas %d", receipt.TxHash, header.MessageId, header.SequenceNumber, receipt.GasUsed)
	// The v2 Solana relay represents EVM token and pool addresses as ABI words.
	return baseTransfer{
		Token: common.LeftPadBytes(token.Bytes(), 32), Pool: common.LeftPadBytes(transfer.SourcePoolAddress.Bytes(), 32), Sender: sent.Message.Sender.Bytes(), OnRamp: onRamp.Bytes(),
		Receiver: sent.Message.ExtraArgs[4+4*32 : 4+5*32], DestToken: transfer.DestTokenAddress, ExtraData: transfer.ExtraData,
		MessageID: header.MessageId[:], Amount: transfer.Amount.Uint64(),
		SourceSelector: header.SourceChainSelector, DestSelector: header.DestChainSelector, Sequence: header.SequenceNumber,
	}
}

func assertEVMBurn(t *testing.T, f *baseFork, token, controller, pool common.Address, receipt *types.Receipt, amount, supplyBefore *big.Int, timestampBefore uint64) *big.Int {
	t.Helper()
	transferTopic := crypto.Keccak256Hash([]byte("Transfer(address,address,uint256)"))
	bufferTopic := crypto.Keccak256Hash([]byte("BufferSupplyChangeRecorded(address,bool,uint256,uint256,uint256)"))
	var burn, buffer, accrual *types.Log
	bufferMinted := new(big.Int)
	for _, log := range receipt.Logs {
		if log.Address == controller && len(log.Topics) == 2 && log.Topics[0] == baseAccrualTopic && log.Topics[1] == common.BytesToHash(token.Bytes()) {
			require.Nil(t, accrual, "one BUFFER accrual")
			accrual = log
		}
		if len(log.Topics) != 3 {
			continue
		}
		if log.Address == controller && log.Topics[0] == bufferTopic && log.Topics[1] == common.BytesToHash(token.Bytes()) && log.Topics[2] == (common.Hash{}) {
			require.Nil(t, buffer, "one BUFFER supply change")
			buffer = log
		}
		if log.Address == token && log.Topics[0] == transferTopic {
			if log.Topics[1] == (common.Hash{}) && log.Topics[2] == common.BytesToHash(controller.Bytes()) {
				bufferMinted.Add(bufferMinted, new(big.Int).SetBytes(log.Data))
			}
			if log.Topics[1] == common.BytesToHash(pool.Bytes()) && log.Topics[2] == (common.Hash{}) {
				require.Nil(t, burn, "one pool burn")
				burn = log
			}
		}
	}
	require.NotNil(t, accrual)
	require.NotNil(t, buffer)
	require.NotNil(t, burn)
	require.Less(t, accrual.Index, buffer.Index, "BUFFER accrues before recording the bridge burn")
	require.Len(t, accrual.Data, 12*32)
	require.Equal(t, supplyBefore, new(big.Int).SetBytes(accrual.Data[6*32:7*32]), "pre-burn BUFFER baseline")
	require.Zero(t, new(big.Int).SetBytes(accrual.Data[2*32:3*32]).Cmp(bufferMinted), "BUFFER mint reconciles token transfers")
	require.Less(t, buffer.Index, burn.Index, "BUFFER updates before token burn")
	require.Len(t, buffer.Data, 96)
	require.Equal(t, common.LeftPadBytes(amount.Bytes(), 32), buffer.Data[:32])
	require.Equal(t, common.LeftPadBytes(amount.Bytes(), 32), burn.Data, "pool burned exact amount")
	require.Zero(t, f.balance(token, pool).Sign(), "burn did not leave tokens in the pool")
	supplyAfter := f.supply(token)
	settledSupply := new(big.Int).Add(supplyBefore, bufferMinted)
	require.Zero(t, new(big.Int).SetBytes(buffer.Data[32:64]).Cmp(settledSupply), "BUFFER baseline after settlement and before burn")
	expected := new(big.Int).Sub(settledSupply, amount)
	require.Zero(t, supplyAfter.Cmp(expected), "EVM supply including BUFFER mint")
	previousSupply, timestamp := f.buffer(token, controller)
	require.Zero(t, previousSupply.Cmp(supplyAfter), "EVM BUFFER supply baseline")
	require.Zero(t, new(big.Int).SetBytes(buffer.Data[64:96]).Cmp(previousSupply), "EVM BUFFER event supply baseline")
	require.GreaterOrEqual(t, timestamp, timestampBefore, "EVM BUFFER timestamp")
	block, err := f.eth.HeaderByNumber(f.ctx, receipt.BlockNumber)
	require.NoError(t, err)
	require.Equal(t, block.Time, timestamp, "BUFFER accrual timestamp")
	require.Equal(t, timestamp-timestampBefore, new(big.Int).SetBytes(accrual.Data[:32]).Uint64(), "BUFFER accrual interval")
	t.Logf("EVM burn amount=%s bufferMint=%s supply=%s to %s", amount, bufferMinted, supplyBefore, supplyAfter)
	return bufferMinted
}

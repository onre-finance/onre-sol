package contracts

import (
	"crypto/rand"
	"encoding/binary"
	"math/big"
	"testing"

	"github.com/ethereum/go-ethereum/accounts/abi/bind"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/gagliardetto/solana-go"
	"github.com/stretchr/testify/require"

	baseRouterABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	baseRegistryABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_5_0/token_admin_registry"
	baseRegistryModuleABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/registry_module_owner_custom"
	ethPoolABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/burn_mint_token_pool"
	ethOnRampABI "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/onramp"
	"github.com/smartcontractkit/chainlink-ccv/protocol"
)

const (
	ethSourceSelector uint64 = 5_009_297_550_715_157_269
	ethSolanaSelector uint64 = 124_615_329_519_749_607

	ethTokenHex          = "0xaD6cbfC79DA040713BFFB939f16927c15BAdc837"
	ethControllerHex     = "0xf199FC4f70a020745c41aa452A0dc43DB9a2ca2D"
	ethAdminHex          = "0xbD590530dC8AD7427a526Bd071e4f3B6047B605E"
	ethRouterHex         = "0x80226fc0Ee2b096224EeAc085Bb9a8cba1146f7D"
	ethOnRampHex         = "0xc3423F3FB30857D9C14717b119884b1B63d250b7"
	ethRegistryModuleHex = "0x4855174E9479E211337832E109E7721d43A4CA64"
)

func sendFromEthereum(t *testing.T, rpcURL string, mint, poolConfig, receiver solana.PublicKey) (encoded []byte, messageID [32]byte) {
	t.Helper()
	f := evmForkLogin(t, rpcURL, 1)
	opts := &bind.CallOpts{Context: f.ctx}
	token := common.HexToAddress(ethTokenHex)
	controller := common.HexToAddress(ethControllerHex)
	router := common.HexToAddress(ethRouterHex)
	admin := common.HexToAddress(ethAdminHex)
	module := common.HexToAddress(ethRegistryModuleHex)
	amount := big.NewInt(1_000_000_000)
	var sender common.Address
	_, err := rand.Read(sender[:])
	require.NoError(t, err)

	require.Equal(t, admin, common.BytesToAddress(f.call(token, baseCalldata("getCCIPAdmin()"))))
	require.Equal(t, int64(1), new(big.Int).SetBytes(f.call(token, baseCalldata("hasRole(bytes32,address)", nil, admin.Bytes()))).Int64(), "ONyc admin")
	require.Equal(t, int64(9), new(big.Int).SetBytes(f.call(token, baseCalldata("decimals()"))).Int64())
	localRouter, err := baseRouterABI.NewRouter(router, f.eth)
	require.NoError(t, err)
	onRamp, err := localRouter.GetOnRamp(opts, ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, common.HexToAddress(ethOnRampHex), onRamp)
	ramp, err := ethOnRampABI.NewOnRamp(onRamp, f.eth)
	require.NoError(t, err)
	version, err := ramp.TypeAndVersion(opts)
	require.NoError(t, err)
	require.Equal(t, "OnRamp 2.0.0", version)
	static, err := ramp.GetStaticConfig(opts)
	require.NoError(t, err)
	require.Equal(t, ethSourceSelector, static.ChainSelector)
	destConfig, err := ramp.GetDestChainConfig(opts, ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, router, destConfig.Router)
	require.Equal(t, uint8(32), destConfig.AddressBytesLength)
	require.True(t, destConfig.TokenReceiverAllowed)
	require.Len(t, destConfig.OffRamp, 32)
	registry := static.TokenAdminRegistry
	localRegistry, err := baseRegistryABI.NewTokenAdminRegistry(registry, f.eth)
	require.NoError(t, err)
	beforeRegistration, err := localRegistry.GetTokenConfig(opts, token)
	require.NoError(t, err)
	require.Equal(t, baseRegistryABI.TokenAdminRegistryTokenConfig{}, beforeRegistration)
	rmn, err := localRouter.GetArmProxy(opts)
	require.NoError(t, err)
	require.NotEqual(t, common.Address{}, rmn)

	f.impersonate(sender)
	f.impersonate(admin)
	// At the pinned block ONyc has no BUFFER controller. Activate the deployed Diamond on this fork.
	require.Equal(t, common.Address{}, common.BytesToAddress(f.call(token, baseCalldata("bufferController()"))))
	f.tx(admin, &controller, baseCalldata("initializeBuffer(address)", token.Bytes()), nil)
	f.tx(admin, &token, baseCalldata("setBufferController(address)", controller.Bytes()), nil)
	f.tx(admin, &controller, baseCalldata("setBufferGrossApr(address,uint64)", token.Bytes(), big.NewInt(200_000).Bytes()), nil)
	require.Equal(t, controller, common.BytesToAddress(f.call(token, baseCalldata("bufferController()"))))

	poolArgs := basePack(t, ethPoolABI.BurnMintTokenPoolMetaData, "", token, uint8(9), common.Address{}, rmn, router)
	pool := f.tx(sender, nil, append(common.FromHex(ethPoolABI.BurnMintTokenPoolMetaData.Bin), poolArgs...), nil).ContractAddress
	localPool, err := ethPoolABI.NewBurnMintTokenPool(pool, f.eth)
	require.NoError(t, err)
	poolVersion, err := localPool.TypeAndVersion(opts)
	require.NoError(t, err)
	require.Equal(t, "BurnMintTokenPool 2.0.0", poolVersion)

	f.tx(admin, &module, basePack(t, baseRegistryModuleABI.RegistryModuleOwnerCustomMetaData, "registerAdminViaGetCCIPAdmin", token), nil)
	f.tx(admin, &registry, basePack(t, baseRegistryABI.TokenAdminRegistryMetaData, "acceptAdminRole", token), nil)
	f.tx(admin, &token, baseCalldata("grantMintAndBurnRoles(address)", pool.Bytes()), nil)
	for _, role := range []string{"isMinter(address)", "isBurner(address)"} {
		require.Equal(t, int64(1), new(big.Int).SetBytes(f.call(token, baseCalldata(role, pool.Bytes()))).Int64(), role)
	}

	rateLimit := ethPoolABI.RateLimiterConfig{IsEnabled: true, Capacity: big.NewInt(10_000_000_000), Rate: big.NewInt(1_000_000_000)}
	update := ethPoolABI.TokenPoolChainUpdate{
		RemoteChainSelector:       ethSolanaSelector,
		RemotePoolAddresses:       [][]byte{poolConfig[:]},
		RemoteTokenAddress:        mint[:],
		OutboundRateLimiterConfig: rateLimit,
		InboundRateLimiterConfig:  rateLimit,
	}
	f.tx(sender, &pool, basePack(t, ethPoolABI.BurnMintTokenPoolMetaData, "applyChainUpdates", []uint64{}, []ethPoolABI.TokenPoolChainUpdate{update}), nil)
	f.tx(admin, &registry, basePack(t, baseRegistryABI.TokenAdminRegistryMetaData, "setPool", token, pool), nil)
	registeredPool, err := ramp.GetPoolBySourceToken(opts, ethSolanaSelector, token)
	require.NoError(t, err)
	require.Equal(t, pool, registeredPool)
	remoteToken, err := localPool.GetRemoteToken(opts, ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, mint[:], remoteToken)
	remotePools, err := localPool.GetRemotePools(opts, ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, [][]byte{poolConfig[:]}, remotePools)

	f.tx(admin, &token, baseCalldata("grantMintRole(address)", sender.Bytes()), nil)
	f.tx(sender, &token, baseCalldata("mint(address,uint256)", sender.Bytes(), amount.Bytes()), nil)
	f.tx(admin, &token, baseCalldata("revokeMintRole(address)", sender.Bytes()), nil)
	f.tx(sender, &token, baseCalldata("approve(address,uint256)", router.Bytes(), amount.Bytes()), nil)

	// SVMExecutorArgsV1 derives the receiver's ATA and has no callback accounts.
	destBlob := append(common.FromHex("0x1a2b3c4d"), make([]byte, 10)...)
	// GenericExtraArgsV3 uses zero callback gas and default finality, CCVs and executor.
	extraArgs := append(common.FromHex("0xa69dd4aa"), make([]byte, 10)...)
	extraArgs = binary.BigEndian.AppendUint16(extraArgs, uint16(len(destBlob)))
	extraArgs = append(extraArgs, destBlob...)
	extraArgs = append(extraArgs, byte(len(receiver)))
	extraArgs = append(extraArgs, receiver[:]...)
	extraArgs = binary.BigEndian.AppendUint16(extraArgs, 0) // no token args
	message := baseRouterABI.ClientEVM2AnyMessage{
		Receiver:     make([]byte, 32),
		TokenAmounts: []baseRouterABI.ClientEVMTokenAmount{{Token: token, Amount: amount}},
		ExtraArgs:    extraArgs,
	}
	balanceBefore, supplyBefore := f.balance(token, sender), f.supply(token)
	_, timestampBefore := f.buffer(token, controller)
	require.Zero(t, balanceBefore.Cmp(amount), "funded Ethereum balance")
	fee, err := localRouter.GetFee(opts, ethSolanaSelector, message)
	require.NoError(t, err)
	// Give BUFFER a nonzero accrual interval regardless of fork RPC speed.
	head, err := f.eth.HeaderByNumber(f.ctx, nil)
	require.NoError(t, err)
	require.NoError(t, f.rpc.CallContext(f.ctx, nil, "evm_setNextBlockTimestamp", head.Time+60))
	receipt := f.tx(sender, &router, basePack(t, baseRouterABI.RouterMetaData, "ccipSend", ethSolanaSelector, message), fee)
	require.Zero(t, f.balance(token, sender).Sign(), "Ethereum user debit")
	bufferMinted := assertEVMBurn(t, f, token, controller, pool, receipt, amount, supplyBefore, timestampBefore)
	require.Positive(t, bufferMinted.Sign(), "Ethereum BUFFER accrued before the bridge burn")

	rampABI, err := ethOnRampABI.OnRampMetaData.GetAbi()
	require.NoError(t, err)
	var sent *ethOnRampABI.OnRampCCIPMessageSent
	for _, log := range receipt.Logs {
		if log.Address == onRamp && len(log.Topics) > 0 && log.Topics[0] == rampABI.Events["CCIPMessageSent"].ID {
			require.Nil(t, sent, "one v2 CCIPMessageSent per transfer")
			sent, err = ramp.ParseCCIPMessageSent(*log)
			require.NoError(t, err)
		}
	}
	require.NotNil(t, sent)
	require.Equal(t, ethSolanaSelector, sent.DestChainSelector)
	require.Equal(t, sender, sent.Sender)
	require.Zero(t, sent.TokenAmountBeforeTokenPoolFees.Cmp(amount))
	require.Equal(t, sent.MessageId, [32]byte(crypto.Keccak256Hash(sent.EncodedMessage)))
	decoded, err := protocol.DecodeMessage(sent.EncodedMessage)
	require.NoError(t, err)
	require.Equal(t, uint8(1), decoded.Version)
	require.Equal(t, ethSourceSelector, uint64(decoded.SourceChainSelector))
	require.Equal(t, ethSolanaSelector, uint64(decoded.DestChainSelector))
	require.Equal(t, destConfig.MessageNumber+1, uint64(decoded.SequenceNumber))
	require.Equal(t, common.LeftPadBytes(onRamp.Bytes(), 32), []byte(decoded.OnRampAddress))
	require.Equal(t, destConfig.OffRamp, []byte(decoded.OffRampAddress))
	require.Equal(t, common.LeftPadBytes(sender.Bytes(), 32), []byte(decoded.Sender))
	require.Equal(t, message.Receiver, []byte(decoded.Receiver))
	require.Equal(t, destBlob, []byte(decoded.DestBlob))
	require.Zero(t, decoded.CcipReceiveGasLimit)
	require.Empty(t, decoded.Data)
	transfer := decoded.TokenTransfer
	require.NotNil(t, transfer)
	require.Equal(t, common.LeftPadBytes(pool.Bytes(), 32), []byte(transfer.SourcePoolAddress))
	require.Equal(t, common.LeftPadBytes(token.Bytes(), 32), []byte(transfer.SourceTokenAddress))
	require.Equal(t, mint[:], []byte(transfer.DestTokenAddress))
	require.Equal(t, receiver[:], []byte(transfer.TokenReceiver))
	require.Zero(t, transfer.Amount.Cmp(amount))
	require.Equal(t, common.LeftPadBytes([]byte{9}, 32), []byte(transfer.ExtraData), "pool-encoded decimals")
	t.Logf("Ethereum Router send %s message %x sequence %d gas %d", receipt.TxHash, sent.MessageId, decoded.SequenceNumber, receipt.GasUsed)
	return sent.EncodedMessage, sent.MessageId
}

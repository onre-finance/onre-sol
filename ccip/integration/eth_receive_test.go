package contracts

import (
	"math/big"
	"testing"

	"github.com/ethereum/go-ethereum/accounts/abi/bind"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/crypto"
	routerbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/burn_mint_token_pool"
	committee "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/committee_verifier"
	offramp "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/offramp"
	resolverbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/versioned_verifier_resolver"
	"github.com/smartcontractkit/chainlink-ccv/protocol"
	"github.com/stretchr/testify/require"
)

const ethOffRampHex = "0x408428bca0e24A25ac8baAc1b70f64AF257717c3"

func receiveOnEthereum(t *testing.T, rpcURL string, outbound, inbound []byte, messageID [32]byte) {
	t.Helper()
	sent, err := protocol.DecodeMessage(outbound)
	require.NoError(t, err)
	back, err := protocol.DecodeMessage(inbound)
	require.NoError(t, err)
	require.Equal(t, protocol.ChainSelector(ethSolanaSelector), back.SourceChainSelector)
	require.Equal(t, protocol.ChainSelector(ethSourceSelector), back.DestChainSelector)
	require.Equal(t, sent.DestChainSelector, back.SourceChainSelector)
	require.Equal(t, sent.SourceChainSelector, back.DestChainSelector)
	require.Equal(t, [32]byte(crypto.Keccak256Hash(inbound)), messageID)
	require.NotNil(t, sent.TokenTransfer)
	require.NotNil(t, back.TokenTransfer)
	require.Equal(t, onreEVMAddress(t, sent.Sender), []byte(back.Receiver))
	require.Equal(t, []byte(back.Receiver), []byte(back.TokenTransfer.TokenReceiver))
	require.Equal(t, sent.TokenTransfer.DestTokenAddress, back.TokenTransfer.SourceTokenAddress)
	amount := big.NewInt(1_000_000_000)
	require.Equal(t, amount, sent.TokenTransfer.Amount)
	require.Equal(t, amount, back.TokenTransfer.Amount)
	require.Empty(t, back.Data)
	require.Zero(t, back.CcipReceiveGasLimit)

	fork := evmForkLogin(t, rpcURL, 1)
	call := &bind.CallOpts{Context: fork.ctx}
	token := common.HexToAddress(ethTokenHex)
	require.Equal(t, token.Bytes(), onreEVMAddress(t, sent.TokenTransfer.SourceTokenAddress))
	require.Equal(t, token.Bytes(), []byte(back.TokenTransfer.DestTokenAddress))
	receiver := common.BytesToAddress(back.Receiver)
	rampAddress := common.HexToAddress(ethOffRampHex)
	require.Equal(t, rampAddress.Bytes(), []byte(back.OffRampAddress))
	ramp, err := offramp.NewOffRamp(rampAddress, fork.eth)
	require.NoError(t, err)
	version, err := ramp.TypeAndVersion(call)
	require.NoError(t, err)
	require.Equal(t, "OffRamp 2.0.0", version)
	staticConfig, err := ramp.GetStaticConfig(call)
	require.NoError(t, err)
	require.EqualValues(t, ethSourceSelector, staticConfig.LocalChainSelector)
	lane, err := ramp.GetSourceChainConfig(call, ethSolanaSelector)
	require.NoError(t, err)
	require.True(t, lane.IsEnabled)
	require.Contains(t, lane.OnRamps, []byte(back.OnRampAddress))

	router, err := routerbinding.NewRouter(lane.Router, fork.eth)
	require.NoError(t, err)
	registered, err := router.IsOffRamp(call, ethSolanaSelector, rampAddress)
	require.NoError(t, err)
	require.True(t, registered)
	poolAddress := common.BytesToAddress(onreEVMAddress(t, sent.TokenTransfer.SourcePoolAddress))
	pool, err := poolbinding.NewBurnMintTokenPool(poolAddress, fork.eth)
	require.NoError(t, err)
	remotePools, err := pool.GetRemotePools(call, ethSolanaSelector)
	require.NoError(t, err)
	require.Contains(t, remotePools, []byte(back.TokenTransfer.SourcePoolAddress))
	remoteToken, err := pool.GetRemoteToken(call, ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, remoteToken, []byte(back.TokenTransfer.SourceTokenAddress))

	ccvs, err := ramp.GetCCVsForMessage(call, inbound)
	require.NoError(t, err)
	require.Len(t, ccvs.RequiredCCVs, 1)
	require.Empty(t, ccvs.OptionalCCVs)
	require.Zero(t, ccvs.Threshold)
	require.Contains(t, lane.DefaultCCVs, ccvs.RequiredCCVs[0])
	oracle, proof := attestEthereumReturn(t, fork, ccvs.RequiredCCVs[0], messageID)
	controller := common.BytesToAddress(fork.call(token, baseCalldata("bufferController()")))
	require.Equal(t, common.HexToAddress(ethControllerHex), controller)
	require.NotEqual(t, receiver, controller)
	before := readBaseReceiveBalances(fork, token, controller, receiver)
	require.Equal(t, before.supply, before.previousSupply, "BUFFER baseline after source burn")
	state, err := ramp.GetExecutionState(call, messageID)
	require.NoError(t, err)
	require.Zero(t, state)

	// Advance fork time so the return exercises a nonzero BUFFER mint even with a warm RPC cache.
	head, err := fork.eth.HeaderByNumber(fork.ctx, nil)
	require.NoError(t, err)
	require.NoError(t, fork.rpc.CallContext(fork.ctx, nil, "evm_setNextBlockTimestamp", head.Time+60))

	// The OffRamp can record an inner failure even when the outer transaction succeeds.
	oracle.GasLimit = 2_000_000
	tx, err := ramp.Execute(oracle, inbound, ccvs.RequiredCCVs, [][]byte{proof}, 0)
	receipt := baseReceiveReceipt(t, fork.eth, tx, err)
	var executed, poolMint bool
	for _, log := range receipt.Logs {
		if log.Address == rampAddress && len(log.Topics) > 0 && log.Topics[0] == (offramp.OffRampExecutionStateChanged{}).Topic() {
			event, err := ramp.ParseExecutionStateChanged(*log)
			require.NoError(t, err)
			require.Equal(t, uint8(2), event.State, "OffRamp execution failed, return data %x", event.ReturnData)
			require.Equal(t, messageID, event.MessageId)
			require.EqualValues(t, ethSolanaSelector, event.SourceChainSelector)
			require.EqualValues(t, back.SequenceNumber, event.MessageNumber)
			executed = true
		}
		if log.Address == poolAddress && len(log.Topics) > 0 && log.Topics[0] == (poolbinding.BurnMintTokenPoolReleasedOrMinted{}).Topic() {
			event, err := pool.ParseReleasedOrMinted(*log)
			require.NoError(t, err)
			require.EqualValues(t, ethSolanaSelector, event.RemoteChainSelector)
			require.Equal(t, token, event.Token)
			require.Equal(t, rampAddress, event.Sender)
			require.Equal(t, receiver, event.Recipient)
			require.Equal(t, amount, event.Amount)
			poolMint = true
		}
	}
	require.True(t, executed && poolMint, "missing events: pool=%t execution=%t", poolMint, executed)
	state, err = ramp.GetExecutionState(call, messageID)
	require.NoError(t, err)
	require.Equal(t, uint8(2), state)

	accrued := assertReceiveBufferEvents(t, receipt, token, controller, receiver, amount, before)
	require.Positive(t, accrued.Sign(), "Ethereum BUFFER accrued before the bridge mint")
	after := readBaseReceiveBalances(fork, token, controller, receiver)
	require.Equal(t, amount, new(big.Int).Sub(after.receiver, before.receiver), "receiver credit")
	require.Equal(t, accrued, new(big.Int).Sub(after.controller, before.controller), "BUFFER mint reconciles controller balance")
	require.Equal(t, new(big.Int).Add(amount, accrued), new(big.Int).Sub(after.supply, before.supply), "mint supply delta")
	require.Equal(t, after.supply, after.previousSupply, "BUFFER baseline")
	block, err := fork.eth.HeaderByNumber(fork.ctx, receipt.BlockNumber)
	require.NoError(t, err)
	require.Equal(t, block.Time, after.timestamp, "BUFFER accrual timestamp")
	t.Logf("Ethereum return OffRamp=%s execute=%s messageID=%x gas=%d amount=%s bufferMint=%s", rampAddress, receipt.TxHash, messageID, receipt.GasUsed, amount, accrued)
}

func attestEthereumReturn(t *testing.T, fork *baseFork, resolverAddress common.Address, messageID [32]byte) (*bind.TransactOpts, []byte) {
	t.Helper()
	call := &bind.CallOpts{Context: fork.ctx}
	resolver, err := resolverbinding.NewVersionedVerifierResolver(resolverAddress, fork.eth)
	require.NoError(t, err)
	verifierAddress, err := resolver.GetOutboundImplementation(call, ethSolanaSelector, nil)
	require.NoError(t, err)
	require.NotEqual(t, common.Address{}, verifierAddress)
	verifier, err := committee.NewCommitteeVerifier(verifierAddress, fork.eth)
	require.NoError(t, err)
	version, err := verifier.TypeAndVersion(call)
	require.NoError(t, err)
	require.Equal(t, "CommitteeVerifier 2.0.0", version)
	tag, err := verifier.VersionTag(call)
	require.NoError(t, err)
	key, err := crypto.GenerateKey()
	require.NoError(t, err)
	chainID, err := fork.eth.ChainID(fork.ctx)
	require.NoError(t, err)
	oracle, err := bind.NewKeyedTransactorWithChainID(key, chainID)
	require.NoError(t, err)
	oracle.Context = fork.ctx
	require.NoError(t, fork.rpc.CallContext(fork.ctx, nil, "anvil_setBalance", oracle.From, "0x56bc75e2d63100000"))

	r, s, signer, err := protocol.SignV27(crypto.Keccak256(tag[:], messageID[:]), key)
	require.NoError(t, err)
	signatures, err := protocol.EncodeSignatures([]protocol.Data{{R: r, S: s, Signer: signer}})
	require.NoError(t, err)
	proof := append(tag[:], signatures...)
	inboundVerifier, err := resolver.GetInboundImplementation(call, proof)
	require.NoError(t, err)
	require.Equal(t, verifierAddress, inboundVerifier)
	owner, err := verifier.Owner(call)
	require.NoError(t, err)
	fork.impersonate(owner)
	configure := basePack(t, committee.CommitteeVerifierMetaData, "applySignatureConfigs", []uint64{}, []committee.SignatureQuorumValidatorSignatureConfig{{
		SourceChainSelector: ethSolanaSelector, Threshold: 1, Signers: []common.Address{signer},
	}})
	fork.tx(owner, &verifierAddress, configure, nil)
	require.NoError(t, fork.rpc.CallContext(fork.ctx, nil, "anvil_stopImpersonatingAccount", owner))
	config, err := verifier.GetSignatureConfig(call, ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, uint8(1), config.Threshold)
	require.Equal(t, []common.Address{signer}, config.Signers)
	return oracle, proof
}

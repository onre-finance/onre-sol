package contracts

import (
	"crypto/ecdsa"
	"math/big"
	"testing"

	"github.com/ethereum/go-ethereum/accounts/abi/bind"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/stretchr/testify/require"

	routerbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/burn_mint_token_pool"
	verifierbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/committee_verifier"
	offrampbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/offramp"
	resolverbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v2_0_0/versioned_verifier_resolver"
	"github.com/smartcontractkit/chainlink-ccv/protocol"
)

const (
	ethOffRampVersion  = "OffRamp 2.0.0"
	ethVerifierVersion = "CommitteeVerifier 2.0.0"
	// One test signature satisfies the forked CommitteeVerifier.
	ethVerifierThreshold = 1
	// Execute takes a gas limit override for the receiver callback; zero keeps the message's.
	ethNoGasLimitOverride = 0
)

// ethOffRamp is Ethereum's deployed CCIP 2.0 OffRamp, which ethereum.patch also gives the
// local Solana Router as the lane's destination.
var ethOffRamp = common.HexToAddress("0x408428bca0e24A25ac8baAc1b70f64AF257717c3")

// receiveOnEthereum executes the Solana Router's message unchanged on the Ethereum fork's
// deployed OffRamp and checks the mint. outbound is the message that funded Solana.
func receiveOnEthereum(t *testing.T, rpcURL string, outbound, inbound []byte, messageID [32]byte) {
	t.Helper()
	sent, back := decodeEthereumReturn(t, outbound, inbound, messageID)
	ret := openEthereumReturn(t, rpcURL, sent, back, messageID)
	verifiers := ret.requiredVerifiers(inbound)
	oracle, proof := attestEthereumReturn(t, ret.evmFork, verifiers[0], messageID)

	require.Equal(t, ret.controller, ret.callAddress(ret.address, "bufferController()"))
	require.NotEqual(t, ret.receiver, ret.controller)
	before := readEVMBalances(ret.evmToken, ret.receiver)
	require.Equal(t, before.supply, before.previousSupply, "BUFFER baseline after source burn")
	require.Zero(t, ret.executionState())

	ret.advanceNextBlock()
	oracle.GasLimit = evmExecuteGasLimit
	receipt := ret.mined(ret.ramp.Execute(oracle, inbound, verifiers, [][]byte{proof}, ethNoGasLimitOverride))
	ret.assertExecuted(receipt)

	accrued := assertReceiveBufferEvents(t, ret.evmToken, receipt, ret.receiver, ret.amount(), before)
	require.Positive(t, accrued.Sign(), "Ethereum BUFFER accrued before the bridge mint")
	assertEVMMint(t, ret.evmToken, receipt, ret.receiver, ret.amount(), accrued, before)
	t.Logf("Ethereum return OffRamp=%s execute=%s messageID=%x gas=%d amount=%s bufferMint=%s", ethOffRamp, receipt.TxHash, messageID, receipt.GasUsed, ret.amount(), accrued)
}

// decodeEthereumReturn checks that the inbound message undoes the outbound one.
func decodeEthereumReturn(t *testing.T, outbound, inbound []byte, messageID [32]byte) (sent, back *protocol.Message) {
	t.Helper()
	sent, err := protocol.DecodeMessage(outbound)
	require.NoError(t, err)
	back, err = protocol.DecodeMessage(inbound)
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
	amount := big.NewInt(onreBridgeAmount)
	require.Equal(t, amount, sent.TokenTransfer.Amount)
	require.Equal(t, amount, back.TokenTransfer.Amount)
	require.Empty(t, back.Data)
	require.Zero(t, back.CcipReceiveGasLimit)
	return sent, back
}

// ethereumReturn is a Solana message that the fork's deployed OffRamp executes.
type ethereumReturn struct {
	evmToken
	back      *protocol.Message
	messageID [32]byte
	receiver  common.Address
	ramp      *offrampbinding.OffRamp
	lane      offrampbinding.OffRampSourceChainConfig
	pool      *poolbinding.BurnMintTokenPool
}

// openEthereumReturn checks the deployed OffRamp and the pool that sendFromEthereum deployed.
func openEthereumReturn(t *testing.T, rpcURL string, sent, back *protocol.Message, messageID [32]byte) *ethereumReturn {
	t.Helper()
	fork := connectEVMFork(t, rpcURL, ethereumMainnet)
	ret := &ethereumReturn{
		evmToken: evmToken{evmFork: fork, address: ethereumMainnet.token, controller: ethereumMainnet.controller},
		back:     back, messageID: messageID, receiver: common.BytesToAddress(back.Receiver),
	}
	require.Equal(t, ret.address.Bytes(), onreEVMAddress(t, sent.TokenTransfer.SourceTokenAddress))
	require.Equal(t, ret.address.Bytes(), []byte(back.TokenTransfer.DestTokenAddress))
	require.Equal(t, ethOffRamp.Bytes(), []byte(back.OffRampAddress))
	ret.openOffRamp()
	ret.openPool(common.BytesToAddress(onreEVMAddress(t, sent.TokenTransfer.SourcePoolAddress)))
	return ret
}

func (r *ethereumReturn) openOffRamp() {
	r.t.Helper()
	opts := r.callOpts()
	var err error
	r.ramp, err = offrampbinding.NewOffRamp(ethOffRamp, r.eth)
	require.NoError(r.t, err)
	version, err := r.ramp.TypeAndVersion(opts)
	require.NoError(r.t, err)
	require.Equal(r.t, ethOffRampVersion, version)
	staticConfig, err := r.ramp.GetStaticConfig(opts)
	require.NoError(r.t, err)
	require.EqualValues(r.t, ethSourceSelector, staticConfig.LocalChainSelector)
	r.lane, err = r.ramp.GetSourceChainConfig(opts, ethSolanaSelector)
	require.NoError(r.t, err)
	require.True(r.t, r.lane.IsEnabled)
	require.Contains(r.t, r.lane.OnRamps, []byte(r.back.OnRampAddress))

	router, err := routerbinding.NewRouter(r.lane.Router, r.eth)
	require.NoError(r.t, err)
	registered, err := router.IsOffRamp(opts, ethSolanaSelector, ethOffRamp)
	require.NoError(r.t, err)
	require.True(r.t, registered)
}

func (r *ethereumReturn) openPool(address common.Address) {
	r.t.Helper()
	opts := r.callOpts()
	var err error
	r.pool, err = poolbinding.NewBurnMintTokenPool(address, r.eth)
	require.NoError(r.t, err)
	remotePools, err := r.pool.GetRemotePools(opts, ethSolanaSelector)
	require.NoError(r.t, err)
	require.Contains(r.t, remotePools, []byte(r.back.TokenTransfer.SourcePoolAddress))
	remoteToken, err := r.pool.GetRemoteToken(opts, ethSolanaSelector)
	require.NoError(r.t, err)
	require.Equal(r.t, remoteToken, []byte(r.back.TokenTransfer.SourceTokenAddress))
}

func (r *ethereumReturn) amount() *big.Int { return r.back.TokenTransfer.Amount }

// requiredVerifiers expects the lane's single default verifier.
func (r *ethereumReturn) requiredVerifiers(inbound []byte) []common.Address {
	r.t.Helper()
	ccvs, err := r.ramp.GetCCVsForMessage(r.callOpts(), inbound)
	require.NoError(r.t, err)
	require.Len(r.t, ccvs.RequiredCCVs, 1)
	require.Empty(r.t, ccvs.OptionalCCVs)
	require.Zero(r.t, ccvs.Threshold)
	require.Contains(r.t, r.lane.DefaultCCVs, ccvs.RequiredCCVs[0])
	return ccvs.RequiredCCVs
}

func (r *ethereumReturn) executionState() uint8 {
	r.t.Helper()
	state, err := r.ramp.GetExecutionState(r.callOpts(), r.messageID)
	require.NoError(r.t, err)
	return state
}

func (r *ethereumReturn) assertExecuted(receipt *types.Receipt) {
	r.t.Helper()
	var executed, poolMint bool
	for _, log := range receipt.Logs {
		if log.Address == ethOffRamp && evmHasTopic(log, (offrampbinding.OffRampExecutionStateChanged{}).Topic()) {
			event, err := r.ramp.ParseExecutionStateChanged(*log)
			require.NoError(r.t, err)
			require.Equal(r.t, ccipExecutionSuccess, event.State, "OffRamp execution failed, return data %x", event.ReturnData)
			require.Equal(r.t, r.messageID, event.MessageId)
			require.EqualValues(r.t, ethSolanaSelector, event.SourceChainSelector)
			require.EqualValues(r.t, r.back.SequenceNumber, event.MessageNumber)
			executed = true
		}
		if log.Address == r.pool.Address() && evmHasTopic(log, (poolbinding.BurnMintTokenPoolReleasedOrMinted{}).Topic()) {
			event, err := r.pool.ParseReleasedOrMinted(*log)
			require.NoError(r.t, err)
			require.EqualValues(r.t, ethSolanaSelector, event.RemoteChainSelector)
			require.Equal(r.t, r.address, event.Token)
			require.Equal(r.t, ethOffRamp, event.Sender)
			require.Equal(r.t, r.receiver, event.Recipient)
			require.Equal(r.t, r.amount(), event.Amount)
			poolMint = true
		}
	}
	require.True(r.t, executed && poolMint, "missing events: pool=%t execution=%t", poolMint, executed)
	require.Equal(r.t, ccipExecutionSuccess, r.executionState())
}

// attestEthereumReturn makes one oracle the CommitteeVerifier's quorum for Solana and signs
// the message as that oracle, which also executes it.
func attestEthereumReturn(t *testing.T, fork *evmFork, resolverAddress common.Address, messageID [32]byte) (*bind.TransactOpts, []byte) {
	t.Helper()
	opts := fork.callOpts()
	resolver, err := resolverbinding.NewVersionedVerifierResolver(resolverAddress, fork.eth)
	require.NoError(t, err)
	verifierAddress, err := resolver.GetOutboundImplementation(opts, ethSolanaSelector, nil)
	require.NoError(t, err)
	require.NotEqual(t, common.Address{}, verifierAddress)
	verifier, err := verifierbinding.NewCommitteeVerifier(verifierAddress, fork.eth)
	require.NoError(t, err)
	version, err := verifier.TypeAndVersion(opts)
	require.NoError(t, err)
	require.Equal(t, ethVerifierVersion, version)

	oracle, key := fork.newOracle()
	signer, proof := signEthereumProof(t, fork, verifier, key, messageID)
	inboundVerifier, err := resolver.GetInboundImplementation(opts, proof)
	require.NoError(t, err)
	require.Equal(t, verifierAddress, inboundVerifier)
	setEthereumVerifierSigner(t, fork, verifier, signer)
	return oracle, proof
}

// signEthereumProof returns the verifier's version tag, by which the resolver finds the
// verifier, followed by the signature.
func signEthereumProof(t *testing.T, fork *evmFork, verifier *verifierbinding.CommitteeVerifier, key *ecdsa.PrivateKey, messageID [32]byte) (common.Address, []byte) {
	t.Helper()
	tag, err := verifier.VersionTag(fork.callOpts())
	require.NoError(t, err)
	r, s, signer, err := protocol.SignV27(crypto.Keccak256(tag[:], messageID[:]), key)
	require.NoError(t, err)
	signatures, err := protocol.EncodeSignatures([]protocol.Data{{R: r, S: s, Signer: signer}})
	require.NoError(t, err)
	return signer, append(tag[:], signatures...)
}

func setEthereumVerifierSigner(t *testing.T, fork *evmFork, verifier *verifierbinding.CommitteeVerifier, signer common.Address) {
	t.Helper()
	address := verifier.Address()
	owner, err := verifier.Owner(fork.callOpts())
	require.NoError(t, err)
	fork.impersonate(owner)
	configure := evmPack(t, verifierbinding.CommitteeVerifierMetaData, "applySignatureConfigs", []uint64{}, []verifierbinding.SignatureQuorumValidatorSignatureConfig{{
		SourceChainSelector: ethSolanaSelector, Threshold: ethVerifierThreshold, Signers: []common.Address{signer},
	}})
	fork.tx(owner, &address, configure, nil)
	fork.stopImpersonating(owner)
	config, err := verifier.GetSignatureConfig(fork.callOpts(), ethSolanaSelector)
	require.NoError(t, err)
	require.Equal(t, uint8(ethVerifierThreshold), config.Threshold)
	require.Equal(t, []common.Address{signer}, config.Signers)
}

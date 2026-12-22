package contracts

import (
	"crypto/ecdsa"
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
	offrampbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/offramp"
	codecbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/report_codec"
	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_1/burn_mint_token_pool"
)

const (
	// Internal.MessageExecutionState.SUCCESS
	ccipExecutionSuccess = uint8(2)
	// An OffRamp records an inner failure without reverting the outer transaction, so gas
	// estimation can settle on too little for the mint. Supply the token gas budget outright.
	evmExecuteGasLimit = 2_000_000
	// Gas the source chain commits for the destination pool's mint.
	baseDestGasAmount = 1_000_000

	// MultiOCR3Base plugin types.
	ocrPluginCommit  = uint8(0)
	ocrPluginExecute = uint8(1)
	// OCR tolerates F faulty oracles out of 3F+1 and needs F+1 signatures on a commit report.
	ocrFaulty     = 1
	ocrSigners    = 3*ocrFaulty + 1
	ocrSignatures = ocrFaulty + 1
	// A fresh OffRamp has seen no report, so any positive OCR sequence number is valid.
	ocrSequence = 1

	// Positions inside the ABI type of decodeExecuteReport's ExecutionReport[]: the messages
	// of a report, and the token amounts of a message.
	reportMessagesField      = 1
	messageTokenAmountsField = 5
)

// receiveOnBase relays a Solana message to the Base Sepolia fork over a CCIP 1.6 OffRamp and
// checks the mint. sent is the transfer that funded Solana, whose pool the return must use.
func receiveOnBase(t *testing.T, rpcURL string, sent, back baseTransfer) {
	t.Helper()
	assertBaseReturn(t, sent, back)
	ret := openBaseReturn(t, rpcURL, sent, back)
	ret.deployOffRamp()
	ret.registerOffRamp()

	message := ret.message()
	root, report := encodeBaseExecuteReport(t, message, back.OnRamp)
	commitHash, executeContext := ret.commit(root)

	token := evmToken{evmFork: ret.evmFork, address: ret.token, controller: ret.callAddress(ret.token, "bufferController()")}
	require.NotEqual(t, common.Address{}, token.controller)
	require.NotEqual(t, ret.receiver, token.controller)
	before := readEVMBalances(token, ret.receiver)
	require.Equal(t, before.supply, before.previousSupply, "BUFFER baseline after source burn")

	ret.oracle.GasLimit = evmExecuteGasLimit
	receipt := ret.mined(ret.ramp.Execute(ret.oracle, executeContext, report))
	ret.assertExecuted(receipt, message, root)
	accrued := assertReceiveBufferEvents(t, token, receipt, ret.receiver, message.TokenAmounts[0].Amount, before)
	assertEVMMint(t, token, receipt, ret.receiver, message.TokenAmounts[0].Amount, accrued, before)
	t.Logf("Base return OffRamp=%s commit=%s execute=%s gas=%d amount=%s bufferMint=%s",
		ret.ramp.Address(), commitHash, receipt.TxHash, receipt.GasUsed, message.TokenAmounts[0].Amount, accrued)
}

// assertBaseReturn checks that back undoes sent and has the widths the 1.6 OffRamp expects.
func assertBaseReturn(t *testing.T, sent, back baseTransfer) {
	t.Helper()
	require.Len(t, back.Receiver, common.AddressLength)
	require.Len(t, back.DestToken, common.AddressLength)
	require.Len(t, back.OnRamp, solana.PublicKeyLength)
	require.Len(t, back.Sender, solana.PublicKeyLength)
	require.Len(t, back.Pool, solana.PublicKeyLength)
	require.Len(t, back.MessageID, common.HashLength)
	require.Equal(t, sent.DestSelector, back.SourceSelector)
	require.Equal(t, sent.SourceSelector, back.DestSelector)
	require.Equal(t, sent.DestToken, back.Token)
	require.Equal(t, onreEVMAddress(t, sent.Token), back.DestToken)
	require.Equal(t, onreEVMAddress(t, sent.Sender), back.Receiver)
	require.Positive(t, back.Amount)
	require.Equal(t, sent.Amount, back.Amount, "return amount")
}

// baseReturn is a transfer from Solana that a local OffRamp and oracle deliver on the fork.
type baseReturn struct {
	*evmFork
	back            baseTransfer
	token, receiver common.Address
	pool            *poolbinding.BurnMintTokenPool
	routerAddress   common.Address
	router          *routerbinding.Router

	// Configuration of the OffRamp deployed on Base Sepolia.
	staticConfig  offrampbinding.OffRampStaticConfig
	dynamicConfig offrampbinding.OffRampDynamicConfig

	oracle *bind.TransactOpts
	ramp   *offrampbinding.OffRamp
}

// openBaseReturn finds the Solana lane through the pool that sendFromBase deployed.
func openBaseReturn(t *testing.T, rpcURL string, sent, back baseTransfer) *baseReturn {
	t.Helper()
	ret := &baseReturn{
		evmFork: connectEVMFork(t, rpcURL, baseSepolia), back: back,
		token: common.BytesToAddress(back.DestToken), receiver: common.BytesToAddress(back.Receiver),
	}
	var err error
	ret.pool, err = poolbinding.NewBurnMintTokenPool(common.BytesToAddress(onreEVMAddress(t, sent.Pool)), ret.eth)
	require.NoError(t, err)
	remotePools, err := ret.pool.GetRemotePools(ret.callOpts(), back.SourceSelector)
	require.NoError(t, err)
	require.Contains(t, remotePools, back.Pool)
	ret.routerAddress, err = ret.pool.GetRouter(ret.callOpts())
	require.NoError(t, err)
	ret.router, err = routerbinding.NewRouter(ret.routerAddress, ret.eth)
	require.NoError(t, err)

	deployed, err := offrampbinding.NewOffRamp(ret.deployedOffRamp(), ret.eth)
	require.NoError(t, err)
	ret.staticConfig, err = deployed.GetStaticConfig(ret.callOpts())
	require.NoError(t, err)
	require.Equal(t, back.DestSelector, ret.staticConfig.ChainSelector)
	ret.dynamicConfig, err = deployed.GetDynamicConfig(ret.callOpts())
	require.NoError(t, err)
	return ret
}

func (r *baseReturn) deployedOffRamp() common.Address {
	r.t.Helper()
	ramps, err := r.router.GetOffRamps(r.callOpts())
	require.NoError(r.t, err)
	var ramp common.Address
	for _, entry := range ramps {
		if entry.SourceChainSelector == r.back.SourceSelector {
			ramp = entry.OffRamp
		}
	}
	require.NotEqual(r.t, common.Address{}, ramp, "fork must have a Solana OffRamp")
	return ramp
}

// deployOffRamp deploys a second standard OffRamp with the deployed one's configuration, so
// the deployed OffRamp keeps its lane state and oracles.
func (r *baseReturn) deployOffRamp() {
	r.t.Helper()
	r.oracle, _ = r.newOracle()
	_, tx, ramp, err := offrampbinding.DeployOffRamp(r.oracle, r.eth, r.staticConfig, r.dynamicConfig, []offrampbinding.OffRampSourceChainConfigArgs{{
		Router: r.routerAddress, SourceChainSelector: r.back.SourceSelector, IsEnabled: true,
		IsRMNVerificationDisabled: true, OnRamp: r.back.OnRamp,
	}})
	r.mined(tx, err)
	r.ramp = ramp
	lane, err := ramp.GetSourceChainConfig(r.callOpts(), r.back.SourceSelector)
	require.NoError(r.t, err)
	require.Equal(r.t, r.back.Sequence, lane.MinSeqNr, "the fresh fixture must relay the first message")
}

// registerOffRamp adds the local OffRamp to the Router, which the pool asks who may mint.
func (r *baseReturn) registerOffRamp() {
	r.t.Helper()
	owner, err := r.router.Owner(r.callOpts())
	require.NoError(r.t, err)
	r.impersonate(owner)
	registration := evmPack(r.t, routerbinding.RouterMetaData, "applyRampUpdates",
		[]routerbinding.RouterOnRamp{}, []routerbinding.RouterOffRamp{}, []routerbinding.RouterOffRamp{{
			SourceChainSelector: r.back.SourceSelector, OffRamp: r.ramp.Address(),
		}})
	r.tx(owner, &r.routerAddress, registration, nil)
	r.stopImpersonating(owner)
	registered, err := r.router.IsOffRamp(r.callOpts(), r.back.SourceSelector, r.ramp.Address())
	require.NoError(r.t, err)
	require.True(r.t, registered)
}

func (r *baseReturn) message() offrampbinding.InternalAny2EVMRampMessage {
	return offrampbinding.InternalAny2EVMRampMessage{
		Header: offrampbinding.InternalRampMessageHeader{
			MessageId: common.BytesToHash(r.back.MessageID), SourceChainSelector: r.back.SourceSelector,
			DestChainSelector: r.back.DestSelector, SequenceNumber: r.back.Sequence,
		},
		Sender: r.back.Sender, Receiver: r.receiver, GasLimit: new(big.Int),
		TokenAmounts: []offrampbinding.InternalAny2EVMTokenTransfer{{
			SourcePoolAddress: r.back.Pool, DestTokenAddress: r.token, ExtraData: r.back.ExtraData,
			DestGasAmount: baseDestGasAmount, Amount: new(big.Int).SetUint64(r.back.Amount),
		}},
	}
}

// commit gives the OffRamp local OCR signers and commits root. It returns the transaction and
// the report context for executing the message.
func (r *baseReturn) commit(root common.Hash) (common.Hash, [2][32]byte) {
	r.t.Helper()
	commitDigest := crypto.Keccak256Hash([]byte("OnRe local OCR commit"), r.ramp.Address().Bytes())
	executeDigest := crypto.Keccak256Hash([]byte("OnRe local OCR execute"), r.ramp.Address().Bytes())
	signerKeys := r.configureOCR(commitDigest, executeDigest)

	report := r.encodeCommitReport(root)
	sequence := common.BigToHash(big.NewInt(ocrSequence))
	rs, ss, rawVs := signOCRReport(r.t, signerKeys, report, commitDigest, sequence)
	receipt := r.mined(r.ramp.Commit(r.oracle, [2][32]byte{commitDigest, sequence}, report, rs, ss, rawVs))
	r.assertCommitted(receipt, root)
	return receipt.TxHash, [2][32]byte{executeDigest, sequence}
}

func (r *baseReturn) configureOCR(commitDigest, executeDigest common.Hash) [ocrSigners]*ecdsa.PrivateKey {
	r.t.Helper()
	var signerKeys [ocrSigners]*ecdsa.PrivateKey
	signers := make([]common.Address, len(signerKeys))
	for i := range signerKeys {
		key, err := crypto.GenerateKey()
		require.NoError(r.t, err)
		signerKeys[i] = key
		signers[i] = crypto.PubkeyToAddress(key.PublicKey)
	}
	transmitters := []common.Address{r.oracle.From}
	r.mined(r.ramp.SetOCR3Configs(r.oracle, []offrampbinding.MultiOCR3BaseOCRConfigArgs{
		{ConfigDigest: commitDigest, OcrPluginType: ocrPluginCommit, F: ocrFaulty, IsSignatureVerificationEnabled: true, Signers: signers, Transmitters: transmitters},
		{ConfigDigest: executeDigest, OcrPluginType: ocrPluginExecute, F: ocrFaulty, Transmitters: transmitters},
	}))
	return signerKeys
}

func (r *baseReturn) encodeCommitReport(root common.Hash) []byte {
	r.t.Helper()
	reportCodec, err := codecbinding.ReportCodecMetaData.GetAbi()
	require.NoError(r.t, err)
	report, err := reportCodec.Methods["decodeCommitReport"].Outputs.Pack(codecbinding.OffRampCommitReport{
		UnblessedMerkleRoots: []codecbinding.InternalMerkleRoot{{
			SourceChainSelector: r.back.SourceSelector, OnRampAddress: r.back.OnRamp,
			MinSeqNr: r.back.Sequence, MaxSeqNr: r.back.Sequence, MerkleRoot: root,
		}},
	})
	require.NoError(r.t, err)
	return report
}

// signOCRReport returns the signatures split into r, s and one packed word of recovery IDs.
func signOCRReport(t *testing.T, keys [ocrSigners]*ecdsa.PrivateKey, report []byte, digest, sequence common.Hash) (rs, ss [][32]byte, rawVs [32]byte) {
	t.Helper()
	signingHash := crypto.Keccak256(crypto.Keccak256(report), digest[:], sequence[:])
	rs, ss = make([][32]byte, ocrSignatures), make([][32]byte, ocrSignatures)
	for i := range rs {
		signature, err := crypto.Sign(signingHash, keys[i])
		require.NoError(t, err)
		copy(rs[i][:], signature[:32])
		copy(ss[i][:], signature[32:crypto.RecoveryIDOffset])
		rawVs[i] = signature[crypto.RecoveryIDOffset]
	}
	return rs, ss, rawVs
}

func (r *baseReturn) assertCommitted(receipt *types.Receipt, root common.Hash) {
	r.t.Helper()
	committedAt, err := r.ramp.GetMerkleRoot(r.callOpts(), r.back.SourceSelector, root)
	require.NoError(r.t, err)
	require.Positive(r.t, committedAt.Sign())
	var committed bool
	for _, log := range receipt.Logs {
		if log.Address != r.ramp.Address() {
			continue
		}
		if event, err := r.ramp.ParseCommitReportAccepted(*log); err == nil {
			require.Len(r.t, event.UnblessedMerkleRoots, 1)
			require.Equal(r.t, root, common.Hash(event.UnblessedMerkleRoots[0].MerkleRoot))
			committed = true
		}
	}
	require.True(r.t, committed, "missing OffRamp commitment event")
}

// encodeBaseExecuteReport returns the message's leaf hash, which is also the Merkle root of
// a report with one message, and the report that executes it.
func encodeBaseExecuteReport(t *testing.T, message offrampbinding.InternalAny2EVMRampMessage, onRamp []byte) (common.Hash, []byte) {
	t.Helper()
	reportCodec, err := codecbinding.ReportCodecMetaData.GetAbi()
	require.NoError(t, err)
	executeArguments := reportCodec.Methods["decodeExecuteReport"].Outputs
	report := offrampbinding.InternalExecutionReport{
		SourceChainSelector: message.Header.SourceChainSelector,
		Messages:            []offrampbinding.InternalAny2EVMRampMessage{message},
		OffchainTokenData:   [][][]byte{make([][]byte, len(message.TokenAmounts))}, ProofFlagBits: new(big.Int),
	}
	encoded, err := executeArguments.Pack([]offrampbinding.InternalExecutionReport{report})
	require.NoError(t, err)
	messageABI := executeArguments[0].Type.Elem.TupleElems[reportMessagesField].Elem
	tokensABI := abi.Arguments{{Type: *messageABI.TupleElems[messageTokenAmountsField]}}
	tokenData, err := tokensABI.Pack(message.TokenAmounts)
	require.NoError(t, err)
	return hashAny2EVMMessage(message, onRamp, tokenData), encoded
}

// hashAny2EVMMessage mirrors CCIP 1.6 Internal._hash, which hashes the destination report
// encoding and is distinct from the Solana v2 message ID.
func hashAny2EVMMessage(message offrampbinding.InternalAny2EVMRampMessage, onRamp, tokenData []byte) common.Hash {
	leafDomainSeparator := make([]byte, evmWordBytes)
	metadata := crypto.Keccak256(
		crypto.Keccak256([]byte("Any2EVMMessageHashV1")),
		evmPadUint64(message.Header.SourceChainSelector),
		evmPadUint64(message.Header.DestChainSelector),
		crypto.Keccak256(onRamp),
	)
	fixed := crypto.Keccak256(
		message.Header.MessageId[:], evmPad(message.Receiver.Bytes()),
		evmPadUint64(message.Header.SequenceNumber),
		evmPad(message.GasLimit.Bytes()),
		evmPadUint64(message.Header.Nonce),
	)
	return crypto.Keccak256Hash(leafDomainSeparator, metadata, fixed, crypto.Keccak256(message.Sender),
		crypto.Keccak256(message.Data), crypto.Keccak256(tokenData))
}

func (r *baseReturn) assertExecuted(receipt *types.Receipt, message offrampbinding.InternalAny2EVMRampMessage, root common.Hash) {
	r.t.Helper()
	var poolMint, executed bool
	for _, log := range receipt.Logs {
		if log.Address == r.ramp.Address() {
			if event, err := r.ramp.ParseExecutionStateChanged(*log); err == nil {
				require.Equal(r.t, ccipExecutionSuccess, event.State, "OffRamp execution failed, return data %x", event.ReturnData)
				require.Equal(r.t, message.Header.MessageId, event.MessageId)
				require.Equal(r.t, message.Header.SourceChainSelector, event.SourceChainSelector)
				require.Equal(r.t, message.Header.SequenceNumber, event.SequenceNumber)
				require.Equal(r.t, root, common.Hash(event.MessageHash))
				executed = true
			}
		}
		if log.Address == r.pool.Address() {
			if event, err := r.pool.ParseReleasedOrMinted(*log); err == nil {
				require.Equal(r.t, message.Header.SourceChainSelector, event.RemoteChainSelector)
				require.Equal(r.t, r.token, event.Token)
				require.Equal(r.t, r.ramp.Address(), event.Sender)
				require.Equal(r.t, message.Receiver, event.Recipient)
				require.Equal(r.t, message.TokenAmounts[0].Amount, event.Amount)
				poolMint = true
			}
		}
	}
	require.True(r.t, poolMint && executed, "missing events: pool=%t execution=%t", poolMint, executed)
	state, err := r.ramp.GetExecutionState(r.callOpts(), r.back.SourceSelector, r.back.Sequence)
	require.NoError(r.t, err)
	require.Equal(r.t, ccipExecutionSuccess, state)
}

// The rest of this file is shared with the Ethereum receive.

// evmBalances is the token state a bridge mint changes. BUFFER mints to the controller.
type evmBalances struct {
	receiver, controller, supply, previousSupply *big.Int
	timestamp                                    uint64
}

func readEVMBalances(token evmToken, receiver common.Address) evmBalances {
	token.t.Helper()
	previousSupply, timestamp := token.bufferState()
	return evmBalances{
		receiver: token.balance(receiver), controller: token.balance(token.controller),
		supply: token.supply(), previousSupply: previousSupply, timestamp: timestamp,
	}
}

// assertReceiveBufferEvents checks that BUFFER accrued, then recorded the bridge mint, then
// the token minted to the receiver. It returns the accrued amount.
func assertReceiveBufferEvents(t *testing.T, token evmToken, receipt *types.Receipt, receiver common.Address, amount *big.Int, before evmBalances) *big.Int {
	t.Helper()
	isMint := common.BigToHash(big.NewInt(evmTrue))
	var bufferChange, bridgeMint bool
	var accrued *big.Int
	for _, log := range receipt.Logs {
		if log.Address == token.controller && len(log.Topics) == 2 && log.Topics[0] == bufferAccruedTopic {
			require.Equal(t, token.address, common.BytesToAddress(log.Topics[1][:]))
			require.Len(t, log.Data, accruedWords*evmWordBytes)
			require.Equal(t, before.previousSupply, evmWordUint(log.Data, accruedPreviousSupplyWord))
			accrued = evmWordUint(log.Data, accruedMintAmountWord)
		}
		if log.Address == token.controller && len(log.Topics) == 3 && log.Topics[0] == bufferSupplyChangeTopic {
			require.NotNil(t, accrued, "BUFFER must accrue before recording the bridge mint")
			require.Equal(t, token.address, common.BytesToAddress(log.Topics[1][:]))
			require.Equal(t, isMint, log.Topics[2], "BUFFER records a mint")
			require.Len(t, log.Data, supplyChangeWords*evmWordBytes)
			require.Equal(t, amount, evmWordUint(log.Data, supplyChangeAmountWord))
			prior := evmWordUint(log.Data, supplyChangeOldWord)
			require.Equal(t, new(big.Int).Add(before.supply, accrued), prior)
			require.Equal(t, new(big.Int).Add(prior, amount), evmWordUint(log.Data, supplyChangeNewWord))
			bufferChange = true
		}
		if log.Address == token.address && len(log.Topics) == 3 && log.Topics[0] == erc20TransferTopic &&
			log.Topics[1] == (common.Hash{}) && common.BytesToAddress(log.Topics[2][:]) == receiver {
			require.True(t, bufferChange, "BUFFER callback must precede bridge mint")
			require.Equal(t, amount, new(big.Int).SetBytes(log.Data))
			bridgeMint = true
		}
	}
	require.True(t, bufferChange && bridgeMint, "missing events: BUFFER=%t token=%t", bufferChange, bridgeMint)
	return accrued
}

// assertEVMMint checks balances and BUFFER state after a bridge mint against its events.
func assertEVMMint(t *testing.T, token evmToken, receipt *types.Receipt, receiver common.Address, amount, accrued *big.Int, before evmBalances) {
	t.Helper()
	after := readEVMBalances(token, receiver)
	require.Equal(t, amount, new(big.Int).Sub(after.receiver, before.receiver), "receiver credit")
	require.Equal(t, accrued, new(big.Int).Sub(after.controller, before.controller), "BUFFER mint reconciles controller balance")
	require.Equal(t, new(big.Int).Add(amount, accrued), new(big.Int).Sub(after.supply, before.supply), "mint supply delta")
	require.Equal(t, after.supply, after.previousSupply, "BUFFER baseline")
	token.assertBlockTime(receipt, after.timestamp)
}

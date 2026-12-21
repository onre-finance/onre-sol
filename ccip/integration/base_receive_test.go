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
	"github.com/ethereum/go-ethereum/ethclient"
	routerbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_2_0/router"
	offramp "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/offramp"
	codec "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_0/report_codec"
	poolbinding "github.com/smartcontractkit/chainlink-ccip/chains/evm/gobindings/generated/v1_6_1/burn_mint_token_pool"
	"github.com/stretchr/testify/require"
)

func receiveOnBase(t *testing.T, rpcURL string, sent baseTransfer, back baseTransfer) {
	t.Helper()
	sourcePoolAddress := onreEVMAddress(t, sent.Pool)
	require.Len(t, back.Receiver, common.AddressLength)
	require.Len(t, back.DestToken, common.AddressLength)
	require.Len(t, back.OnRamp, 32)
	require.Len(t, back.Sender, 32)
	require.Len(t, back.Pool, 32)
	require.Len(t, back.MessageID, common.HashLength)
	require.Equal(t, sent.DestSelector, back.SourceSelector)
	require.Equal(t, sent.SourceSelector, back.DestSelector)
	require.Equal(t, sent.DestToken, back.Token)
	require.Equal(t, onreEVMAddress(t, sent.Token), back.DestToken)
	require.Equal(t, onreEVMAddress(t, sent.Sender), back.Receiver)
	require.Positive(t, back.Amount)
	require.Equal(t, sent.Amount, back.Amount, "return amount")

	fork := baseLogin(t, rpcURL)
	ctx := fork.ctx
	client := fork.eth

	token := common.BytesToAddress(back.DestToken)
	receiver := common.BytesToAddress(back.Receiver)
	poolAddress := common.BytesToAddress(sourcePoolAddress)
	pool, err := poolbinding.NewBurnMintTokenPool(poolAddress, client)
	require.NoError(t, err)
	call := &bind.CallOpts{Context: ctx}
	remotePools, err := pool.GetRemotePools(call, back.SourceSelector)
	require.NoError(t, err)
	require.Contains(t, remotePools, back.Pool)
	routerAddress, err := pool.GetRouter(call)
	require.NoError(t, err)
	router, err := routerbinding.NewRouter(routerAddress, client)
	require.NoError(t, err)
	ramps, err := router.GetOffRamps(call)
	require.NoError(t, err)
	var forkRamp common.Address
	for _, entry := range ramps {
		if entry.SourceChainSelector == back.SourceSelector {
			forkRamp = entry.OffRamp
		}
	}
	require.NotEqual(t, common.Address{}, forkRamp, "fork must have a Solana OffRamp")
	deployed, err := offramp.NewOffRamp(forkRamp, client)
	require.NoError(t, err)
	staticConfig, err := deployed.GetStaticConfig(call)
	require.NoError(t, err)
	require.Equal(t, back.DestSelector, staticConfig.ChainSelector)
	dynamicConfig, err := deployed.GetDynamicConfig(call)
	require.NoError(t, err)

	// A fresh standard OffRamp preserves the deployed OffRamp's lane state and oracle configuration.
	chainID, err := client.ChainID(ctx)
	require.NoError(t, err)
	oracleKey, err := crypto.GenerateKey()
	require.NoError(t, err)
	oracle, err := bind.NewKeyedTransactorWithChainID(oracleKey, chainID)
	require.NoError(t, err)
	oracle.Context = ctx
	require.NoError(t, fork.rpc.CallContext(ctx, nil, "anvil_setBalance", oracle.From, "0x56bc75e2d63100000"))
	rampAddress, tx, ramp, err := offramp.DeployOffRamp(oracle, client, staticConfig, dynamicConfig, []offramp.OffRampSourceChainConfigArgs{{
		Router: routerAddress, SourceChainSelector: back.SourceSelector, IsEnabled: true,
		IsRMNVerificationDisabled: true, OnRamp: back.OnRamp,
	}})
	baseReceiveReceipt(t, client, tx, err)
	lane, err := ramp.GetSourceChainConfig(call, back.SourceSelector)
	require.NoError(t, err)
	require.Equal(t, back.Sequence, lane.MinSeqNr, "the fresh fixture must relay the first message")
	owner, err := router.Owner(call)
	require.NoError(t, err)
	fork.impersonate(owner)
	registration := basePack(t, routerbinding.RouterMetaData, "applyRampUpdates",
		[]routerbinding.RouterOnRamp{}, []routerbinding.RouterOffRamp{}, []routerbinding.RouterOffRamp{{
			SourceChainSelector: back.SourceSelector, OffRamp: rampAddress,
		}})
	fork.tx(owner, &routerAddress, registration, nil)
	require.NoError(t, fork.rpc.CallContext(ctx, nil, "anvil_stopImpersonatingAccount", owner))
	registered, err := router.IsOffRamp(call, back.SourceSelector, rampAddress)
	require.NoError(t, err)
	require.True(t, registered)

	amount := new(big.Int).SetUint64(back.Amount)
	message := offramp.InternalAny2EVMRampMessage{
		Header: offramp.InternalRampMessageHeader{
			MessageId: common.BytesToHash(back.MessageID), SourceChainSelector: back.SourceSelector,
			DestChainSelector: back.DestSelector, SequenceNumber: back.Sequence,
		},
		Sender: back.Sender, Receiver: receiver, GasLimit: new(big.Int),
		TokenAmounts: []offramp.InternalAny2EVMTokenTransfer{{
			SourcePoolAddress: back.Pool, DestTokenAddress: token, ExtraData: back.ExtraData,
			DestGasAmount: 1_000_000, Amount: amount,
		}},
	}
	root, executionReport := encodeBaseReceiveReport(t, message, back.OnRamp)
	commitHash, executeContext := configureBaseReceiveOCR(t, client, oracle, ramp, root, back)
	controller := common.BytesToAddress(fork.call(token, baseCalldata("bufferController()")))
	require.NotEqual(t, common.Address{}, controller)
	require.NotEqual(t, receiver, controller)
	before := readBaseReceiveBalances(fork, token, controller, receiver)
	require.Equal(t, before.supply, before.previousSupply, "BUFFER baseline after source burn")
	// OffRamp records an inner failure without reverting the outer transaction. Supply the committed token gas budget.
	oracle.GasLimit = 2_000_000
	tx, err = ramp.Execute(oracle, executeContext, executionReport)
	receipt := baseReceiveReceipt(t, client, tx, err)
	eventBufferMint := assertBaseReceiveEvents(t, ramp, pool, receipt, message, root, controller, before)
	state, err := ramp.GetExecutionState(call, back.SourceSelector, back.Sequence)
	require.NoError(t, err)
	require.Equal(t, uint8(2), state)
	after := readBaseReceiveBalances(fork, token, controller, receiver)
	require.Equal(t, amount, new(big.Int).Sub(after.receiver, before.receiver), "receiver credit")
	bufferMint := new(big.Int).Sub(after.controller, before.controller)
	require.Equal(t, eventBufferMint, bufferMint, "BUFFER mint reconciles controller balance")
	require.Equal(t, new(big.Int).Add(amount, bufferMint), new(big.Int).Sub(after.supply, before.supply), "mint supply delta")
	require.Equal(t, after.supply, after.previousSupply, "BUFFER baseline")
	block, err := client.HeaderByNumber(ctx, receipt.BlockNumber)
	require.NoError(t, err)
	require.Equal(t, block.Time, after.timestamp, "BUFFER accrual timestamp")
	t.Logf("Base return OffRamp=%s commit=%s execute=%s gas=%d amount=%s bufferMint=%s", rampAddress, commitHash, receipt.TxHash, receipt.GasUsed, amount, bufferMint)
}

func configureBaseReceiveOCR(t *testing.T, client *ethclient.Client, oracle *bind.TransactOpts, ramp *offramp.OffRamp, root common.Hash, back baseTransfer) (common.Hash, [2][32]byte) {
	t.Helper()
	commitDigest := crypto.Keccak256Hash([]byte("OnRe local OCR commit"), ramp.Address().Bytes())
	executeDigest := crypto.Keccak256Hash([]byte("OnRe local OCR execute"), ramp.Address().Bytes())
	var signerKeys [4]*ecdsa.PrivateKey
	signers := make([]common.Address, len(signerKeys))
	for i := range signerKeys {
		key, err := crypto.GenerateKey()
		require.NoError(t, err)
		signerKeys[i] = key
		signers[i] = crypto.PubkeyToAddress(key.PublicKey)
	}
	tx, err := ramp.SetOCR3Configs(oracle, []offramp.MultiOCR3BaseOCRConfigArgs{
		{ConfigDigest: commitDigest, OcrPluginType: 0, F: 1, IsSignatureVerificationEnabled: true, Signers: signers, Transmitters: []common.Address{oracle.From}},
		{ConfigDigest: executeDigest, OcrPluginType: 1, F: 1, Transmitters: []common.Address{oracle.From}},
	})
	baseReceiveReceipt(t, client, tx, err)

	reportCodec, err := codec.ReportCodecMetaData.GetAbi()
	require.NoError(t, err)
	commitReport, err := reportCodec.Methods["decodeCommitReport"].Outputs.Pack(codec.OffRampCommitReport{
		UnblessedMerkleRoots: []codec.InternalMerkleRoot{{
			SourceChainSelector: back.SourceSelector, OnRampAddress: back.OnRamp,
			MinSeqNr: back.Sequence, MaxSeqNr: back.Sequence, MerkleRoot: root,
		}},
	})
	require.NoError(t, err)
	sequence := common.BigToHash(big.NewInt(1))
	commitContext := [2][32]byte{commitDigest, sequence}
	signingHash := crypto.Keccak256(crypto.Keccak256(commitReport), commitDigest[:], sequence[:])
	rs, ss := make([][32]byte, 2), make([][32]byte, 2)
	var rawVs [32]byte
	for i := range rs {
		signature, err := crypto.Sign(signingHash, signerKeys[i])
		require.NoError(t, err)
		copy(rs[i][:], signature[:32])
		copy(ss[i][:], signature[32:64])
		rawVs[i] = signature[64]
	}
	tx, err = ramp.Commit(oracle, commitContext, commitReport, rs, ss, rawVs)
	receipt := baseReceiveReceipt(t, client, tx, err)
	committedAt, err := ramp.GetMerkleRoot(&bind.CallOpts{Context: t.Context()}, back.SourceSelector, root)
	require.NoError(t, err)
	require.Positive(t, committedAt.Sign())
	var committed bool
	for _, log := range receipt.Logs {
		if log.Address != ramp.Address() {
			continue
		}
		if event, err := ramp.ParseCommitReportAccepted(*log); err == nil {
			require.Len(t, event.UnblessedMerkleRoots, 1)
			require.Equal(t, root, common.Hash(event.UnblessedMerkleRoots[0].MerkleRoot))
			committed = true
		}
	}
	require.True(t, committed, "missing OffRamp commitment event")
	return receipt.TxHash, [2][32]byte{executeDigest, sequence}
}

func encodeBaseReceiveReport(t *testing.T, message offramp.InternalAny2EVMRampMessage, onRamp []byte) (common.Hash, []byte) {
	t.Helper()
	reportCodec, err := codec.ReportCodecMetaData.GetAbi()
	require.NoError(t, err)
	executeArguments := reportCodec.Methods["decodeExecuteReport"].Outputs
	report := offramp.InternalExecutionReport{
		SourceChainSelector: message.Header.SourceChainSelector,
		Messages:            []offramp.InternalAny2EVMRampMessage{message},
		OffchainTokenData:   [][][]byte{make([][]byte, len(message.TokenAmounts))}, ProofFlagBits: new(big.Int),
	}
	encoded, err := executeArguments.Pack([]offramp.InternalExecutionReport{report})
	require.NoError(t, err)
	messageABI := executeArguments[0].Type.Elem.TupleElems[1].Elem
	tokensABI := abi.Arguments{{Type: *messageABI.TupleElems[5]}}
	tokenData, err := tokensABI.Pack(message.TokenAmounts)
	require.NoError(t, err)
	// CCIP 1.6 Internal._hash uses the destination report encoding, distinct from the Solana v2 message ID.
	metadata := crypto.Keccak256(
		crypto.Keccak256([]byte("Any2EVMMessageHashV1")),
		common.LeftPadBytes(new(big.Int).SetUint64(message.Header.SourceChainSelector).Bytes(), 32),
		common.LeftPadBytes(new(big.Int).SetUint64(message.Header.DestChainSelector).Bytes(), 32),
		crypto.Keccak256(onRamp),
	)
	fixed := crypto.Keccak256(
		message.Header.MessageId[:], common.LeftPadBytes(message.Receiver.Bytes(), 32),
		common.LeftPadBytes(new(big.Int).SetUint64(message.Header.SequenceNumber).Bytes(), 32),
		common.LeftPadBytes(message.GasLimit.Bytes(), 32),
		common.LeftPadBytes(new(big.Int).SetUint64(message.Header.Nonce).Bytes(), 32),
	)
	return crypto.Keccak256Hash(make([]byte, 32), metadata, fixed, crypto.Keccak256(message.Sender),
		crypto.Keccak256(message.Data), crypto.Keccak256(tokenData)), encoded
}

func baseReceiveReceipt(t *testing.T, client *ethclient.Client, tx *types.Transaction, err error) *types.Receipt {
	t.Helper()
	require.NoError(t, err)
	receipt, err := bind.WaitMined(t.Context(), client, tx)
	require.NoError(t, err)
	require.Equal(t, uint64(types.ReceiptStatusSuccessful), receipt.Status, "transaction %s", tx.Hash())
	return receipt
}

type baseReceiveBalances struct {
	receiver, controller, supply, previousSupply *big.Int
	timestamp                                    uint64
}

func readBaseReceiveBalances(fork *baseFork, token, controller, receiver common.Address) baseReceiveBalances {
	previousSupply, timestamp := fork.buffer(token, controller)
	return baseReceiveBalances{
		receiver: fork.balance(token, receiver), controller: fork.balance(token, controller),
		supply: fork.supply(token), previousSupply: previousSupply, timestamp: timestamp,
	}
}

func assertBaseReceiveEvents(t *testing.T, ramp *offramp.OffRamp, pool *poolbinding.BurnMintTokenPool, receipt *types.Receipt, message offramp.InternalAny2EVMRampMessage, root common.Hash, controller common.Address, before baseReceiveBalances) *big.Int {
	t.Helper()
	token := message.TokenAmounts[0].DestTokenAddress
	amount := message.TokenAmounts[0].Amount
	var poolMint, executed bool
	for _, log := range receipt.Logs {
		if log.Address == ramp.Address() {
			if event, err := ramp.ParseExecutionStateChanged(*log); err == nil {
				require.Equal(t, uint8(2), event.State, "OffRamp execution failed, return data %x", event.ReturnData)
				require.Equal(t, message.Header.MessageId, event.MessageId)
				require.Equal(t, message.Header.SourceChainSelector, event.SourceChainSelector)
				require.Equal(t, message.Header.SequenceNumber, event.SequenceNumber)
				require.Equal(t, root, common.Hash(event.MessageHash))
				executed = true
			}
		}
		if log.Address == pool.Address() {
			if event, err := pool.ParseReleasedOrMinted(*log); err == nil {
				require.Equal(t, message.Header.SourceChainSelector, event.RemoteChainSelector)
				require.Equal(t, token, event.Token)
				require.Equal(t, ramp.Address(), event.Sender)
				require.Equal(t, message.Receiver, event.Recipient)
				require.Equal(t, amount, event.Amount)
				poolMint = true
			}
		}
	}
	require.True(t, poolMint && executed, "missing events: pool=%t execution=%t", poolMint, executed)
	return assertReceiveBufferEvents(t, receipt, token, controller, message.Receiver, amount, before)
}

func assertReceiveBufferEvents(t *testing.T, receipt *types.Receipt, token, controller, receiver common.Address, amount *big.Int, before baseReceiveBalances) *big.Int {
	t.Helper()
	changeTopic := crypto.Keccak256Hash([]byte("BufferSupplyChangeRecorded(address,bool,uint256,uint256,uint256)"))
	transferTopic := crypto.Keccak256Hash([]byte("Transfer(address,address,uint256)"))
	var bufferChange, bridgeMint bool
	var accrued *big.Int
	for _, log := range receipt.Logs {
		if log.Address == controller && len(log.Topics) == 2 && log.Topics[0] == baseAccrualTopic {
			require.Equal(t, token, common.BytesToAddress(log.Topics[1][:]))
			require.Len(t, log.Data, 12*32)
			require.Equal(t, before.previousSupply, new(big.Int).SetBytes(log.Data[6*32:7*32]))
			accrued = new(big.Int).SetBytes(log.Data[2*32 : 3*32])
		}
		if log.Address == controller && len(log.Topics) == 3 && log.Topics[0] == changeTopic {
			require.NotNil(t, accrued, "BUFFER must accrue before recording the bridge mint")
			require.Equal(t, token, common.BytesToAddress(log.Topics[1][:]))
			require.Equal(t, common.BigToHash(big.NewInt(1)), log.Topics[2], "BUFFER records a mint")
			require.Len(t, log.Data, 96)
			require.Equal(t, amount, new(big.Int).SetBytes(log.Data[:32]))
			prior := new(big.Int).SetBytes(log.Data[32:64])
			require.Equal(t, new(big.Int).Add(before.supply, accrued), prior)
			require.Equal(t, new(big.Int).Add(prior, amount), new(big.Int).SetBytes(log.Data[64:96]))
			bufferChange = true
		}
		if log.Address == token && len(log.Topics) == 3 && log.Topics[0] == transferTopic &&
			log.Topics[1] == (common.Hash{}) && common.BytesToAddress(log.Topics[2][:]) == receiver {
			require.True(t, bufferChange, "BUFFER callback must precede bridge mint")
			require.Equal(t, amount, new(big.Int).SetBytes(log.Data))
			bridgeMint = true
		}
	}
	require.True(t, bufferChange && bridgeMint, "missing events: BUFFER=%t token=%t", bufferChange, bridgeMint)
	return accrued
}

package contracts

import (
	"math/big"

	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/stretchr/testify/require"
)

// This file reads ONyc and its BUFFER on the Ethereum fork, and checks what a bridge burn and a
// bridge mint do to them.

func (f *ethereumFork) balance(account common.Address) *big.Int {
	f.t.Helper()
	return f.callUint(ethONyc, "balanceOf(address)", account.Bytes())
}

func (f *ethereumFork) supply() *big.Int {
	f.t.Helper()
	return f.callUint(ethONyc, "totalSupply()")
}

// Words of the BufferState returned by getBufferState (onre-evm src/types/OnReTypes.sol).
const (
	bufferStatePreviousSupplyWord = 3
	bufferStateTimestampWord      = 5
	bufferStateExistsWord         = 10
	bufferStateWords              = 11
)

func (f *ethereumFork) bufferState() (previousSupply *big.Int, lastAccrual uint64) {
	f.t.Helper()
	state := f.call(ethController, "getBufferState(address)", ethONyc.Bytes())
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

// ethereumBurnLogs are the logs of a bridge burn, plus the total BUFFER minted to the controller.
type ethereumBurnLogs struct {
	accrual, supplyChange, burn *types.Log
	bufferMinted                *big.Int
}

func (f *ethereumFork) findBurnLogs(pool common.Address, receipt *types.Receipt) ethereumBurnLogs {
	t := f.t
	t.Helper()
	zero := common.Hash{} // The null address of a mint or burn, and isMint=false.
	tokenTopic, controllerTopic, poolTopic := common.BytesToHash(ethONyc.Bytes()), common.BytesToHash(ethController.Bytes()), common.BytesToHash(pool.Bytes())
	found := ethereumBurnLogs{bufferMinted: new(big.Int)}
	for _, log := range receipt.Logs {
		if log.Address == ethController && len(log.Topics) == 2 && log.Topics[0] == bufferAccruedTopic && log.Topics[1] == tokenTopic {
			require.Nil(t, found.accrual, "one BUFFER accrual")
			found.accrual = log
		}
		if len(log.Topics) != 3 {
			continue
		}
		if log.Address == ethController && log.Topics[0] == bufferSupplyChangeTopic && log.Topics[1] == tokenTopic && log.Topics[2] == zero {
			require.Nil(t, found.supplyChange, "one BUFFER supply change")
			found.supplyChange = log
		}
		if log.Address == ethONyc && log.Topics[0] == erc20TransferTopic {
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

// assertBurn checks that BUFFER accrued on the supply before the burn and then recorded
// the burn. It returns the amount BUFFER minted.
func (f *ethereumFork) assertBurn(pool common.Address, receipt *types.Receipt, amount, supplyBefore *big.Int, timestampBefore uint64) *big.Int {
	t := f.t
	t.Helper()
	logs := f.findBurnLogs(pool, receipt)
	accrual, supplyChange, bufferMinted := logs.accrual.Data, logs.supplyChange.Data, logs.bufferMinted
	require.Less(t, logs.accrual.Index, logs.supplyChange.Index, "BUFFER accrues before recording the bridge burn")
	require.Len(t, accrual, accruedWords*evmWordBytes)
	require.Equal(t, supplyBefore, evmWordUint(accrual, accruedPreviousSupplyWord), "pre-burn BUFFER baseline")
	require.Zero(t, evmWordUint(accrual, accruedMintAmountWord).Cmp(bufferMinted), "BUFFER mint reconciles token transfers")
	require.Less(t, logs.supplyChange.Index, logs.burn.Index, "BUFFER updates before token burn")
	require.Len(t, supplyChange, supplyChangeWords*evmWordBytes)
	require.Equal(t, evmPad(amount.Bytes()), evmWord(supplyChange, supplyChangeAmountWord))
	require.Equal(t, evmPad(amount.Bytes()), logs.burn.Data, "pool burned exact amount")
	require.Zero(t, f.balance(pool).Sign(), "burn did not leave tokens in the pool")

	supplyAfter := f.supply()
	settledSupply := new(big.Int).Add(supplyBefore, bufferMinted)
	require.Zero(t, evmWordUint(supplyChange, supplyChangeOldWord).Cmp(settledSupply), "BUFFER baseline after settlement and before burn")
	expected := new(big.Int).Sub(settledSupply, amount)
	require.Zero(t, supplyAfter.Cmp(expected), "EVM supply including BUFFER mint")
	previousSupply, timestamp := f.bufferState()
	require.Zero(t, previousSupply.Cmp(supplyAfter), "EVM BUFFER supply baseline")
	require.Zero(t, evmWordUint(supplyChange, supplyChangeNewWord).Cmp(previousSupply), "EVM BUFFER event supply baseline")

	require.GreaterOrEqual(t, timestamp, timestampBefore, "EVM BUFFER timestamp")
	f.assertBlockTime(receipt, timestamp)
	require.Equal(t, timestamp-timestampBefore, evmWordUint(accrual, accruedSecondsWord).Uint64(), "BUFFER accrual interval")
	t.Logf("EVM burn amount=%s bufferMint=%s supply=%s to %s", amount, bufferMinted, supplyBefore, supplyAfter)
	return bufferMinted
}

// assertBlockTime checks that BUFFER last accrued in the receipt's block.
func (f *ethereumFork) assertBlockTime(receipt *types.Receipt, bufferTimestamp uint64) {
	f.t.Helper()
	block, err := f.eth.HeaderByNumber(f.ctx, receipt.BlockNumber)
	require.NoError(f.t, err)
	require.Equal(f.t, block.Time, bufferTimestamp, "BUFFER accrual timestamp")
}

// ethereumBalances is the token state a bridge mint changes. BUFFER mints to the controller.
type ethereumBalances struct {
	receiver, controller, supply, previousSupply *big.Int
	timestamp                                    uint64
}

func (f *ethereumFork) readBalances(receiver common.Address) ethereumBalances {
	f.t.Helper()
	previousSupply, timestamp := f.bufferState()
	return ethereumBalances{
		receiver: f.balance(receiver), controller: f.balance(ethController),
		supply: f.supply(), previousSupply: previousSupply, timestamp: timestamp,
	}
}

// assertMintEvents checks that BUFFER accrued, then recorded the bridge mint, then
// the token minted to the receiver. It returns the accrued amount.
func (f *ethereumFork) assertMintEvents(receipt *types.Receipt, receiver common.Address, amount *big.Int, before ethereumBalances) *big.Int {
	t := f.t
	t.Helper()
	isMint := common.BigToHash(big.NewInt(evmTrue))
	var bufferChange, bridgeMint bool
	var accrued *big.Int
	for _, log := range receipt.Logs {
		if log.Address == ethController && len(log.Topics) == 2 && log.Topics[0] == bufferAccruedTopic {
			require.Equal(t, ethONyc, common.BytesToAddress(log.Topics[1][:]))
			require.Len(t, log.Data, accruedWords*evmWordBytes)
			require.Equal(t, before.previousSupply, evmWordUint(log.Data, accruedPreviousSupplyWord))
			accrued = evmWordUint(log.Data, accruedMintAmountWord)
		}
		if log.Address == ethController && len(log.Topics) == 3 && log.Topics[0] == bufferSupplyChangeTopic {
			require.NotNil(t, accrued, "BUFFER must accrue before recording the bridge mint")
			require.Equal(t, ethONyc, common.BytesToAddress(log.Topics[1][:]))
			require.Equal(t, isMint, log.Topics[2], "BUFFER records a mint")
			require.Len(t, log.Data, supplyChangeWords*evmWordBytes)
			require.Equal(t, amount, evmWordUint(log.Data, supplyChangeAmountWord))
			prior := evmWordUint(log.Data, supplyChangeOldWord)
			require.Equal(t, new(big.Int).Add(before.supply, accrued), prior)
			require.Equal(t, new(big.Int).Add(prior, amount), evmWordUint(log.Data, supplyChangeNewWord))
			bufferChange = true
		}
		if log.Address == ethONyc && len(log.Topics) == 3 && log.Topics[0] == erc20TransferTopic &&
			log.Topics[1] == (common.Hash{}) && common.BytesToAddress(log.Topics[2][:]) == receiver {
			require.True(t, bufferChange, "BUFFER callback must precede bridge mint")
			require.Equal(t, amount, new(big.Int).SetBytes(log.Data))
			bridgeMint = true
		}
	}
	require.True(t, bufferChange && bridgeMint, "missing events: BUFFER=%t token=%t", bufferChange, bridgeMint)
	return accrued
}

// assertMint checks balances and BUFFER state after a bridge mint against its events.
func (f *ethereumFork) assertMint(receipt *types.Receipt, receiver common.Address, amount, accrued *big.Int, before ethereumBalances) {
	t := f.t
	t.Helper()
	after := f.readBalances(receiver)
	require.Equal(t, amount, new(big.Int).Sub(after.receiver, before.receiver), "receiver credit")
	require.Equal(t, accrued, new(big.Int).Sub(after.controller, before.controller), "BUFFER mint reconciles controller balance")
	require.Equal(t, new(big.Int).Add(amount, accrued), new(big.Int).Sub(after.supply, before.supply), "mint supply delta")
	require.Equal(t, after.supply, after.previousSupply, "BUFFER baseline")
	f.assertBlockTime(receipt, after.timestamp)
}

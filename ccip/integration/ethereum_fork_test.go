package contracts

import (
	"bufio"
	"cmp"
	"context"
	"crypto/ecdsa"
	"io"
	"math/big"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/ethereum/go-ethereum"
	"github.com/ethereum/go-ethereum/accounts/abi/bind"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/common/hexutil"
	"github.com/ethereum/go-ethereum/core/types"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/ethereum/go-ethereum/ethclient"
	"github.com/ethereum/go-ethereum/rpc"
	"github.com/stretchr/testify/require"
)

const (
	ethereumChainID = 1

	// CCIP_ETHEREUM_RPC_URL and CCIP_ETHEREUM_FORK_BLOCK override these.
	ethereumDefaultRPC   = "https://ethereum-rpc.publicnode.com"
	ethereumDefaultBlock = "26679399"

	// CCIP chain selectors of the Ethereum to Solana mainnet lane. ethereum.patch gives the
	// local Solana programs the same selectors.
	ethereumSelector uint64 = 5_009_297_550_715_157_269
	solanaSelector   uint64 = 124_615_329_519_749_607
)

// Contracts and accounts on Ethereum mainnet.
var (
	ethONyc           = common.HexToAddress("0xaD6cbfC79DA040713BFFB939f16927c15BAdc837")
	ethController     = common.HexToAddress("0xf199FC4f70a020745c41aa452A0dc43DB9a2ca2D") // OnRe Diamond, which keeps ONyc's BUFFER.
	ethAdmin          = common.HexToAddress("0xbD590530dC8AD7427a526Bd071e4f3B6047B605E") // Default admin and CCIP admin of ONyc.
	ethRouter         = common.HexToAddress("0x80226fc0Ee2b096224EeAc085Bb9a8cba1146f7D")
	ethOnRamp         = common.HexToAddress("0xc3423F3FB30857D9C14717b119884b1B63d250b7") // The Router's CCIP 2.0 ramps for Solana. ethereum.patch
	ethOffRamp        = common.HexToAddress("0x408428bca0e24A25ac8baAc1b70f64AF257717c3") // configures the local Solana lane with both.
	ethRegistryModule = common.HexToAddress("0x4855174E9479E211337832E109E7721d43A4CA64") // RegistryModuleOwnerCustom
	ethWrappedNative  = common.HexToAddress("0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2")
)

const (
	anvilHost         = "127.0.0.1"
	anvilStartTimeout = 45 * time.Second
	// Covers one connection to the fork, including its reads from the upstream RPC. The first
	// one stays open while Solana connects its pool.
	ethereumForkTimeout = 5 * time.Minute

	// Leads 4-byte function selectors and CCIP extra-args tags.
	evmSelectorBytes = 4
	// The ABI pads a 20-byte address with zeros on the left to a 32-byte word.
	evmWordBytes      = 32
	evmAddressPadding = evmWordBytes - common.AddressLength
	// bool true as an ABI word.
	evmTrue = int64(1)
	// 100 ETH in wei, enough for every impersonated or generated account.
	evmFundedBalance = "0x56bc75e2d63100000"
	// BUFFER accrues per second. Moving the next block this many seconds ahead gives a
	// nonzero accrual however fast the fork RPC answers.
	evmAccrualSeconds = 60
)

// startEthereumFork runs Anvil until the test ends and returns its RPC URL.
func startEthereumFork(t *testing.T) string {
	t.Helper()
	rpcURL, block := ethereumForkSource(t)
	listening, exited := launchAnvil(t, rpcURL, block)

	ctx, cancel := context.WithTimeout(t.Context(), anvilStartTimeout)
	defer cancel()
	var address string
	select {
	case address = <-listening:
	case <-exited:
		t.Fatal("Anvil exited before its Ethereum fork was ready")
	case <-ctx.Done():
		t.Fatal("timed out starting the Anvil Ethereum fork")
	}
	host, port, err := net.SplitHostPort(address)
	portNumber, portErr := strconv.ParseUint(port, 10, 16)
	if err != nil || host != anvilHost || portErr != nil || portNumber == 0 {
		t.Fatal("Anvil did not bind to a valid loopback address")
	}

	localURL := "http://" + net.JoinHostPort(host, port)
	checkAnvilFork(t, ctx, localURL, block)
	checkEthereumContracts(t, localURL)
	t.Logf("Anvil Ethereum fork ready at block %d", block)
	return localURL
}

func ethereumForkSource(t *testing.T) (rpcURL string, block uint64) {
	t.Helper()
	rpcURL = cmp.Or(os.Getenv("CCIP_ETHEREUM_RPC_URL"), ethereumDefaultRPC)
	block, err := strconv.ParseUint(cmp.Or(os.Getenv("CCIP_ETHEREUM_FORK_BLOCK"), ethereumDefaultBlock), 10, 64)
	if err != nil || block == 0 {
		t.Fatal("CCIP_ETHEREUM_FORK_BLOCK must be a positive Ethereum block number")
	}
	return rpcURL, block
}

// launchAnvil reports the address Anvil binds once its fork is initialized, and its exit.
func launchAnvil(t *testing.T, rpcURL string, block uint64) (<-chan string, <-chan struct{}) {
	t.Helper()
	cmd := exec.CommandContext(t.Context(), "anvil", "--host", anvilHost, "--port", "0",
		"--fork-url", rpcURL, "--fork-block-number", strconv.FormatUint(block, 10), "--fork-state-by-number",
		"--no-fork-node-info", "--no-storage-caching")
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatalf("start Anvil: %v", err)
	}

	// Anvil's other output may contain RPC credentials, so only the address leaves this scan.
	listening := make(chan string, 1)
	exited := make(chan struct{})
	go func() {
		defer close(exited)
		scanner := bufio.NewScanner(stdout)
		for scanner.Scan() {
			if address, ok := strings.CutPrefix(scanner.Text(), "Listening on "); ok {
				listening <- address
				break
			}
		}
		_, _ = io.Copy(io.Discard, stdout)
		_ = cmd.Wait()
	}()
	t.Cleanup(func() {
		_ = cmd.Process.Kill()
		<-exited
	})
	return listening, exited
}

func checkAnvilFork(t *testing.T, ctx context.Context, localURL string, block uint64) {
	t.Helper()
	client, err := ethclient.DialContext(ctx, localURL)
	if err != nil {
		t.Fatal("connect to the local Anvil fork")
	}
	defer client.Close()

	chainID, err := client.ChainID(ctx)
	if err != nil || chainID.Uint64() != ethereumChainID {
		t.Fatalf("local Anvil fork failed to report the Ethereum chain ID %d", ethereumChainID)
	}
	height, err := client.BlockNumber(ctx)
	if err != nil || height != block {
		t.Fatalf("local Anvil fork did not start at block %d", block)
	}
}

// checkEthereumContracts fails early when the forked block lacks the expected deployments.
func checkEthereumContracts(t *testing.T, localURL string) {
	t.Helper()
	ctx, cancel := context.WithTimeout(t.Context(), anvilStartTimeout)
	defer cancel()
	client, err := ethclient.DialContext(ctx, localURL)
	if err != nil {
		t.Fatal("connect to the local Anvil fork")
	}
	defer client.Close()

	code, err := client.CodeAt(ctx, ethController, nil)
	if err != nil || len(code) == 0 {
		t.Fatal("OnRe BUFFER controller code unavailable on the local fork")
	}
	for _, read := range []struct {
		contract  common.Address
		signature string
		want      common.Address
	}{
		// ONyc has no controller at the pinned block. The test sets it on the fork.
		{ethONyc, "bufferController()", common.Address{}},
		{ethRouter, "getWrappedNative()", ethWrappedNative},
	} {
		result, err := client.CallContract(ctx, ethereum.CallMsg{To: &read.contract, Data: evmCalldata(read.signature)}, nil)
		if err != nil || len(result) != evmWordBytes || common.BytesToAddress(result) != read.want {
			t.Fatalf("unexpected %s result from %s on the local fork", read.signature, read.contract)
		}
	}
}

// ethereumFork is a client of the local Anvil fork.
type ethereumFork struct {
	t   *testing.T
	ctx context.Context
	rpc *rpc.Client
	eth *ethclient.Client
}

// connectEthereumFork refuses anything but a loopback Anvil, since the test impersonates accounts.
func connectEthereumFork(t *testing.T, rpcURL string) *ethereumFork {
	t.Helper()
	endpoint, err := url.Parse(rpcURL)
	require.NoError(t, err)
	require.Equal(t, "http", endpoint.Scheme)
	require.Nil(t, endpoint.User)
	require.True(t, net.ParseIP(endpoint.Hostname()).IsLoopback(), "EVM fork RPC must be on loopback")
	ctx, cancel := context.WithTimeout(t.Context(), ethereumForkTimeout)
	t.Cleanup(cancel)
	client, err := rpc.DialOptions(ctx, rpcURL, rpc.WithHTTPClient(&http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}))
	require.NoError(t, err)
	t.Cleanup(client.Close)
	fork := &ethereumFork{t: t, ctx: ctx, rpc: client, eth: ethclient.NewClient(client)}
	var version string
	require.NoError(t, client.CallContext(ctx, &version, "web3_clientVersion"))
	require.Contains(t, version, "anvil")
	chainID, err := fork.eth.ChainID(ctx)
	require.NoError(t, err)
	require.Equal(t, big.NewInt(ethereumChainID), chainID)
	return fork
}

func (f *ethereumFork) callOpts() *bind.CallOpts { return &bind.CallOpts{Context: f.ctx} }

func (f *ethereumFork) fund(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_setBalance", account, evmFundedBalance))
}

func (f *ethereumFork) impersonate(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_impersonateAccount", account))
	f.fund(account)
}

func (f *ethereumFork) stopImpersonating(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_stopImpersonatingAccount", account))
}

// newOracle returns a funded account that stands in for the CCIP DON, with its key.
func (f *ethereumFork) newOracle() (*bind.TransactOpts, *ecdsa.PrivateKey) {
	f.t.Helper()
	key, err := crypto.GenerateKey()
	require.NoError(f.t, err)
	chainID, err := f.eth.ChainID(f.ctx)
	require.NoError(f.t, err)
	oracle, err := bind.NewKeyedTransactorWithChainID(key, chainID)
	require.NoError(f.t, err)
	oracle.Context = f.ctx
	f.fund(oracle.From)
	return oracle, key
}

// advanceNextBlock timestamps the next block evmAccrualSeconds after the current head.
func (f *ethereumFork) advanceNextBlock() {
	f.t.Helper()
	head, err := f.eth.HeaderByNumber(f.ctx, nil)
	require.NoError(f.t, err)
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "evm_setNextBlockTimestamp", head.Time+evmAccrualSeconds))
}

// tx sends from an impersonated account. A nil recipient deploys data as a contract.
func (f *ethereumFork) tx(from common.Address, to *common.Address, data []byte, value *big.Int) *types.Receipt {
	f.t.Helper()
	gas, err := f.eth.EstimateGas(f.ctx, ethereum.CallMsg{From: from, To: to, Data: data, Value: value})
	require.NoError(f.t, err, "estimate EVM transaction from %s to %v (calldata %.8x)", from, to, data)
	gas += gas / 4 // State can change between the estimate and the send.
	args := map[string]any{"from": from, "data": hexutil.Bytes(data), "gas": hexutil.Uint64(gas)}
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

// mined waits for a transaction that a contract binding signed and sent.
func (f *ethereumFork) mined(tx *types.Transaction, err error) *types.Receipt {
	f.t.Helper()
	require.NoError(f.t, err)
	receipt, err := bind.WaitMined(f.t.Context(), f.eth, tx)
	require.NoError(f.t, err)
	require.Equal(f.t, uint64(types.ReceiptStatusSuccessful), receipt.Status, "transaction %s", tx.Hash())
	return receipt
}

func (f *ethereumFork) call(to common.Address, signature string, args ...[]byte) []byte {
	f.t.Helper()
	data := evmCalldata(signature, args...)
	out, err := f.eth.CallContract(f.ctx, ethereum.CallMsg{To: &to, Data: data}, nil)
	require.NoError(f.t, err, "EVM call to %s (calldata %.8x)", to, data)
	return out
}

func (f *ethereumFork) callUint(to common.Address, signature string, args ...[]byte) *big.Int {
	f.t.Helper()
	return new(big.Int).SetBytes(f.call(to, signature, args...))
}

func (f *ethereumFork) callAddress(to common.Address, signature string, args ...[]byte) common.Address {
	f.t.Helper()
	return common.BytesToAddress(f.call(to, signature, args...))
}

// evmCalldata encodes a call whose arguments all fit in one ABI word each.
func evmCalldata(signature string, args ...[]byte) []byte {
	data := crypto.Keccak256([]byte(signature))[:evmSelectorBytes:evmSelectorBytes]
	for _, arg := range args {
		data = append(data, evmPad(arg)...)
	}
	return data
}

func evmPack(t *testing.T, metadata *bind.MetaData, method string, args ...any) []byte {
	t.Helper()
	contractABI, err := metadata.GetAbi()
	require.NoError(t, err)
	data, err := contractABI.Pack(method, args...)
	require.NoError(t, err, "%s", method)
	return data
}

// evmPad encodes an address or a big-endian integer as an ABI word.
func evmPad(value []byte) []byte { return common.LeftPadBytes(value, evmWordBytes) }

// trimEVMAddress returns the 20-byte form of an address that may arrive as an ABI word.
func trimEVMAddress(t *testing.T, address []byte) []byte {
	t.Helper()
	if len(address) == evmWordBytes {
		require.Equal(t, make([]byte, evmAddressPadding), address[:evmAddressPadding])
		address = address[evmAddressPadding:]
	}
	require.Len(t, address, common.AddressLength)
	return address
}

// evmWord returns the ABI word at index in data.
func evmWord(data []byte, index int) []byte {
	return data[index*evmWordBytes : (index+1)*evmWordBytes]
}

func evmWordUint(data []byte, index int) *big.Int { return new(big.Int).SetBytes(evmWord(data, index)) }

func evmHasTopic(log *types.Log, topic common.Hash) bool {
	return len(log.Topics) > 0 && log.Topics[0] == topic
}

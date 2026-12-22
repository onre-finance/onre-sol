// Run in the pinned Chainlink CCIP contracts/tests/ccip package.
package contracts

import (
	"bufio"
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
	anvilHost         = "127.0.0.1"
	anvilStartTimeout = 45 * time.Second
	evmForkTimeout    = 5 * time.Minute // One leg of the bridge, including fork reads from the upstream RPC.

	// Leads 4-byte function selectors and CCIP extra-args tags.
	evmSelectorBytes = 4
	// bool true as an ABI word.
	evmTrue = int64(1)
	// 100 ETH in wei, enough for every impersonated or generated account.
	evmFundedBalance = "0x56bc75e2d63100000"
	// BUFFER accrues per second. Moving the next block this many seconds ahead gives a
	// nonzero accrual however fast the fork RPC answers.
	evmAccrualSeconds = 60
)

// evmNetwork describes a network to fork and the contracts already deployed on it.
type evmNetwork struct {
	name    string
	chainID uint64
	// The prefix's _RPC_URL and _FORK_BLOCK variables override the defaults.
	envPrefix, defaultRPC, defaultBlock string

	selector, solanaSelector uint64 // CCIP chain selectors of the lane.

	token          common.Address // OnRe ManagedToken: ONyc, or mONyc on testnet.
	controller     common.Address // OnRe Diamond, which keeps the token's BUFFER.
	admin          common.Address // Default admin and CCIP admin of the token.
	router         common.Address
	onRamp         common.Address // The Router's OnRamp for solanaSelector.
	registryModule common.Address // RegistryModuleOwnerCustom
	wrappedNative  common.Address
}

var baseSepolia = evmNetwork{
	name: "Base Sepolia", chainID: 84532,
	envPrefix: "CCIP_BASE_SEPOLIA", defaultRPC: "https://base-sepolia-rpc.publicnode.com", defaultBlock: "74698000",
	selector: onreBaseSepoliaSelector, solanaSelector: onreSolanaDevnetSelector,
	token:          common.HexToAddress("0x3D6b4235A796563781ADf6505882e5d45867FE49"),
	controller:     common.HexToAddress("0x3DBd1B71332f7935dc2DAeFD16C353Ba055d690D"),
	admin:          common.HexToAddress("0x99CDC01fF619EB512F50161B296D0910a5b06738"),
	router:         common.HexToAddress("0xD3b06cEbF099CE7DA4AcCf578aaebFDBd6e88a93"),
	onRamp:         common.HexToAddress("0x28A025d34c830BF212f5D2357C8DcAB32dD92A20"),
	registryModule: common.HexToAddress("0x176ae8C6C11DD2c031B924CE1A0A43188035f3f6"),
	wrappedNative:  common.HexToAddress("0x4200000000000000000000000000000000000006"),
}

func localBaseAnvil(t *testing.T) string {
	t.Helper()
	localURL := startAnvilFork(t, baseSepolia)
	checkAnvilContracts(t, localURL, baseSepolia, baseSepolia.controller)
	return localURL
}

// startAnvilFork runs Anvil until the test ends and returns its RPC URL.
func startAnvilFork(t *testing.T, network evmNetwork) string {
	t.Helper()
	rpcURL, block := anvilForkSource(t, network)
	listening, exited := launchAnvil(t, rpcURL, block)

	ctx, cancel := context.WithTimeout(t.Context(), anvilStartTimeout)
	defer cancel()
	var address string
	select {
	case address = <-listening:
	case <-exited:
		t.Fatalf("Anvil exited before its %s fork was ready", network.name)
	case <-ctx.Done():
		t.Fatalf("timed out starting the Anvil %s fork", network.name)
	}
	host, port, err := net.SplitHostPort(address)
	portNumber, portErr := strconv.ParseUint(port, 10, 16)
	if err != nil || host != anvilHost || portErr != nil || portNumber == 0 {
		t.Fatal("Anvil did not bind to a valid loopback address")
	}

	localURL := "http://" + net.JoinHostPort(host, port)
	checkAnvilFork(t, ctx, localURL, network, block)
	t.Logf("Anvil %s fork ready at block %d", network.name, block)
	return localURL
}

func anvilForkSource(t *testing.T, network evmNetwork) (rpcURL string, block uint64) {
	t.Helper()
	rpcURL = os.Getenv(network.envPrefix + "_RPC_URL")
	if rpcURL == "" {
		rpcURL = network.defaultRPC
	}
	blockNumber := os.Getenv(network.envPrefix + "_FORK_BLOCK")
	if blockNumber == "" {
		blockNumber = network.defaultBlock
	}
	block, err := strconv.ParseUint(blockNumber, 10, 64)
	if err != nil || block == 0 {
		t.Fatalf("%s_FORK_BLOCK must be a positive %s block number", network.envPrefix, network.name)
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

func checkAnvilFork(t *testing.T, ctx context.Context, localURL string, network evmNetwork, block uint64) {
	t.Helper()
	client, err := ethclient.DialContext(ctx, localURL)
	if err != nil {
		t.Fatal("connect to the local Anvil fork")
	}
	defer client.Close()

	chainID, err := client.ChainID(ctx)
	if err != nil || chainID.Uint64() != network.chainID {
		t.Fatalf("local Anvil fork failed to report the %s chain ID %d", network.name, network.chainID)
	}
	height, err := client.BlockNumber(ctx)
	if err != nil || height != block {
		t.Fatalf("local Anvil fork did not start at block %d", block)
	}
}

// checkAnvilContracts fails early when the forked block lacks the expected deployments.
// wantController is the controller the token points to at that block.
func checkAnvilContracts(t *testing.T, localURL string, network evmNetwork, wantController common.Address) {
	t.Helper()
	ctx, cancel := context.WithTimeout(t.Context(), anvilStartTimeout)
	defer cancel()
	client, err := ethclient.DialContext(ctx, localURL)
	if err != nil {
		t.Fatal("connect to the local Anvil fork")
	}
	defer client.Close()

	code, err := client.CodeAt(ctx, network.controller, nil)
	if err != nil || len(code) == 0 {
		t.Fatal("OnRe BUFFER controller code unavailable on the local fork")
	}
	for _, read := range []struct {
		contract  common.Address
		signature string
		want      common.Address
	}{
		{network.token, "bufferController()", wantController},
		{network.router, "getWrappedNative()", network.wrappedNative},
	} {
		result, err := client.CallContract(ctx, ethereum.CallMsg{To: &read.contract, Data: evmCalldata(read.signature)}, nil)
		if err != nil || len(result) != evmWordBytes || common.BytesToAddress(result) != read.want {
			t.Fatalf("unexpected %s result from %s on the local fork", read.signature, read.contract)
		}
	}
}

// evmFork is a client of a local Anvil fork.
type evmFork struct {
	t       *testing.T
	ctx     context.Context
	rpc     *rpc.Client
	eth     *ethclient.Client
	network evmNetwork
}

// connectEVMFork refuses anything but a loopback Anvil, since the tests impersonate accounts.
func connectEVMFork(t *testing.T, rpcURL string, network evmNetwork) *evmFork {
	t.Helper()
	endpoint, err := url.Parse(rpcURL)
	require.NoError(t, err)
	require.Equal(t, "http", endpoint.Scheme)
	require.Nil(t, endpoint.User)
	require.True(t, net.ParseIP(endpoint.Hostname()).IsLoopback(), "EVM fork RPC must be on loopback")
	ctx, cancel := context.WithTimeout(t.Context(), evmForkTimeout)
	t.Cleanup(cancel)
	client, err := rpc.DialOptions(ctx, rpcURL, rpc.WithHTTPClient(&http.Client{
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
	}))
	require.NoError(t, err)
	t.Cleanup(client.Close)
	fork := &evmFork{t: t, ctx: ctx, rpc: client, eth: ethclient.NewClient(client), network: network}
	var version string
	require.NoError(t, client.CallContext(ctx, &version, "web3_clientVersion"))
	require.Contains(t, version, "anvil")
	chainID, err := fork.eth.ChainID(ctx)
	require.NoError(t, err)
	require.Equal(t, new(big.Int).SetUint64(network.chainID), chainID)
	return fork
}

func (f *evmFork) callOpts() *bind.CallOpts { return &bind.CallOpts{Context: f.ctx} }

func (f *evmFork) fund(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_setBalance", account, evmFundedBalance))
}

func (f *evmFork) impersonate(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_impersonateAccount", account))
	f.fund(account)
}

func (f *evmFork) stopImpersonating(account common.Address) {
	f.t.Helper()
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "anvil_stopImpersonatingAccount", account))
}

// newOracle returns a funded account that stands in for the CCIP DON, with its key.
func (f *evmFork) newOracle() (*bind.TransactOpts, *ecdsa.PrivateKey) {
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
func (f *evmFork) advanceNextBlock() {
	f.t.Helper()
	head, err := f.eth.HeaderByNumber(f.ctx, nil)
	require.NoError(f.t, err)
	require.NoError(f.t, f.rpc.CallContext(f.ctx, nil, "evm_setNextBlockTimestamp", head.Time+evmAccrualSeconds))
}

// tx sends from an impersonated account. A nil recipient deploys data as a contract.
func (f *evmFork) tx(from common.Address, to *common.Address, data []byte, value *big.Int) *types.Receipt {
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
func (f *evmFork) mined(tx *types.Transaction, err error) *types.Receipt {
	f.t.Helper()
	require.NoError(f.t, err)
	receipt, err := bind.WaitMined(f.t.Context(), f.eth, tx)
	require.NoError(f.t, err)
	require.Equal(f.t, uint64(types.ReceiptStatusSuccessful), receipt.Status, "transaction %s", tx.Hash())
	return receipt
}

func (f *evmFork) call(to common.Address, signature string, args ...[]byte) []byte {
	f.t.Helper()
	data := evmCalldata(signature, args...)
	out, err := f.eth.CallContract(f.ctx, ethereum.CallMsg{To: &to, Data: data}, nil)
	require.NoError(f.t, err, "EVM call to %s (calldata %.8x)", to, data)
	return out
}

func (f *evmFork) callUint(to common.Address, signature string, args ...[]byte) *big.Int {
	f.t.Helper()
	return new(big.Int).SetBytes(f.call(to, signature, args...))
}

func (f *evmFork) callAddress(to common.Address, signature string, args ...[]byte) common.Address {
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

func evmPadUint64(value uint64) []byte { return evmPad(new(big.Int).SetUint64(value).Bytes()) }

// evmWord returns the ABI word at index in data.
func evmWord(data []byte, index int) []byte {
	return data[index*evmWordBytes : (index+1)*evmWordBytes]
}

func evmWordUint(data []byte, index int) *big.Int { return new(big.Int).SetBytes(evmWord(data, index)) }

func evmHasTopic(log *types.Log, topic common.Hash) bool {
	return len(log.Topics) > 0 && log.Topics[0] == topic
}

// requireSingleLog returns the only log that contract emitted with topic.
func requireSingleLog(t *testing.T, receipt *types.Receipt, contract common.Address, topic common.Hash, event string) *types.Log {
	t.Helper()
	var found *types.Log
	for _, log := range receipt.Logs {
		if log.Address == contract && evmHasTopic(log, topic) {
			require.Nil(t, found, "one %s per transaction", event)
			found = log
		}
	}
	require.NotNil(t, found, "missing %s", event)
	return found
}

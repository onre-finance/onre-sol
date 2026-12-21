// Run in the pinned Chainlink CCIP contracts/tests/ccip package.
package contracts

import (
	"bufio"
	"context"
	"net"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/ethereum/go-ethereum"
	"github.com/ethereum/go-ethereum/common"
	"github.com/ethereum/go-ethereum/crypto"
	"github.com/ethereum/go-ethereum/ethclient"
)

func localAnvil(t *testing.T) string {
	t.Helper()

	localURL := startAnvilFork(t, "Base Sepolia", "CCIP_BASE_SEPOLIA", "https://base-sepolia-rpc.publicnode.com", "74698000", 84532)
	token := common.HexToAddress("0x3D6b4235A796563781ADf6505882e5d45867FE49")
	controller := common.HexToAddress("0x3DBd1B71332f7935dc2DAeFD16C353Ba055d690D")
	router := common.HexToAddress("0xD3b06cEbF099CE7DA4AcCf578aaebFDBd6e88a93")
	wrappedNative := common.HexToAddress("0x4200000000000000000000000000000000000006")
	checkAnvilContracts(t, localURL, token, controller, router, wrappedNative, controller)
	return localURL
}

func localEthereumAnvil(t *testing.T) string {
	t.Helper()

	localURL := startAnvilFork(t, "Ethereum", "CCIP_ETHEREUM", "https://ethereum-rpc.publicnode.com", "26679399", 1)
	token := common.HexToAddress("0xaD6cbfC79DA040713BFFB939f16927c15BAdc837")
	controller := common.HexToAddress("0xf199FC4f70a020745c41aa452A0dc43DB9a2ca2D")
	router := common.HexToAddress("0x80226fc0Ee2b096224EeAc085Bb9a8cba1146f7D")
	wrappedNative := common.HexToAddress("0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2")
	// ONyc's controller is unset at the pinned block. The test configures it on the fork.
	checkAnvilContracts(t, localURL, token, controller, router, wrappedNative, common.Address{})
	return localURL
}

func startAnvilFork(t *testing.T, network, envPrefix, defaultRPC, defaultBlock string, wantChainID uint64) string {
	t.Helper()

	rpcURL := os.Getenv(envPrefix + "_RPC_URL")
	if rpcURL == "" {
		rpcURL = defaultRPC
	}
	block := os.Getenv(envPrefix + "_FORK_BLOCK")
	if block == "" {
		block = defaultBlock
	}
	blockNumber, err := strconv.ParseUint(block, 10, 64)
	if err != nil || blockNumber == 0 {
		t.Fatalf("%s_FORK_BLOCK must be a positive %s block number", envPrefix, network)
	}

	cmd := exec.CommandContext(t.Context(), "anvil", "--host", "127.0.0.1", "--port", "0",
		"--fork-url", rpcURL, "--fork-block-number", block, "--fork-state-by-number",
		"--no-fork-node-info", "--no-storage-caching")
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := cmd.Start(); err != nil {
		t.Fatalf("start Anvil: %v", err)
	}

	// Anvil reports the bound port after fork initialization. Its other output may contain RPC credentials.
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
		for scanner.Scan() {
		}
		_ = cmd.Wait()
	}()
	t.Cleanup(func() {
		_ = cmd.Process.Kill()
		<-exited
	})

	ctx, cancel := context.WithTimeout(t.Context(), 45*time.Second)
	defer cancel()
	var address string
	select {
	case address = <-listening:
	case <-exited:
		t.Fatalf("Anvil exited before its %s fork was ready", network)
	case <-ctx.Done():
		t.Fatalf("timed out starting the Anvil %s fork", network)
	}
	host, port, err := net.SplitHostPort(address)
	portNumber, portErr := strconv.ParseUint(port, 10, 16)
	if err != nil || host != "127.0.0.1" || portErr != nil || portNumber == 0 {
		t.Fatal("Anvil did not bind to a valid loopback address")
	}

	localURL := "http://" + net.JoinHostPort(host, port)
	client, err := ethclient.DialContext(ctx, localURL)
	if err != nil {
		t.Fatal("connect to the local Anvil fork")
	}
	defer client.Close()

	chainID, err := client.ChainID(ctx)
	if err != nil || chainID.Uint64() != wantChainID {
		t.Fatalf("local Anvil fork failed to report the %s chain ID %d", network, wantChainID)
	}
	height, err := client.BlockNumber(ctx)
	if err != nil || height != blockNumber {
		t.Fatalf("local Anvil fork did not start at block %d", blockNumber)
	}

	t.Logf("Anvil %s fork ready at block %d", network, blockNumber)
	return localURL
}

func checkAnvilContracts(t *testing.T, localURL string, token, controller, router, wrappedNative, wantController common.Address) {
	t.Helper()

	ctx, cancel := context.WithTimeout(t.Context(), 45*time.Second)
	defer cancel()
	client, err := ethclient.DialContext(ctx, localURL)
	if err != nil {
		t.Fatal("connect to the local Anvil fork")
	}
	defer client.Close()

	code, err := client.CodeAt(ctx, controller, nil)
	if err != nil || len(code) == 0 {
		t.Fatal("OnRe BUFFER controller code unavailable on the local fork")
	}
	for _, read := range []struct {
		contract  common.Address
		signature string
		want      common.Address
	}{
		{token, "bufferController()", wantController},
		{router, "getWrappedNative()", wrappedNative},
	} {
		data := crypto.Keccak256([]byte(read.signature))[:4]
		result, err := client.CallContract(ctx, ethereum.CallMsg{To: &read.contract, Data: data}, nil)
		if err != nil || len(result) != 32 || common.BytesToAddress(result) != read.want {
			t.Fatalf("unexpected %s result from %s on the local fork", read.signature, read.contract)
		}
	}
}

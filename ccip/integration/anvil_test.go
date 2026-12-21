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

	rpcURL := os.Getenv("CCIP_BASE_SEPOLIA_RPC_URL")
	if rpcURL == "" {
		rpcURL = "https://base-sepolia-rpc.publicnode.com"
	}
	block := os.Getenv("CCIP_BASE_SEPOLIA_FORK_BLOCK")
	if block == "" {
		block = "74698000"
	}
	blockNumber, err := strconv.ParseUint(block, 10, 64)
	if err != nil || blockNumber == 0 {
		t.Fatal("CCIP_BASE_SEPOLIA_FORK_BLOCK must be a positive Base Sepolia block number")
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
		t.Fatal("Anvil exited before its Base Sepolia fork was ready")
	case <-ctx.Done():
		t.Fatal("timed out starting the Anvil Base Sepolia fork")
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
	if err != nil || chainID.Uint64() != 84532 {
		t.Fatal("local Anvil fork failed to report the Base Sepolia chain ID")
	}
	height, err := client.BlockNumber(ctx)
	if err != nil || height != blockNumber {
		t.Fatalf("local Anvil fork did not start at block %d", blockNumber)
	}

	token := common.HexToAddress("0x3D6b4235A796563781ADf6505882e5d45867FE49")
	controller := common.HexToAddress("0x3DBd1B71332f7935dc2DAeFD16C353Ba055d690D")
	router := common.HexToAddress("0xD3b06cEbF099CE7DA4AcCf578aaebFDBd6e88a93")
	code, err := client.CodeAt(ctx, controller, nil)
	if err != nil || len(code) == 0 {
		t.Fatal("OnRe BUFFER controller code unavailable on the local fork")
	}
	for _, read := range []struct {
		contract  common.Address
		signature string
		want      common.Address
	}{
		{token, "bufferController()", controller},
		{router, "getWrappedNative()", common.HexToAddress("0x4200000000000000000000000000000000000006")},
	} {
		data := crypto.Keccak256([]byte(read.signature))[:4]
		result, err := client.CallContract(ctx, ethereum.CallMsg{To: &read.contract, Data: data}, nil)
		if err != nil || len(result) != 32 || common.BytesToAddress(result) != read.want {
			t.Fatalf("unexpected %s result from %s on the local fork", read.signature, read.contract)
		}
	}
	t.Logf("Anvil Base Sepolia fork ready at block %d", blockNumber)
	return localURL
}

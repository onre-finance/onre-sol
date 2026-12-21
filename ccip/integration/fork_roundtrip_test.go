// Run in the pinned Chainlink CCIP contracts/tests/ccip package.
package contracts

import (
	"os"
	"testing"

	"github.com/gagliardetto/solana-go"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/tokens"
)

func TestOnReMainnetRoundTrip(t *testing.T) {
	rpcURL := localEthereumAnvil(t)
	prepareMainnetFork(t)
	env := newOnreBridgeEnv(t)
	pool, err := tokens.NewTokenPool(config.SPLTokenProgram, config.CcipBurnMintTokenPoolProgram, forkOnycMint)
	require.NoError(t, err)
	fixture := newForkOnreFixture(t, env, pool)
	require.Equal(t, forkOnycMint, fixture.Mint)
	fixture.mainnet = true
	fixture.registryAuthority = forkBoss()
	fixture.configureRegistry = func(ixs []solana.Instruction) {
		forkProposal(t, env, "register CCIP pool", ixs)
	}
	if os.Getenv("CCIP_FORK_TEST_ACCRUAL") == "1" {
		configureForkBridgeAccrual(t, env, fixture)
		fixture.expectFeeAccrual = true
	}
	runOnReEthereumRoundTrip(t, rpcURL, env, fixture, pool)
}

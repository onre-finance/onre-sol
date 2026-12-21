package contracts

import (
	"crypto/sha256"
	"encoding/binary"
	"encoding/json"
	"math"
	"math/big"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"testing"

	bin "github.com/gagliardetto/binary"
	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/programs/token"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/gagliardetto/solana-go/sysvar"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/stretchr/testify/require"
)

var forkOnreUpgradeAuthority = solana.MustPublicKeyFromBase58("FvmhydbpHGQzMUp51GmhB1fwsrkyfmnRsTg7oPwDe25f")

func readForkSnapshot(t *testing.T, path string) (uint64, int64, map[solana.PublicKey]rpc.Account) {
	t.Helper()
	data, err := os.ReadFile(path)
	require.NoError(t, err)

	// Match scripts/mainnet-fork/snapshot.ts and the Rust LiteSVM fixture reader.
	const headerSize, accountHeaderSize = 20, 77
	require.GreaterOrEqual(t, len(data), headerSize, "snapshot header")
	slot := binary.LittleEndian.Uint64(data[:8])
	timestamp := int64(binary.LittleEndian.Uint64(data[8:16]))
	count := int(binary.LittleEndian.Uint32(data[16:20]))
	data = data[headerSize:]
	require.Greater(t, slot, uint64(0), "snapshot slot")
	require.Positive(t, timestamp, "snapshot timestamp")
	require.Positive(t, count, "snapshot account count")
	require.LessOrEqual(t, count, len(data)/accountHeaderSize, "snapshot account count")

	rentEpoch := new(big.Int).SetUint64(math.MaxUint64)
	accounts := make(map[solana.PublicKey]rpc.Account, count)
	for i := range count {
		require.GreaterOrEqual(t, len(data), accountHeaderSize, "snapshot account %d header", i)
		address := solana.PublicKey(data[:32])
		owner := solana.PublicKey(data[32:64])
		lamports := binary.LittleEndian.Uint64(data[64:72])
		executable := data[72]
		size := int(binary.LittleEndian.Uint32(data[73:77]))
		data = data[accountHeaderSize:]
		require.LessOrEqual(t, size, len(data), "snapshot account %s data size", address)
		require.LessOrEqual(t, executable, byte(1), "snapshot account %s executable flag", address)
		require.NotContains(t, accounts, address, "duplicate snapshot account")
		accounts[address] = rpc.Account{
			Lamports:   lamports,
			Owner:      owner,
			Executable: executable == 1,
			Data:       rpc.DataBytesOrJSONFromBytes(data[:size]),
			RentEpoch:  rentEpoch,
		}
		data = data[size:]
	}
	require.Empty(t, data, "trailing bytes in snapshot")
	return slot, timestamp, accounts
}

func prepareMainnetFork(t *testing.T) {
	t.Helper()
	fixtures := os.Getenv("CCIP_SOLANA_FIXTURES_DIR")
	require.NotEmpty(t, fixtures, "run ccip/integration/run.sh with --mainnet")
	slot, timestamp, accounts := readForkSnapshot(t, filepath.Join(fixtures, "mainnet", "snapshot.bin"))
	t.Logf("Solana account snapshot: slot %d, Unix timestamp %d, %d accounts", slot, timestamp, len(accounts))

	stateAddress, _, err := solana.FindProgramAddress([][]byte{[]byte("state")}, onreProgramID)
	require.NoError(t, err)
	require.Contains(t, accounts, stateAddress, "OnRe State is missing from the snapshot")
	stateAccount := accounts[stateAddress]
	stateData := stateAccount.Data.GetBinary()
	stateDiscriminator := sha256.Sum256([]byte("account:State"))
	require.Equal(t, onreProgramID, stateAccount.Owner)
	require.GreaterOrEqual(t, len(stateData), 8, "OnRe State account")
	require.Equal(t, stateDiscriminator[:8], stateData[:8])
	var state forkOnreState
	require.NoError(t, bin.NewBorshDecoder(stateData[8:]).Decode(&state))
	require.Equal(t, forkBoss(), state.Boss, "production boss")
	require.Equal(t, forkOnycMint, state.Mint, "production ONyc mint")

	require.Contains(t, accounts, forkOnycMint, "ONyc mint is missing from the snapshot")
	mintAccount := accounts[forkOnycMint]
	require.Equal(t, solana.TokenProgramID, mintAccount.Owner, "ONyc uses legacy SPL Token")
	var mint token.Mint
	require.NoError(t, bin.NewBinDecoder(mintAccount.Data.GetBinary()).Decode(&mint))
	require.EqualValues(t, onreMintDecimals, mint.Decimals, "ONyc decimals")
	require.True(t, mint.IsInitialized, "ONyc mint is initialized")
	require.NotNil(t, mint.MintAuthority, "ONyc mint authority option")
	mintAuthority, _, err := solana.FindProgramAddress([][]byte{[]byte("mint_authority")}, onreProgramID)
	require.NoError(t, err)
	require.Equal(t, mintAuthority, *mint.MintAuthority, "ONyc mint authority before handoff")

	squads := filepath.Join(fixtures, "squads")
	multisig, err := os.ReadFile(filepath.Join(squads, "multisig.bin"))
	require.NoError(t, err)
	require.NotContains(t, accounts, forkSquadsMultisig, "Squads multisig is loaded from its own fixture")
	accounts[forkSquadsMultisig] = rpc.Account{
		Owner:     forkSquadsProgram,
		Lamports:  solana.LAMPORTS_PER_SOL,
		Data:      rpc.DataBytesOrJSONFromBytes(forkSquadsAccount(t, multisig)),
		RentEpoch: new(big.Int).SetUint64(math.MaxUint64),
	}

	dir := t.TempDir()
	addresses := make([]solana.PublicKey, 0, len(accounts))
	flags := []string{
		"--warp-slot", strconv.FormatUint(slot, 10),
		"--bpf-program", forkSquadsProgram.String(), filepath.Join(squads, "squads_v4.so"),
	}
	for address, account := range accounts {
		file := filepath.Join(dir, address.String()+".json")
		data, err := json.Marshal(struct {
			Pubkey  solana.PublicKey `json:"pubkey"`
			Account rpc.Account      `json:"account"`
		}{Pubkey: address, Account: account})
		require.NoError(t, err)
		require.NoError(t, os.WriteFile(file, data, 0o600))
		flags = append(flags, "--account", address.String(), file)
		addresses = append(addresses, address)
	}

	testutils.SetNativeValidatorGenesis(t, testutils.NativeValidatorGenesis{
		Flags:              flags,
		UpgradeAuthorities: map[string]solana.PublicKey{"onreapp": forkOnreUpgradeAuthority},
		Check: func(client *rpc.Client) {
			checkForkGenesis(t, client, slot, timestamp, addresses, accounts)
		},
	})
}

func checkForkGenesis(t *testing.T, client *rpc.Client, slot uint64, timestamp int64, addresses []solana.PublicKey, accounts map[solana.PublicKey]rpc.Account) {
	t.Helper()
	ctx := t.Context()
	for chunk := range slices.Chunk(addresses, 100) {
		response, err := client.GetMultipleAccountsWithOpts(ctx, chunk, &rpc.GetMultipleAccountsOpts{
			Encoding: solana.EncodingBase64, Commitment: rpc.CommitmentFinalized,
		})
		require.NoError(t, err)
		require.Len(t, response.Value, len(chunk))
		for i, actual := range response.Value {
			address := chunk[i]
			expected := accounts[address]
			require.NotNil(t, actual, "genesis account %s", address)
			require.Equal(t, expected.Owner, actual.Owner, "genesis account %s owner", address)
			require.Equal(t, expected.Lamports, actual.Lamports, "genesis account %s lamports", address)
			require.Equal(t, expected.Executable, actual.Executable, "genesis account %s executable", address)
			require.Equal(t, expected.Data.GetBinary(), actual.Data.GetBinary(), "genesis account %s data", address)
		}
	}

	clockAccount, err := client.GetAccountInfoWithOpts(ctx, solana.SysVarClockPubkey, &rpc.GetAccountInfoOpts{
		Encoding: solana.EncodingBase64, Commitment: rpc.CommitmentFinalized,
	})
	require.NoError(t, err)
	clock, err := sysvar.DecodeClock(clockAccount.Value.Data.GetBinary())
	require.NoError(t, err)
	require.GreaterOrEqual(t, clock.Slot, slot, "validator did not warp to the snapshot slot")
	require.GreaterOrEqual(t, clock.UnixTimestamp, timestamp, "validator clock predates the snapshot")

	programData, _, err := solana.FindProgramAddress([][]byte{onreProgramID.Bytes()}, solana.BPFLoaderUpgradeableProgramID)
	require.NoError(t, err)
	program, err := client.GetAccountInfoWithOpts(ctx, programData, &rpc.GetAccountInfoOpts{
		Encoding: solana.EncodingBase64, Commitment: rpc.CommitmentFinalized,
		DataSlice: &rpc.DataSlice{Length: new(uint64(45)), Offset: new(uint64(0))},
	})
	require.NoError(t, err)
	require.Equal(t, solana.BPFLoaderUpgradeableProgramID, program.Value.Owner)
	metadata := program.Value.Data.GetBinary()
	require.Len(t, metadata, 45, "onreapp ProgramData metadata")
	require.Equal(t, uint32(3), binary.LittleEndian.Uint32(metadata[:4]), "onreapp loader account type")
	require.Equal(t, byte(1), metadata[12], "onreapp upgrade authority option")
	require.Equal(t, forkOnreUpgradeAuthority, solana.PublicKey(metadata[13:45]), "onreapp upgrade authority")
	t.Logf("Solana fork startup: %d captured accounts verified, boss %s, slot %d, Unix timestamp %d",
		len(accounts)-1, forkBoss(), clock.Slot, clock.UnixTimestamp)
}

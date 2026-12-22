package contracts

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"maps"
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
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
)

// Limit of the getMultipleAccounts RPC method.
const maxAccountsPerRequest = 100

// Rent-exempt accounts carry the maximum rent epoch.
var forkRentEpoch = new(big.Int).SetUint64(math.MaxUint64)

// forkSnapshot is the set of mainnet accounts that the validator loads at genesis.
type forkSnapshot struct {
	slot      uint64
	timestamp int64
	accounts  map[solana.PublicKey]rpc.Account
}

func readForkSnapshot(t *testing.T, path string) forkSnapshot {
	t.Helper()
	data, err := os.ReadFile(path)
	require.NoError(t, err)
	var header forkSnapshotHeader
	headerSize, accountHeaderSize := binary.Size(header), binary.Size(forkSnapshotAccount{})
	require.GreaterOrEqual(t, len(data), headerSize, "snapshot header")
	data = decodeForkRecord(t, data, &header)
	count := int(header.Count)
	require.Greater(t, header.Slot, uint64(0), "snapshot slot")
	require.Positive(t, header.Timestamp, "snapshot timestamp")
	require.Positive(t, count, "snapshot account count")
	require.LessOrEqual(t, count, len(data)/accountHeaderSize, "snapshot account count")

	accounts := make(map[solana.PublicKey]rpc.Account, count)
	for i := range count {
		require.GreaterOrEqual(t, len(data), accountHeaderSize, "snapshot account %d header", i)
		var account forkSnapshotAccount
		data = decodeForkRecord(t, data, &account)
		size := int(account.DataSize)
		require.LessOrEqual(t, size, len(data), "snapshot account %s data size", account.Address)
		require.LessOrEqual(t, account.Executable, byte(1), "snapshot account %s executable flag", account.Address)
		require.NotContains(t, accounts, account.Address, "duplicate snapshot account")
		accounts[account.Address] = rpc.Account{
			Lamports:   account.Lamports,
			Owner:      account.Owner,
			Executable: account.Executable == 1,
			Data:       rpc.DataBytesOrJSONFromBytes(data[:size]),
			RentEpoch:  forkRentEpoch,
		}
		data = data[size:]
	}
	require.Empty(t, data, "trailing bytes in snapshot")
	return forkSnapshot{slot: header.Slot, timestamp: header.Timestamp, accounts: accounts}
}

// decodeForkRecord decodes a packed little-endian record and returns the bytes after it.
func decodeForkRecord(t *testing.T, data []byte, record any) []byte {
	t.Helper()
	size, err := binary.Decode(data, binary.LittleEndian, record)
	require.NoError(t, err)
	return data[size:]
}

func forkFixtures(t *testing.T) string {
	t.Helper()
	fixtures := os.Getenv("CCIP_SOLANA_FIXTURES_DIR")
	require.NotEmpty(t, fixtures, "run ccip/integration/run.sh")
	return fixtures
}

// prepareMainnetFork makes the next local validator start from the mainnet snapshot, with the
// onreapp and Squads programs deployed there and copies of the two production multisigs that
// test keys control.
func prepareMainnetFork(t *testing.T) {
	t.Helper()
	fixtures := forkFixtures(t)
	snapshot := readForkSnapshot(t, filepath.Join(fixtures, "mainnet", "snapshot.bin"))
	t.Logf("Solana account snapshot: slot %d, Unix timestamp %d, %d accounts", snapshot.slot, snapshot.timestamp, len(snapshot.accounts))
	snapshot.assertState(t)
	snapshot.assertMint(t)

	squads := filepath.Join(fixtures, "squads")
	for _, squad := range forkSquads {
		snapshot.addMultisig(t, squad, filepath.Join(squads, squad.fixture))
	}
	flags := append([]string{
		"--warp-slot", strconv.FormatUint(snapshot.slot, 10),
		"--bpf-program", squadsProgram.String(), filepath.Join(squads, "squads_v4.so"),
		"--deactivate-feature", loaderExtendCheckedFeature,
	}, snapshot.accountFlags(t)...)
	testutils.SetNativeValidatorGenesis(t, testutils.NativeValidatorGenesis{
		Flags:              flags,
		UpgradeAuthorities: map[string]solana.PublicKey{"onreapp": forkUpgradeSquad.vault},
		Check: func(client *rpc.Client) {
			checkForkGenesis(t, client, snapshot)
		},
	})
}

func (s forkSnapshot) assertState(t *testing.T) {
	t.Helper()
	address := onrePDA(t, onreSeedState)
	require.Contains(t, s.accounts, address, "OnRe State is missing from the snapshot")
	account := s.accounts[address]
	data := account.Data.GetBinary()
	require.Equal(t, onreProgramID, account.Owner)
	require.GreaterOrEqual(t, len(data), anchorDiscriminatorBytes, "OnRe State account")
	require.Equal(t, anchorDiscriminator("account:State"), data[:anchorDiscriminatorBytes])
	var state forkOnreState
	require.NoError(t, bin.NewBorshDecoder(data[anchorDiscriminatorBytes:]).Decode(&state))
	require.Equal(t, forkBossSquad.vault, state.Boss, "production boss")
	require.Equal(t, onycMint, state.Mint, "production ONyc mint")
}

func (s forkSnapshot) assertMint(t *testing.T) {
	t.Helper()
	require.Contains(t, s.accounts, onycMint, "ONyc mint is missing from the snapshot")
	account := s.accounts[onycMint]
	require.Equal(t, solana.TokenProgramID, account.Owner, "ONyc uses legacy SPL Token")
	var mint token.Mint
	require.NoError(t, bin.NewBinDecoder(account.Data.GetBinary()).Decode(&mint))
	require.EqualValues(t, onreMintDecimals, mint.Decimals, "ONyc decimals")
	require.True(t, mint.IsInitialized, "ONyc mint is initialized")
	require.NotNil(t, mint.MintAuthority, "ONyc mint authority option")
	require.Equal(t, onrePDA(t, onreSeedMintAuthority), *mint.MintAuthority, "ONyc mint authority before handoff")
}

func (s forkSnapshot) addMultisig(t *testing.T, squad forkSquad, path string) {
	t.Helper()
	multisig, err := os.ReadFile(path)
	require.NoError(t, err)
	require.NotContains(t, s.accounts, squad.multisig, "Squads multisig is loaded from its own fixture")
	s.accounts[squad.multisig] = rpc.Account{
		Owner:     squadsProgram,
		Lamports:  solana.LAMPORTS_PER_SOL,
		Data:      rpc.DataBytesOrJSONFromBytes(squad.forkAccount(t, multisig)),
		RentEpoch: forkRentEpoch,
	}
}

// accountFlags writes each account to a file and returns the validator flags that load them.
func (s forkSnapshot) accountFlags(t *testing.T) []string {
	t.Helper()
	dir := t.TempDir()
	var flags []string
	for address, account := range s.accounts {
		file := filepath.Join(dir, address.String()+".json")
		data, err := json.Marshal(struct {
			Pubkey  solana.PublicKey `json:"pubkey"`
			Account rpc.Account      `json:"account"`
		}{Pubkey: address, Account: account})
		require.NoError(t, err)
		require.NoError(t, os.WriteFile(file, data, 0o600))
		flags = append(flags, "--account", address.String(), file)
	}
	return flags
}

// checkForkGenesis reads the validator's state back before any test transaction.
func checkForkGenesis(t *testing.T, client *rpc.Client, snapshot forkSnapshot) {
	t.Helper()
	checkForkAccounts(t, client, snapshot.accounts)
	clock := checkForkClock(t, client, snapshot)
	program, bytecode := readForkProgramData(t, client, rpc.CommitmentFinalized)
	require.Equal(t, forkUpgradeSquad.vault, program.Authority, "onreapp upgrade authority")
	require.True(t, bytes.Equal(readForkMainnetProgram(t), bytecode), "genesis program is not the mainnet one")
	captured := len(snapshot.accounts) - len(forkSquads) // The multisigs have their own fixtures.
	t.Logf("Solana fork startup: %d captured accounts verified, boss %s, slot %d, Unix timestamp %d",
		captured, forkBossSquad.vault, clock.Slot, clock.UnixTimestamp)
}

func checkForkAccounts(t *testing.T, client *rpc.Client, accounts map[solana.PublicKey]rpc.Account) {
	t.Helper()
	addresses := slices.Collect(maps.Keys(accounts))
	for chunk := range slices.Chunk(addresses, maxAccountsPerRequest) {
		response, err := client.GetMultipleAccountsWithOpts(t.Context(), chunk, &rpc.GetMultipleAccountsOpts{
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
}

func checkForkClock(t *testing.T, client *rpc.Client, snapshot forkSnapshot) *sysvar.Clock {
	t.Helper()
	account, err := client.GetAccountInfoWithOpts(t.Context(), solana.SysVarClockPubkey, &rpc.GetAccountInfoOpts{
		Encoding: solana.EncodingBase64, Commitment: rpc.CommitmentFinalized,
	})
	require.NoError(t, err)
	clock, err := sysvar.DecodeClock(account.Value.Data.GetBinary())
	require.NoError(t, err)
	require.GreaterOrEqual(t, clock.Slot, snapshot.slot, "validator did not warp to the snapshot slot")
	require.GreaterOrEqual(t, clock.UnixTimestamp, snapshot.timestamp, "validator clock predates the snapshot")
	return clock
}

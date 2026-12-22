package contracts

import (
	"bytes"
	"debug/elf"
	"encoding/binary"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"testing"

	"github.com/gagliardetto/solana-go"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
)

const (
	forkProgramDataVariant = 3 // UpgradeableLoaderState::ProgramData
	loaderUpgradeOpcode    = 3 // UpgradeableLoaderInstruction::Upgrade

	// Since SIMD-0500 mainnet rejects deployments of older SBPF versions, which the ELF
	// header's e_flags field holds.
	mainnetSBPFVersion = 3
	elfFlagsOffset     = 48

	// The loader rejects smaller extensions (SIMD-0431).
	loaderMinimumExtendBytes = 10_240
)

// ExtendProgramChecked replaces ExtendProgram once this feature is active. The checked
// instruction needs the upgrade authority's signature, which a Squads vault can only give in an
// inner instruction, where accounts grow by at most 10,240 bytes. It is inactive on mainnet, so
// the fork deactivates it too.
const loaderExtendCheckedFeature = "ExtendProgCheckedWi11BeDe1eted11111111111111"

// onreUpgrade replaces the program deployed on mainnet with the build under test, the way
// step 2 of the transition checklist does it.
type onreUpgrade struct {
	onreReader
	env               *testutils.TestEnv
	deployed, build   []byte // ELF files
	buildPath         string
	keypair, noConfig string // Files for the Solana CLI.
}

// upgradeOnreapp writes the new build to a buffer, hands the buffer to the upgrade authority,
// extends the program and has the authority's Squads multisig execute the loader's Upgrade.
func upgradeOnreapp(t *testing.T, env *testutils.TestEnv) {
	t.Helper()
	u := newOnreUpgrade(t, env)
	require.Empty(t, u.programAccounts("FulfillmentRequest"), "open modular requests must be closed before the upgrade")
	before := u.assertProgram(u.deployed)

	buffer := u.writeBuffer()
	u.extendProgram()
	u.executeUpgrade(buffer)

	after := u.assertProgram(u.build)
	require.Greater(t, after.Slot, before.Slot, "deployment slot")
	t.Logf("Upgraded onreapp from %d to %d bytes in slot %d", len(u.deployed), len(u.build), after.Slot)
	// The loader runs a new deployment from the next slot on.
	require.NoError(t, common.AwaitSlotChange(u.ctx, u.client))
}

func newOnreUpgrade(t *testing.T, env *testutils.TestEnv) *onreUpgrade {
	t.Helper()
	dir := t.TempDir()
	u := &onreUpgrade{
		onreReader: onreReader{t: t, ctx: env.Ctx(), client: env.Client}, env: env,
		deployed: readForkMainnetProgram(t), buildPath: os.Getenv("CCIP_ONREAPP_BUILD"),
		keypair: writeKeypair(t, dir, "admin", testutils.Admin), noConfig: filepath.Join(dir, "config.yml"),
	}
	require.NotEmpty(t, u.buildPath, "run ccip/integration/run.sh")
	var err error
	u.build, err = os.ReadFile(u.buildPath)
	require.NoError(t, err)
	_, err = elf.NewFile(bytes.NewReader(u.build))
	require.NoError(t, err)
	require.EqualValues(t, mainnetSBPFVersion, binary.LittleEndian.Uint32(u.build[elfFlagsOffset:]), "mainnet only accepts SBPF v3 builds; run anchor build")
	require.False(t, bytes.HasPrefix(u.deployed, u.build), "the build under test is already deployed")
	return u
}

// readForkMainnetProgram returns the bytecode that scripts/mainnet-fork/snapshot.ts dumped with
// the accounts. run.sh also gives it to the validator as the genesis program.
func readForkMainnetProgram(t *testing.T) []byte {
	t.Helper()
	program, err := os.ReadFile(filepath.Join(forkFixtures(t), "mainnet", "onreapp_mainnet.so"))
	require.NoError(t, err)
	return program
}

// assertProgram checks the deployed bytecode and the production upgrade authority. The loader
// fills the space behind a program that is smaller than its account with zeros.
func (u *onreUpgrade) assertProgram(want []byte) forkProgramData {
	u.t.Helper()
	header, bytecode := readForkProgramData(u.t, u.client, config.DefaultCommitment)
	require.Equal(u.t, forkUpgradeSquad.vault, header.Authority, "onreapp upgrade authority")
	padding, deployed := bytes.CutPrefix(bytecode, want)
	require.True(u.t, deployed, "deployed bytecode of %d bytes differs from the expected %d", len(bytecode), len(want))
	require.Empty(u.t, bytes.Trim(padding, "\x00"), "bytes after the deployed program")
	return header
}

func readForkProgramData(t *testing.T, client *rpc.Client, commitment rpc.CommitmentType) (forkProgramData, []byte) {
	t.Helper()
	account, err := client.GetAccountInfoWithOpts(t.Context(), onreProgramData(t), &rpc.GetAccountInfoOpts{
		Encoding: solana.EncodingBase64, Commitment: commitment,
	})
	require.NoError(t, err)
	require.Equal(t, solana.BPFLoaderUpgradeableProgramID, account.Value.Owner)
	var header forkProgramData
	data := account.Value.Data.GetBinary()
	require.GreaterOrEqual(t, len(data), binary.Size(header), "onreapp ProgramData metadata")
	bytecode := decodeForkRecord(t, data, &header)
	require.Equal(t, uint32(forkProgramDataVariant), header.Variant, "onreapp loader account type")
	require.Equal(t, byte(1), header.HasAuthority, "onreapp upgrade authority option")
	return header, bytecode
}

// onreProgramData is the loader account that holds onreapp's bytecode and upgrade authority.
func onreProgramData(t *testing.T) solana.PublicKey {
	t.Helper()
	address, _, err := solana.FindProgramAddress([][]byte{onreProgramID.Bytes()}, solana.BPFLoaderUpgradeableProgramID)
	require.NoError(t, err)
	return address
}

// writeBuffer uploads the build with a test payer, then makes the upgrade vault its authority.
func (u *onreUpgrade) writeBuffer() solana.PublicKey {
	u.t.Helper()
	buffer := solana.NewWallet()
	u.solanaCLI("program", "write-buffer", u.buildPath, "--buffer", writeKeypair(u.t, filepath.Dir(u.keypair), "buffer", buffer.PrivateKey))
	u.solanaCLI("program", "set-buffer-authority", buffer.PublicKey().String(), "--new-buffer-authority", forkUpgradeSquad.vault.String())
	return buffer.PublicKey()
}

// extendProgram makes room for a larger build. Anyone may pay for this.
func (u *onreUpgrade) extendProgram() {
	u.t.Helper()
	if missing := len(u.build) - len(u.deployed); missing > 0 {
		u.solanaCLI("program", "extend", onreProgramID.String(), strconv.Itoa(max(missing, loaderMinimumExtendBytes)))
	}
}

func (u *onreUpgrade) executeUpgrade(buffer solana.PublicKey) {
	u.t.Helper()
	spill := testutils.Admin.PublicKey() // Receives the buffer's rent.
	upgrade := solana.NewInstruction(solana.BPFLoaderUpgradeableProgramID, solana.AccountMetaSlice{
		solana.Meta(onreProgramData(u.t)).WRITE(), solana.Meta(onreProgramID).WRITE(), solana.Meta(buffer).WRITE(), solana.Meta(spill).WRITE(),
		solana.Meta(solana.SysVarRentPubkey), solana.Meta(solana.SysVarClockPubkey), solana.Meta(forkUpgradeSquad.vault).SIGNER(),
	}, binary.LittleEndian.AppendUint32(nil, loaderUpgradeOpcode))
	forkProposal(u.t, u.env, forkUpgradeSquad, "upgrade onreapp", []solana.Instruction{upgrade})
}

// solanaCLI runs the Solana CLI against the local validator, independent of the user's
// configuration.
func (u *onreUpgrade) solanaCLI(args ...string) {
	u.t.Helper()
	args = append(args, "--config", u.noConfig, "--url", u.env.RPCURL, "--keypair", u.keypair, "--commitment", string(config.DefaultCommitment))
	output, err := exec.CommandContext(u.ctx, "solana", args...).CombinedOutput()
	require.NoError(u.t, err, "solana %s %s: %s", args[0], args[1], output)
}

// writeKeypair writes a key in the CLI's format, a JSON array of its bytes.
func writeKeypair(t *testing.T, dir, name string, key solana.PrivateKey) string {
	t.Helper()
	values := make([]int, len(key))
	for i, value := range key {
		values[i] = int(value)
	}
	data, err := json.Marshal(values)
	require.NoError(t, err)
	path := filepath.Join(dir, name+".json")
	require.NoError(t, os.WriteFile(path, data, 0o600))
	return path
}

package contracts

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/binary"
	"fmt"
	"math"
	"slices"
	"testing"

	"github.com/gagliardetto/solana-go"
	computebudget "github.com/gagliardetto/solana-go/programs/compute-budget"
	"github.com/gagliardetto/solana-go/programs/system"
	"github.com/gagliardetto/solana-go/rpc"
	"github.com/stretchr/testify/require"

	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/config"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/tests/testutils"
	"github.com/smartcontractkit/chainlink-ccip-solana/contracts/utils/common"
)

// Squads v4, the multisig program of the production authorities.
var squadsProgram = solana.MustPublicKeyFromBase58("SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf")

// forkSquad is a production multisig. The fork loads a copy of its account that keeps the
// address, vault, threshold and member permissions, with test keys as members and without the
// time lock, which the local clock cannot skip.
type forkSquad struct {
	multisig, vault solana.PublicKey
	fixture         string // File name of the captured account.
	threshold       int    // Approvals that production requires.
	timeLock        uint32 // Seconds that production waits between approval and execution.
}

var (
	// forkBossSquad's vault is State::boss.
	forkBossSquad = forkSquad{
		multisig: solana.MustPublicKeyFromBase58("922xY8imV8NC1FXbaR9VFtNZV7RxQiq19gC42fQG5AfR"),
		vault:    solana.MustPublicKeyFromBase58("45YnzauhsBM8CpUz96Djf8UG5vqq2Dua62wuW9H3jaJ5"),
		fixture:  "multisig.bin", threshold: 3, timeLock: 0,
	}
	// forkUpgradeSquad's vault is the upgrade authority of onreapp.
	forkUpgradeSquad = forkSquad{
		multisig: solana.MustPublicKeyFromBase58("2AD4x72wXvjZVxSQPCt77NYZGXNdMbFvtD5F3mcUAtcN"),
		vault:    solana.MustPublicKeyFromBase58("FvmhydbpHGQzMUp51GmhB1fwsrkyfmnRsTg7oPwDe25f"),
		fixture:  "upgrade_multisig.bin", threshold: 4, timeLock: 6 * 60 * 60,
	}
	forkSquads = []forkSquad{forkBossSquad, forkUpgradeSquad}
)

// Byte offsets into the Squads v4 Multisig account. They match the Borsh layout in
// programs/onreapp/tests/mainnet_fork/squads.rs.
const (
	squadsThresholdOffset        = 72
	squadsTimeLockOffset         = 74
	squadsTransactionIndexOffset = 78
	squadsRentCollectorOffset    = 94
	squadsMemberCountOffset      = 96
	squadsFirstMemberOffset      = 100
	// A member is a public key and a permission mask.
	squadsMemberSize           = solana.PublicKeyLength + 1
	squadsMemberPermissionByte = solana.PublicKeyLength
)

const (
	squadsAllPermissions = 7 // Initiate, vote and execute.

	// Offset of the status variant in a Proposal account, after the discriminator, the
	// multisig key and the u64 transaction index.
	squadsProposalStatusOffset = 48
	squadsProposalActive       = 1
	squadsProposalApproved     = 3
	squadsProposalExecuted     = 5

	squadsDefaultVault = byte(0) // Index of the vault that holds the authority in both multisigs.

	// Solana's maximum per transaction. The migration's inner instructions need far more than
	// the default of one instruction.
	squadsExecuteComputeUnits = 1_400_000
	// The vault pays rent for the accounts the boss creates.
	squadsVaultFunding = uint64(solana.LAMPORTS_PER_SOL)
)

// Fixed instruction arguments: a proposal that is active at once, and an approval without a memo.
var (
	squadsNotDraft = byte(0)
	squadsNoMemo   = []byte{borshNone}
)

// memberCount checks a Multisig account against the production configuration, with the time
// lock that the caller expects.
func (s forkSquad) memberCount(t *testing.T, data []byte, timeLock uint32) int {
	t.Helper()
	require.GreaterOrEqual(t, len(data), squadsFirstMemberOffset)
	require.Equal(t, anchorDiscriminator("account:Multisig"), data[:anchorDiscriminatorBytes])
	require.Equal(t, uint16(s.threshold), binary.LittleEndian.Uint16(data[squadsThresholdOffset:]))
	require.Equal(t, timeLock, binary.LittleEndian.Uint32(data[squadsTimeLockOffset:]))
	require.Zero(t, data[squadsRentCollectorOffset], "expected a multisig with no rent collector")
	count := int(binary.LittleEndian.Uint32(data[squadsMemberCountOffset:]))
	require.LessOrEqual(t, count, (len(data)-squadsFirstMemberOffset)/squadsMemberSize)
	return count
}

// forkSquadsMember returns the bytes of one member inside a Multisig account.
func forkSquadsMember(data []byte, index int) []byte {
	start := squadsFirstMemberOffset + index*squadsMemberSize
	return data[start : start+squadsMemberSize]
}

func forkSquadsMemberKey(index int) solana.PrivateKey {
	// These deterministic keys sign only against the isolated validator.
	seed := sha256.Sum256(fmt.Appendf(nil, "OnRe CCIP fork Squads member %d", index))
	return solana.PrivateKey(ed25519.NewKeyFromSeed(seed[:]))
}

// forkAccount replaces the production members with test keys and removes the time lock.
func (s forkSquad) forkAccount(t *testing.T, data []byte) []byte {
	t.Helper()
	vault, _, err := solana.FindProgramAddress([][]byte{[]byte("multisig"), s.multisig[:], []byte("vault"), {squadsDefaultVault}}, squadsProgram)
	require.NoError(t, err)
	require.Equal(t, s.vault, vault)
	count := s.memberCount(t, data, s.timeLock)
	// Preserve each member's permissions and sort by public key for Squads' binary search.
	members := make([][squadsMemberSize]byte, count)
	for i := range members {
		key := forkSquadsMemberKey(i).PublicKey()
		copy(members[i][:], key[:])
		members[i][squadsMemberPermissionByte] = forkSquadsMember(data, i)[squadsMemberPermissionByte]
	}
	slices.SortFunc(members, func(a, b [squadsMemberSize]byte) int {
		return bytes.Compare(a[:solana.PublicKeyLength], b[:solana.PublicKeyLength])
	})
	fork := bytes.Clone(data)
	binary.LittleEndian.PutUint32(fork[squadsTimeLockOffset:], 0)
	for i, member := range members {
		copy(forkSquadsMember(fork, i), member[:])
	}
	return fork
}

func forkSquadsInstruction(name string, args []byte, metas ...*solana.AccountMeta) solana.Instruction {
	return solana.NewInstruction(squadsProgram, metas, append(anchorDiscriminator("global:"+name), args...))
}

// forkVaultMessage compiles instructions into the message that Squads stores and later
// executes as the vault, and the accounts its execution needs.
func forkVaultMessage(t *testing.T, vault solana.PublicKey, ixs []solana.Instruction, tables forkLookupTables) ([]byte, solana.AccountMetaSlice) {
	t.Helper()
	tx, err := solana.NewTransaction(cloneInstructions(t, ixs), solana.Hash{}, solana.TransactionPayer(vault), solana.TransactionAddressTables(tables))
	require.NoError(t, err)
	data := encodeForkVaultMessage(t, tx.Message)

	// Squads receives the lookup table accounts first, followed by the resolved keys.
	remaining := make(solana.AccountMetaSlice, 0, len(tx.Message.AccountKeys)+len(tx.Message.AddressTableLookups))
	for _, lookup := range tx.Message.AddressTableLookups {
		remaining = append(remaining, solana.Meta(lookup.AccountKey))
	}
	metas, err := tx.Message.AccountMetaList()
	require.NoError(t, err)
	for _, meta := range metas {
		meta.IsSigner = false // Squads signs for the vault inside the outer transaction.
	}
	return data, append(remaining, metas...)
}

// cloneInstructions protects the originals from the transaction compiler, which promotes
// duplicate metas and marks its payer writable.
func cloneInstructions(t *testing.T, ixs []solana.Instruction) []solana.Instruction {
	t.Helper()
	cloned := make([]solana.Instruction, len(ixs))
	for i, ix := range ixs {
		data, err := ix.Data()
		require.NoError(t, err)
		accounts := make(solana.AccountMetaSlice, len(ix.Accounts()))
		for j, meta := range ix.Accounts() {
			clonedMeta := *meta
			accounts[j] = &clonedMeta
		}
		cloned[i] = solana.NewInstruction(ix.ProgramID(), accounts, data)
	}
	return cloned
}

// encodeForkVaultMessage encodes Squads' TransactionMessage: a Solana message without a
// blockhash, whose vectors have u8 lengths except for the u16 length of instruction data.
func encodeForkVaultMessage(t *testing.T, message solana.Message) []byte {
	t.Helper()
	header := message.Header
	require.Equal(t, uint8(1), header.NumRequiredSignatures, "the vault must be the only signer")
	keys := message.AccountKeys
	require.LessOrEqual(t, len(keys), math.MaxUint8)
	require.LessOrEqual(t, len(message.Instructions), math.MaxUint8)
	require.LessOrEqual(t, len(message.AddressTableLookups), math.MaxUint8)
	writableSigners := header.NumRequiredSignatures - header.NumReadonlySignedAccounts
	writableOthers := len(keys) - int(header.NumRequiredSignatures) - int(header.NumReadonlyUnsignedAccounts)
	data := []byte{header.NumRequiredSignatures, writableSigners, byte(writableOthers), byte(len(keys))}
	for _, key := range keys {
		data = append(data, key[:]...)
	}
	data = append(data, byte(len(message.Instructions)))
	for _, ix := range message.Instructions {
		require.LessOrEqual(t, ix.ProgramIDIndex, uint16(math.MaxUint8))
		require.LessOrEqual(t, len(ix.Accounts), math.MaxUint8)
		require.LessOrEqual(t, len(ix.Data), math.MaxUint16)
		data = append(data, byte(ix.ProgramIDIndex), byte(len(ix.Accounts)))
		for _, index := range ix.Accounts {
			require.LessOrEqual(t, index, uint16(math.MaxUint8))
			data = append(data, byte(index))
		}
		data = binary.LittleEndian.AppendUint16(data, uint16(len(ix.Data)))
		data = append(data, ix.Data...)
	}
	data = append(data, byte(len(message.AddressTableLookups)))
	for _, lookup := range message.AddressTableLookups {
		require.LessOrEqual(t, len(lookup.WritableIndexes), math.MaxUint8)
		require.LessOrEqual(t, len(lookup.ReadonlyIndexes), math.MaxUint8)
		data = append(data, lookup.AccountKey[:]...)
		data = append(data, byte(len(lookup.WritableIndexes)))
		data = append(data, lookup.WritableIndexes...)
		data = append(data, byte(len(lookup.ReadonlyIndexes)))
		data = append(data, lookup.ReadonlyIndexes...)
	}
	return data
}

type forkLookupTables = map[solana.PublicKey]solana.PublicKeySlice

// forkVaultProposal is one Squads vault transaction with its proposal. The first voter
// creates and executes it.
type forkVaultProposal struct {
	onreReader
	squad                 forkSquad
	label                 string // Names the proposal in logs and failures.
	voters                []solana.PrivateKey
	index                 uint64
	transaction, proposal solana.PublicKey
}

// forkProposal has the squad's vault execute ixs in one transaction, through the same create,
// approve and execute steps as in production.
func forkProposal(t *testing.T, env *testutils.TestEnv, squad forkSquad, label string, ixs []solana.Instruction) {
	t.Helper()
	p := newForkVaultProposal(t, env, squad, label)
	create, execute, tables := p.build(ixs)

	p.fundVault()
	p.send("create vault transaction", []solana.Instruction{create}, nil, p.voters[0])
	p.send("propose and approve twice", []solana.Instruction{p.propose(), p.approve(p.voters[0]), p.approve(p.voters[1])}, nil, p.voters[:2]...)
	for i, voter := range p.voters[2:] {
		p.assertStatus(squadsProposalActive)
		p.send(fmt.Sprintf("approve vote %d", i+3), []solana.Instruction{p.approve(voter)}, nil, voter)
	}
	p.assertStatus(squadsProposalApproved)
	p.send("execute", execute, tables, p.voters[0])
	p.assertStatus(squadsProposalExecuted)
}

// newForkVaultProposal takes the multisig's next transaction index and enough voters to
// reach the threshold.
func newForkVaultProposal(t *testing.T, env *testutils.TestEnv, squad forkSquad, label string) *forkVaultProposal {
	t.Helper()
	p := &forkVaultProposal{onreReader: onreReader{t: t, ctx: env.Ctx(), client: env.Client}, squad: squad, label: label}
	multisig := p.readSquadsAccount(squad.multisig)
	p.voters = squad.forkVoters(t, multisig)
	p.index = binary.LittleEndian.Uint64(multisig[squadsTransactionIndexOffset:]) + 1

	seeds := [][]byte{[]byte("multisig"), squad.multisig[:], []byte("transaction"), p.indexBytes()}
	var err error
	p.transaction, _, err = solana.FindProgramAddress(seeds, squadsProgram)
	require.NoError(t, err)
	p.proposal, _, err = solana.FindProgramAddress(append(seeds, []byte("proposal")), squadsProgram)
	require.NoError(t, err)
	return p
}

// forkVoters returns the test keys of the first members that may initiate, vote and execute.
func (s forkSquad) forkVoters(t *testing.T, multisig []byte) []solana.PrivateKey {
	t.Helper()
	count := s.memberCount(t, multisig, 0)
	keys := make(map[solana.PublicKey]solana.PrivateKey, count)
	for i := range count {
		key := forkSquadsMemberKey(i)
		keys[key.PublicKey()] = key
	}
	var voters []solana.PrivateKey
	for i := range count {
		member := forkSquadsMember(multisig, i)
		key := keys[solana.PublicKey(member[:solana.PublicKeyLength])]
		require.NotNil(t, key, "expected the fork's test-only Squads keys")
		if member[squadsMemberPermissionByte] == squadsAllPermissions && len(voters) < s.threshold {
			voters = append(voters, key)
		}
	}
	require.Len(t, voters, s.threshold)
	return voters
}

func (p *forkVaultProposal) readSquadsAccount(address solana.PublicKey) []byte {
	p.t.Helper()
	account, err := p.client.GetAccountInfoWithOpts(p.ctx, address, &rpc.GetAccountInfoOpts{Commitment: config.DefaultCommitment})
	require.NoError(p.t, err, "%s: reading Squads account %s", p.label, address)
	require.Equal(p.t, squadsProgram, account.Value.Owner)
	return account.Value.Data.GetBinary()
}

func (p *forkVaultProposal) indexBytes() []byte {
	return binary.LittleEndian.AppendUint64(nil, p.index)
}

func (p *forkVaultProposal) creator() solana.PublicKey { return p.voters[0].PublicKey() }

// build returns the create instruction, the execute transaction and the lookup tables that
// both need when ixs do not fit into a packet without them.
func (p *forkVaultProposal) build(ixs []solana.Instruction) (create solana.Instruction, execute []solana.Instruction, tables forkLookupTables) {
	p.t.Helper()
	create, execute = p.compile(ixs, nil)
	if p.packetSize([]solana.Instruction{create}, nil) > common.MaxSolanaTxSize || p.packetSize(execute, nil) > common.MaxSolanaTxSize {
		tables = p.createLookupTable(ixs)
		create, execute = p.compile(ixs, tables)
	}
	require.LessOrEqual(p.t, p.packetSize([]solana.Instruction{create}, nil), common.MaxSolanaTxSize, "%s: Squads create packet", p.label)
	require.LessOrEqual(p.t, p.packetSize(execute, tables), common.MaxSolanaTxSize, "%s: Squads execute packet", p.label)
	return create, execute, tables
}

func (p *forkVaultProposal) compile(ixs []solana.Instruction, tables forkLookupTables) (create solana.Instruction, execute []solana.Instruction) {
	p.t.Helper()
	message, remaining := forkVaultMessage(p.t, p.squad.vault, ixs, tables)
	noEphemeralSigners := byte(0)
	args := binary.LittleEndian.AppendUint32([]byte{squadsDefaultVault, noEphemeralSigners}, uint32(len(message)))
	args = append(append(args, message...), squadsNoMemo...)
	create = forkSquadsInstruction("vault_transaction_create", args,
		solana.Meta(p.squad.multisig).WRITE(), solana.Meta(p.transaction).WRITE(),
		solana.Meta(p.creator()).SIGNER(), solana.Meta(testutils.Admin.PublicKey()).SIGNER().WRITE(), solana.Meta(solana.SystemProgramID))

	compute, err := computebudget.NewSetComputeUnitLimitInstruction(squadsExecuteComputeUnits).ValidateAndBuild()
	require.NoError(p.t, err)
	accounts := solana.AccountMetaSlice{
		solana.Meta(p.squad.multisig), solana.Meta(p.proposal).WRITE(), solana.Meta(p.transaction), solana.Meta(p.creator()).SIGNER(),
	}
	return create, []solana.Instruction{compute, forkSquadsInstruction("vault_transaction_execute", nil, append(accounts, remaining...)...)}
}

func (p *forkVaultProposal) packetSize(ixs []solana.Instruction, tables forkLookupTables) int {
	p.t.Helper()
	tx, err := solana.NewTransaction(ixs, solana.Hash{}, solana.TransactionPayer(testutils.Admin.PublicKey()), solana.TransactionAddressTables(tables))
	require.NoError(p.t, err, p.label)
	wire, err := tx.MarshalBinary()
	require.NoError(p.t, err, p.label)
	return len(wire)
}

func (p *forkVaultProposal) createLookupTable(ixs []solana.Instruction) forkLookupTables {
	p.t.Helper()
	var entries solana.PublicKeySlice
	for _, ix := range ixs {
		for _, meta := range ix.Accounts() {
			if meta.PublicKey != p.squad.vault && !meta.IsSigner {
				entries.UniqueAppend(meta.PublicKey)
			}
		}
	}
	table, err := common.SetupLookupTable(p.ctx, p.client, testutils.Admin, entries)
	require.NoError(p.t, err, "%s: Squads lookup table", p.label)
	return forkLookupTables{table: entries}
}

func (p *forkVaultProposal) fundVault() {
	p.t.Helper()
	balance, err := p.client.GetBalance(p.ctx, p.squad.vault, config.DefaultCommitment)
	require.NoError(p.t, err)
	if balance.Value < squadsVaultFunding {
		transfer := system.NewTransferInstruction(squadsVaultFunding-balance.Value, testutils.Admin.PublicKey(), p.squad.vault).Build()
		p.send("fund vault", []solana.Instruction{transfer}, nil)
	}
}

func (p *forkVaultProposal) propose() solana.Instruction {
	return forkSquadsInstruction("proposal_create", append(p.indexBytes(), squadsNotDraft), solana.Meta(p.squad.multisig),
		solana.Meta(p.proposal).WRITE(), solana.Meta(p.creator()).SIGNER(), solana.Meta(testutils.Admin.PublicKey()).SIGNER().WRITE(), solana.Meta(solana.SystemProgramID))
}

func (p *forkVaultProposal) approve(voter solana.PrivateKey) solana.Instruction {
	return forkSquadsInstruction("proposal_approve", squadsNoMemo, solana.Meta(p.squad.multisig),
		solana.Meta(voter.PublicKey()).SIGNER().WRITE(), solana.Meta(p.proposal).WRITE())
}

// send fails before submitting a transaction that is too large for the network.
func (p *forkVaultProposal) send(step string, ixs []solana.Instruction, tables forkLookupTables, signers ...solana.PrivateKey) {
	p.t.Helper()
	size := 0
	packetLimit := func(tx *solana.Transaction, _ map[solana.PublicKey]solana.PrivateKey) error {
		wire, err := tx.MarshalBinary() // Includes placeholders for all required signatures.
		if err != nil {
			return err
		}
		size = len(wire)
		if size > common.MaxSolanaTxSize {
			return fmt.Errorf("packet is %d bytes, maximum %d", size, common.MaxSolanaTxSize)
		}
		return nil
	}
	_, err := common.SendAndConfirmWithLookupTables(p.ctx, p.client, ixs, testutils.Admin, config.DefaultCommitment, tables, common.AddSigners(signers...), packetLimit)
	require.NoError(p.t, err, "%s: %s", p.label, step)
	p.t.Logf("%s: Squads %s (%d bytes)", p.label, step, size)
}

func (p *forkVaultProposal) assertStatus(status byte) {
	p.t.Helper()
	data := p.readSquadsAccount(p.proposal)
	require.Greater(p.t, len(data), squadsProposalStatusOffset)
	require.Equal(p.t, status, data[squadsProposalStatusOffset], "%s: proposal %d status", p.label, p.index)
}

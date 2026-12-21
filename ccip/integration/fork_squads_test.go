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

var (
	forkSquadsProgram   = solana.MustPublicKeyFromBase58("SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf")
	forkSquadsMultisig  = solana.MustPublicKeyFromBase58("922xY8imV8NC1FXbaR9VFtNZV7RxQiq19gC42fQG5AfR")
	forkSquadsBossVault = solana.MustPublicKeyFromBase58("45YnzauhsBM8CpUz96Djf8UG5vqq2Dua62wuW9H3jaJ5")
)

// Squads v4 account offsets match the Borsh layout in mainnet_fork/squads.rs.
const (
	squadsThresholdOffset      = 72
	squadsTimeLockOffset       = 74
	squadsTransactionIndex     = 78
	squadsRentCollectorOffset  = 94
	squadsMemberCountOffset    = 96
	squadsFirstMemberOffset    = 100
	squadsMemberSize           = 33
	squadsThreshold            = 3
	squadsAllPermissions       = 7 // Initiate, vote, execute.
	squadsProposalStatusOffset = 48
	squadsProposalActive       = 1
	squadsProposalApproved     = 3
	squadsProposalExecuted     = 5
)

func forkBoss() solana.PublicKey { return forkSquadsBossVault }

func forkSquadsMemberCount(t *testing.T, data []byte) int {
	t.Helper()
	require.GreaterOrEqual(t, len(data), squadsFirstMemberOffset)
	discriminator := sha256.Sum256([]byte("account:Multisig"))
	require.Equal(t, discriminator[:8], data[:8])
	require.Equal(t, uint16(squadsThreshold), binary.LittleEndian.Uint16(data[squadsThresholdOffset:]))
	require.Zero(t, binary.LittleEndian.Uint32(data[squadsTimeLockOffset:]))
	require.Zero(t, data[squadsRentCollectorOffset], "expected a multisig with no rent collector")
	count := int(binary.LittleEndian.Uint32(data[squadsMemberCountOffset:]))
	require.LessOrEqual(t, count, (len(data)-squadsFirstMemberOffset)/squadsMemberSize)
	return count
}

func forkSquadsMemberKey(index int) solana.PrivateKey {
	// These deterministic keys sign only against the isolated validator.
	seed := sha256.Sum256(fmt.Appendf(nil, "OnRe CCIP fork Squads member %d", index))
	return solana.PrivateKey(ed25519.NewKeyFromSeed(seed[:]))
}

func forkSquadsAccount(t *testing.T, data []byte) []byte {
	t.Helper()
	count := forkSquadsMemberCount(t, data)
	// Preserve each member's permissions and sort by public key for Squads' binary search.
	members := make([][squadsMemberSize]byte, count)
	for i := range members {
		key := forkSquadsMemberKey(i).PublicKey()
		copy(members[i][:32], key[:])
		members[i][32] = data[squadsFirstMemberOffset+i*squadsMemberSize+32]
	}
	slices.SortFunc(members, func(a, b [squadsMemberSize]byte) int {
		return bytes.Compare(a[:32], b[:32])
	})
	fork := bytes.Clone(data)
	for i, member := range members {
		copy(fork[squadsFirstMemberOffset+i*squadsMemberSize:], member[:])
	}
	return fork
}

func forkSquadsInstruction(name string, args []byte, metas ...*solana.AccountMeta) solana.Instruction {
	discriminator := sha256.Sum256([]byte("global:" + name))
	return solana.NewInstruction(forkSquadsProgram, metas, append(discriminator[:8:8], args...))
}

func forkVaultMessage(t *testing.T, ixs []solana.Instruction, tables map[solana.PublicKey]solana.PublicKeySlice) ([]byte, solana.AccountMetaSlice) {
	t.Helper()
	// The compiler promotes duplicate metas and marks its payer writable. Compile copies.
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
	tx, err := solana.NewTransaction(cloned, solana.Hash{}, solana.TransactionPayer(forkBoss()), solana.TransactionAddressTables(tables))
	require.NoError(t, err)
	message := tx.Message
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
	remaining := make(solana.AccountMetaSlice, 0, len(keys)+len(message.AddressTableLookups))
	for _, lookup := range message.AddressTableLookups {
		require.LessOrEqual(t, len(lookup.WritableIndexes), math.MaxUint8)
		require.LessOrEqual(t, len(lookup.ReadonlyIndexes), math.MaxUint8)
		data = append(data, lookup.AccountKey[:]...)
		data = append(data, byte(len(lookup.WritableIndexes)))
		data = append(data, lookup.WritableIndexes...)
		data = append(data, byte(len(lookup.ReadonlyIndexes)))
		data = append(data, lookup.ReadonlyIndexes...)
		remaining = append(remaining, solana.Meta(lookup.AccountKey))
	}
	// Squads receives the lookup table accounts first, followed by the resolved keys.
	metas, err := message.AccountMetaList()
	require.NoError(t, err)
	for _, meta := range metas {
		meta.IsSigner = false // Squads signs for the vault inside the outer transaction.
	}
	return data, append(remaining, metas...)
}

func forkProposal(t *testing.T, env *testutils.TestEnv, label string, ixs []solana.Instruction) {
	t.Helper()
	ctx, client := env.Ctx(), env.Client
	admin := testutils.Admin
	payer := admin.PublicKey()
	commitment := config.DefaultCommitment
	read := func(address solana.PublicKey) []byte {
		t.Helper()
		account, err := client.GetAccountInfoWithOpts(ctx, address, &rpc.GetAccountInfoOpts{Commitment: commitment})
		require.NoError(t, err, "%s: reading Squads account %s", label, address)
		require.Equal(t, forkSquadsProgram, account.Value.Owner)
		return account.Value.Data.GetBinary()
	}
	data := read(forkSquadsMultisig)
	count := forkSquadsMemberCount(t, data)
	keys := make(map[solana.PublicKey]solana.PrivateKey, count)
	for i := range count {
		key := forkSquadsMemberKey(i)
		keys[key.PublicKey()] = key
	}
	var voters []solana.PrivateKey
	for i := range count {
		start := squadsFirstMemberOffset + i*squadsMemberSize
		member := data[start : start+squadsMemberSize]
		key := keys[solana.PublicKey(member[:32])]
		require.NotNil(t, key, "expected the fork's test-only Squads keys")
		if member[32] == squadsAllPermissions && len(voters) < squadsThreshold {
			voters = append(voters, key)
		}
	}
	require.Len(t, voters, squadsThreshold)
	creator := voters[0].PublicKey()
	index := binary.LittleEndian.Uint64(data[squadsTransactionIndex:]) + 1
	indexBytes := binary.LittleEndian.AppendUint64(nil, index)
	seeds := [][]byte{[]byte("multisig"), forkSquadsMultisig[:], []byte("transaction"), indexBytes}
	transaction, _, err := solana.FindProgramAddress(seeds, forkSquadsProgram)
	require.NoError(t, err)
	proposal, _, err := solana.FindProgramAddress(append(seeds, []byte("proposal")), forkSquadsProgram)
	require.NoError(t, err)
	compute, err := computebudget.NewSetComputeUnitLimitInstruction(1_400_000).ValidateAndBuild()
	require.NoError(t, err)

	build := func(tables map[solana.PublicKey]solana.PublicKeySlice) (solana.Instruction, []solana.Instruction) {
		message, remaining := forkVaultMessage(t, ixs, tables)
		args := binary.LittleEndian.AppendUint32([]byte{0, 0}, uint32(len(message))) // vault 0, no ephemeral signers
		args = append(append(args, message...), 0)                                   // no memo
		create := forkSquadsInstruction("vault_transaction_create", args,
			solana.Meta(forkSquadsMultisig).WRITE(), solana.Meta(transaction).WRITE(),
			solana.Meta(creator).SIGNER(), solana.Meta(payer).SIGNER().WRITE(), solana.Meta(solana.SystemProgramID))
		executeAccounts := solana.AccountMetaSlice{
			solana.Meta(forkSquadsMultisig), solana.Meta(proposal).WRITE(), solana.Meta(transaction), solana.Meta(creator).SIGNER(),
		}
		execute := forkSquadsInstruction("vault_transaction_execute", nil, append(executeAccounts, remaining...)...)
		return create, []solana.Instruction{compute, execute}
	}
	packetSize := func(ixs []solana.Instruction, tables map[solana.PublicKey]solana.PublicKeySlice) int {
		tx, err := solana.NewTransaction(ixs, solana.Hash{}, solana.TransactionPayer(payer), solana.TransactionAddressTables(tables))
		require.NoError(t, err, label)
		wire, err := tx.MarshalBinary()
		require.NoError(t, err, label)
		return len(wire)
	}
	var tables map[solana.PublicKey]solana.PublicKeySlice
	create, execute := build(nil)
	if packetSize([]solana.Instruction{create}, nil) > common.MaxSolanaTxSize || packetSize(execute, nil) > common.MaxSolanaTxSize {
		var entries solana.PublicKeySlice
		for _, ix := range ixs {
			for _, meta := range ix.Accounts() {
				if meta.PublicKey != forkBoss() && !meta.IsSigner {
					entries.UniqueAppend(meta.PublicKey)
				}
			}
		}
		table, err := common.SetupLookupTable(ctx, client, admin, entries)
		require.NoError(t, err, "%s: Squads lookup table", label)
		tables = map[solana.PublicKey]solana.PublicKeySlice{table: entries}
		create, execute = build(tables)
	}
	require.LessOrEqual(t, packetSize([]solana.Instruction{create}, nil), common.MaxSolanaTxSize, "%s: Squads create packet", label)
	require.LessOrEqual(t, packetSize(execute, tables), common.MaxSolanaTxSize, "%s: Squads execute packet", label)

	send := func(step string, ixs []solana.Instruction, tables map[solana.PublicKey]solana.PublicKeySlice, signers ...solana.PrivateKey) {
		t.Helper()
		size := 0
		packetLimit := func(tx *solana.Transaction, _ map[solana.PublicKey]solana.PrivateKey) error {
			wire, err := tx.MarshalBinary() // includes placeholders for all required signatures
			if err != nil {
				return err
			}
			size = len(wire)
			if size > common.MaxSolanaTxSize {
				return fmt.Errorf("packet is %d bytes, maximum %d", size, common.MaxSolanaTxSize)
			}
			return nil
		}
		_, err := common.SendAndConfirmWithLookupTables(ctx, client, ixs, admin, commitment, tables, common.AddSigners(signers...), packetLimit)
		require.NoError(t, err, "%s: %s", label, step)
		t.Logf("%s: Squads %s (%d bytes)", label, step, size)
	}
	const vaultFunding = uint64(solana.LAMPORTS_PER_SOL)
	balance, err := client.GetBalance(ctx, forkBoss(), commitment)
	require.NoError(t, err)
	if balance.Value < vaultFunding {
		transfer := system.NewTransferInstruction(vaultFunding-balance.Value, payer, forkBoss()).Build()
		send("fund vault", []solana.Instruction{transfer}, nil)
	}
	send("create vault transaction", []solana.Instruction{create}, nil, voters[0])
	propose := forkSquadsInstruction("proposal_create", append(indexBytes, 0), solana.Meta(forkSquadsMultisig),
		solana.Meta(proposal).WRITE(), solana.Meta(creator).SIGNER(), solana.Meta(payer).SIGNER().WRITE(), solana.Meta(solana.SystemProgramID))
	approve := func(key solana.PrivateKey) solana.Instruction {
		return forkSquadsInstruction("proposal_approve", []byte{0}, solana.Meta(forkSquadsMultisig),
			solana.Meta(key.PublicKey()).SIGNER().WRITE(), solana.Meta(proposal).WRITE())
	}
	assertStatus := func(status byte) {
		t.Helper()
		data := read(proposal)
		require.Greater(t, len(data), squadsProposalStatusOffset)
		require.Equal(t, status, data[squadsProposalStatusOffset], "%s: proposal %d status", label, index)
	}
	send("propose and approve twice", []solana.Instruction{propose, approve(voters[0]), approve(voters[1])}, nil, voters[:2]...)
	assertStatus(squadsProposalActive)
	send("approve third vote", []solana.Instruction{approve(voters[2])}, nil, voters[2])
	assertStatus(squadsProposalApproved)
	send("execute", execute, tables, voters[0])
	assertStatus(squadsProposalExecuted)
}

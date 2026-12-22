package contracts

import (
	bin "github.com/gagliardetto/binary"
	"github.com/gagliardetto/solana-go"
)

// The types below mirror accounts that only the mainnet fork reads, on top of the shared ones
// in onre_fixture_test.go. Each stops after the last field the migration checks. Borsh decoding
// ignores the bytes that follow.

const onreMaxAdmins = 20 // MAX_ADMINS (programs/onreapp/src/constants.rs)

// forkOnreState mirrors State (programs/onreapp/src/state.rs) through the BUFFER switch flag.
type forkOnreState struct {
	Boss, ProposedBoss   solana.PublicKey
	Killed               bool
	Mint                 solana.PublicKey
	Admins               [onreMaxAdmins]solana.PublicKey
	Approver1, Approver2 solana.PublicKey
	Bump                 uint8
	MaxSupply            uint64
	Worker               solana.PublicKey
	MaxMintAmount        uint64
	MainOffer            solana.PublicKey
	PerMintBufferActive  bool
}

// forkManagedToken mirrors ManagedTokenConfig (programs/onreapp/src/model/managed_token.rs).
type forkManagedToken struct {
	Mint                                 solana.PublicKey
	Decimals                             uint8
	Enabled                              bool
	MaxSupply, MaxMintAmount             uint64
	Bump                                 uint8
	MarketStats, Multisig, BridgeSettler solana.PublicKey
}

// forkLegacyOffer mirrors Offer (programs/onreapp/src/instructions/offer/offer_state.rs), a
// zero-copy repr(C) account whose fields leave no padding, so Borsh reads it too.
type forkLegacyOffer struct {
	TokenIn, TokenOut              solana.PublicKey
	Vectors                        [onreMaxVectors]onrePricingVector
	FeeBPS                         uint16
	Bump, Approval, Permissionless uint8
	Disabled                       bool
}

// forkLegacyRedemptionOffer mirrors RedemptionOffer
// (programs/onreapp/src/instructions/redemption/redemption_offer_state.rs).
type forkLegacyRedemptionOffer struct {
	Offer, TokenIn, TokenOut solana.PublicKey
	Executed, Requested      bin.Uint128
	FeeBPS                   uint16
	Gap                      uint64
	Bump                     uint8
	VaultTargetBPS           uint16
	Disabled                 bool
}

// forkLegacyBuffer mirrors the singleton BufferState
// (programs/onreapp/src/instructions/buffer/state.rs).
type forkLegacyBuffer struct {
	Mint                                solana.PublicKey
	GrossAPR, PreviousSupply            uint64
	ManagementFeeBPS, PerformanceFeeBPS uint16
	HighWatermark                       uint64
	HighWatermarkEnabled                bool
	LastAccrualTimestamp                int64
}

// forkLegacyExcludedOwners mirrors CirculatingSupplyExcludedAccounts (programs/onreapp/src/state.rs).
type forkLegacyExcludedOwners struct {
	Owners [onreMaxExclusions]solana.PublicKey
}

// forkLegacyExcludedBalance mirrors CirculatingSupplyExcludedBalance (programs/onreapp/src/state.rs).
type forkLegacyExcludedBalance struct {
	Amount uint64
}

// forkSnapshotHeader and forkSnapshotAccount are the packed little-endian records of
// snapshot.bin, as scripts/mainnet-fork/snapshot.ts writes them and the Rust LiteSVM fixture
// reader expects them. Each account's data follows its record.
type forkSnapshotHeader struct {
	Slot      uint64
	Timestamp int64
	Count     uint32
}

type forkSnapshotAccount struct {
	Address, Owner solana.PublicKey
	Lamports       uint64
	Executable     uint8
	DataSize       uint32
}

// forkProgramData mirrors UpgradeableLoaderState::ProgramData of the BPF upgradeable loader,
// up to the program's bytecode. bincode encodes the enum variant as a u32.
type forkProgramData struct {
	Variant      uint32
	Slot         uint64
	HasAuthority uint8
	Authority    solana.PublicKey
}

package contracts

import (
	bin "github.com/gagliardetto/binary"
	"github.com/gagliardetto/solana-go"
)

// The account types below mirror onreapp through the last field the test reads. Borsh decoding
// ignores the bytes that follow. Paths are relative to programs/onreapp/src.

// onrePricingVector mirrors PricingVector (model/pricer.rs) and OfferVector
// (instructions/offer/offer_state.rs), which share one layout.
type onrePricingVector struct {
	StartTime, BaseTime, BasePrice, APR, PriceFixDuration uint64
}

// onrePricer mirrors Pricer (model/pricer.rs).
type onrePricer struct {
	InstanceID   uint64
	Mint         solana.PublicKey
	Denomination uint8
	Vectors      [onreMaxVectors]onrePricingVector
	Enabled      bool
}

// onreMarketStats mirrors MarketStats (state.rs).
type onreMarketStats struct {
	APY, CirculatingSupply, NAV uint64
	NAVAdjustment               int64
	TVL                         uint64
	LastUpdatedAt               int64
	LastUpdatedSlot             uint64
}

// onreBufferSettings mirrors BufferSettings (model/buffer.rs).
type onreBufferSettings struct {
	GrossAPR                            uint64
	ManagementFeeBPS, PerformanceFeeBPS uint16
	HighWatermarkEnabled                bool
}

// onreBufferState mirrors ManagedTokenBufferState (model/buffer.rs), whose settings fields
// follow each other in the order of BufferSettings.
type onreBufferState struct {
	Mint, ReserveVault, ManagementVault, PerformanceVault solana.PublicKey
	PreviousSupply, HighWatermark                         uint64
	LastAccrualTimestamp                                  int64
	Settings                                              onreBufferSettings
}

// onreSupplyExclusions mirrors ManagedTokenSupplyExclusions (model/supply_exclusions.rs).
type onreSupplyExclusions struct {
	Mint          solana.PublicKey
	TokenAccounts [onreMaxExclusions]solana.PublicKey
	Count         uint8
	Amount        uint64
}

// forkOnreState mirrors State (state.rs) through the BUFFER switch flag.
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

// forkManagedToken mirrors ManagedTokenConfig (model/managed_token.rs).
type forkManagedToken struct {
	Mint                                 solana.PublicKey
	Decimals                             uint8
	Enabled                              bool
	MaxSupply, MaxMintAmount             uint64
	Bump                                 uint8
	MarketStats, Multisig, BridgeSettler solana.PublicKey
}

// forkLegacyOffer mirrors Offer (instructions/offer/offer_state.rs), a zero-copy repr(C)
// account whose fields leave no padding, so Borsh reads it too.
type forkLegacyOffer struct {
	TokenIn, TokenOut              solana.PublicKey
	Vectors                        [onreMaxVectors]onrePricingVector
	FeeBPS                         uint16
	Bump, Approval, Permissionless uint8
	Disabled                       bool
}

// forkLegacyRedemptionOffer mirrors RedemptionOffer
// (instructions/redemption/redemption_offer_state.rs).
type forkLegacyRedemptionOffer struct {
	Offer, TokenIn, TokenOut solana.PublicKey
	Executed, Requested      bin.Uint128
	FeeBPS                   uint16
	Gap                      uint64
	Bump                     uint8
	VaultTargetBPS           uint16
	Disabled                 bool
}

// forkLegacyBuffer mirrors the singleton BufferState (instructions/buffer/state.rs).
type forkLegacyBuffer struct {
	Mint                                solana.PublicKey
	GrossAPR, PreviousSupply            uint64
	ManagementFeeBPS, PerformanceFeeBPS uint16
	HighWatermark                       uint64
	HighWatermarkEnabled                bool
	LastAccrualTimestamp                int64
}

// forkLegacyExcludedOwners mirrors CirculatingSupplyExcludedAccounts (state.rs).
type forkLegacyExcludedOwners struct {
	Owners [onreMaxExclusions]solana.PublicKey
}

// forkLegacyExcludedBalance mirrors CirculatingSupplyExcludedBalance (state.rs).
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

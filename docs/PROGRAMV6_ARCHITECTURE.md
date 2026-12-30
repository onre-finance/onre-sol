# programV6 architecture: legacy and modular side by side

One program, one `State`, one ONyc mint. programV6 adds the modular (EVM-aligned)
model next to the legacy one; both run until the legacy offers are retired.
Details: [MODULAR_MODEL.md](MODULAR_MODEL.md), [DOMAIN_MODEL.md](DOMAIN_MODEL.md),
[MODULAR_TRANSITION_CHECKLIST.md](MODULAR_TRANSITION_CHECKLIST.md).

Colours: grey = legacy (old), green = modular (new), blue = shared by both,
orange = changed or added by programV6 to connect the two.

## 1. Whole program

```mermaid
flowchart TB
    classDef old fill:#e5e7eb,stroke:#6b7280,color:#111827
    classDef new fill:#d1fae5,stroke:#059669,color:#064e3b
    classDef shared fill:#dbeafe,stroke:#2563eb,color:#1e3a8a
    classDef bridge fill:#ffedd5,stroke:#ea580c,color:#7c2d12

    subgraph ACTORS["Who calls"]
        direction LR
        User["Users and partners"]
        Boss["Boss (Squads)"]
        Worker["Worker (backend)"]
        Admin["Admins: kill switch"]
        Approver["Approvers: sign approvals"]
    end

    subgraph SHARED["Shared core (unchanged addresses)"]
        State["State: boss, admins, worker, approvers,<br/>kill switch, State caps, main_offer"]
        Flag["State.onyc_per_mint_buffer_active<br/>(new bool, one-way)"]
        MintAuth["mint_authority PDA"]
        Onyc["ONyc mint"]
        Stats["MarketStats singleton<br/>(integrators read NAV, APY, TVL here)"]
        Perm["permissionless-1 intermediary"]
    end

    subgraph LEGACY["Legacy (old) - stays live until retired"]
        direction TB
        LIx["take_offer_v2<br/>take_offer_permissionless_v2<br/>open_swap_buy / open_swap_sell"]
        LRed["create / fulfill / cancel<br/>redemption_request"]
        Offer["Offer: mint pair + 10 vectors + fees"]
        LAmm["PropAmmPairState<br/>(legacy pressure)"]
        RedOffer["RedemptionOffer + RedemptionRequest"]
        LVaults["Offer vault, redemption vault,<br/>ConfigurableVaults (fees, proceeds)"]
        LBuf["BufferState singleton<br/>+ reserve / management / performance vaults"]
        LWork["settle_buffer<br/>refresh_market_stats"]
        LExcl["Legacy excluded balance cache"]
    end

    subgraph MODULAR["Modular (new) - EVM-aligned"]
        direction TB
        MIx["take_offer (one entrypoint,<br/>both directions)"]
        MFul["create / fulfill / cancel<br/>fulfillment_request"]
        OfferCfg["OfferConfig: directed pair,<br/>access + execution mode"]
        Token["ManagedTokenConfig:<br/>per-mint caps, stats selection, mint multisig"]
        Pricer["Pricer (10 vectors)<br/>USD instance 0 = canonical NAV"]
        Quoter["Quoter: Nav or PropAmm"]
        MAmm["PropAmmState<br/>(own pressure)"]
        Fee["FeeConfig"]
        Vaults["VaultConfig: Fee, Proceeds,<br/>Liquidity, Haircut"]
        MBuf["ManagedTokenBufferState (per mint)<br/>+ 3 dedicated vaults"]
        MWork["settle_managed_token_buffer<br/>refresh_managed_token_market_stats"]
        MExcl["ManagedTokenSupplyExclusions"]
        Multisig["SPL mint multisig 1-of-N<br/>(PDA + CCIP pool)"]
    end

    Removed["Removed in programV6:<br/>get_nav, get_apy, get_tvl, get_circulating_supply,<br/>V1 take_offer ABI, take_offer_permissionless"]

    User --> LIx
    User --> LRed
    User --> MIx
    User --> MFul
    Worker --> LRed
    Worker --> LWork
    Worker --> MFul
    Worker --> MWork
    Boss -->|"mint_to"| MintAuth
    Boss -->|"configuration"| Offer
    Boss -->|"configuration"| OfferCfg
    Admin --> State
    Approver -.->|"same ApprovalMessage"| LIx
    Approver -.-> MIx

    LIx --> Offer
    LIx --> LAmm
    LIx --> LVaults
    LIx --> Perm
    LRed --> RedOffer
    LRed --> LVaults
    Offer -->|"NAV from main_offer"| Stats
    LIx -->|"accrue before switch"| LBuf
    LWork --> LBuf
    LWork --> Stats
    LExcl --> Stats

    MIx --> OfferCfg
    MFul --> OfferCfg
    OfferCfg --> Pricer
    OfferCfg --> Quoter
    OfferCfg --> Fee
    OfferCfg --> Vaults
    Quoter --> MAmm
    Fee --> Vaults
    Token --> Pricer
    Token --> MBuf
    Token --> MExcl
    Token -.->|"optional, after switch"| Multisig
    MIx --> Perm
    MWork --> MBuf

    MIx -->|"ONyc before switch"| LBuf
    MIx -->|"ONyc after switch,<br/>every other mint always"| MBuf
    Pricer -->|"NAV from canonical Pricer"| Stats
    MExcl -->|"mirrors ONyc balance from configuration onward"| LExcl
    OfferCfg -.->|"may reuse as custody"| LVaults
    Flag -->|"selects active ONyc BUFFER"| LBuf
    Flag --> MBuf
    LBuf -->|"switch_onyc_buffer_to_per_mint:<br/>APR, fees, watermark"| MBuf

    MintAuth -->|"direct mint / burn"| Onyc
    Multisig -.->|"mint after flip"| Onyc
    State --- Flag

    class LIx,LRed,Offer,LAmm,RedOffer,LVaults,LBuf,LWork,LExcl,Removed old
    class MIx,MFul,OfferCfg,Token,Pricer,Quoter,MAmm,Fee,Vaults,MBuf,MWork,MExcl,Multisig new
    class State,MintAuth,Onyc,Stats,Perm,User,Boss,Worker,Admin,Approver shared
    class Flag bridge
```

## 2. One modular trade

```mermaid
flowchart LR
    classDef new fill:#d1fae5,stroke:#059669,color:#064e3b
    classDef shared fill:#dbeafe,stroke:#2563eb,color:#1e3a8a

    In["take_offer(gross_input,<br/>minimum_out, deadline, approval)"] --> Check["Kill switch, enabled flags,<br/>approval if Permissioned"]
    Check --> Accrue["Accrue the active BUFFER<br/>(canonical Pricer APR and NAV)"]
    Accrue --> Quote["Quote: FeeConfig fee,<br/>Pricer price, Quoter curve"]
    Quote --> Route{"Direction"}
    Route -->|"buy: asset in"| Buy["Fee to Fee vault<br/>net to Proceeds or destination<br/>mint ONyc or pay from source vault"]
    Route -->|"sell: ONyc in"| Sell["Fee to Fee vault<br/>burn ONyc or keep in destination<br/>pay asset from source Liquidity vault"]
    Buy --> Post["Store post-trade supply on BUFFER<br/>refresh MarketStats"]
    Sell --> Post

    class In,Check,Accrue,Quote,Route,Buy,Sell new
    class Post shared
```

## 3. What is live in each transition phase

```mermaid
flowchart LR
    classDef old fill:#e5e7eb,stroke:#6b7280,color:#111827
    classDef new fill:#d1fae5,stroke:#059669,color:#064e3b
    classDef both fill:#dbeafe,stroke:#2563eb,color:#1e3a8a
    classDef risk fill:#ffedd5,stroke:#ea580c,color:#7c2d12

    P0["Today<br/>legacy only"] --> A["A. Upgrade<br/>legacy trades unchanged<br/>getters and V1 ABI gone"]
    A --> B["B. Register ONyc<br/>caps, Pricer, exclusions,<br/>stats, per-mint BUFFER (inactive)"]
    B --> C["C. Side by side<br/>legacy + modular offers<br/>both accrue the legacy BUFFER<br/>every change done twice"]
    C --> D["D. Switch (one Squads tx)<br/>per-mint BUFFER active<br/>legacy vectors deleted<br/>NOT reversible"]
    D --> E["E. Legacy off<br/>modular only<br/>worker on modular jobs"]
    E --> F["F. Optional<br/>CCIP mint multisig"]

    class P0 old
    class A,B,C both
    class D risk
    class E,F new
```

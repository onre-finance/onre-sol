//! Every privileged instruction with a call that its authority can really make, at
//! the checklist stage where it applies. The attack tests use it to show everybody
//! else is rejected; the Squads tests use it to send each call through a proposal.
use super::modular::*;
use super::*;
use onreapp::model::*;

pub const VICTIM: u8 = 10;
pub const ADMIN: u8 = 5;
pub const NEW_BOSS: u8 = 6;
pub const ATTACKER: u8 = 66;
/// 50M of each stablecoin (6 decimals) and 50k ONyc (9 decimals).
pub const FUNDS: u64 = 50_000_000_000_000;

/// A mint nobody has registered or made an offer for, with the program as its mint
/// authority (a copy of the ONyc mint at another address).
pub fn spare_mint() -> Pubkey {
    key(90).pubkey()
}

/// A Pricer besides the token-wide one, with one vector.
pub const SPARE_PRICER: u64 = 5;
/// Id of the victim's pending modular fulfillment request.
pub const PENDING_REQUEST: u64 = 1;
/// Id of the victim's pending legacy redemption request.
pub const PENDING_REDEMPTION: &str = "pending";

/// A world at `stage` with everything the attacks need to aim at: an admin, a
/// proposed boss, a victim and an attacker with funds, pending requests of the
/// victim in both systems, a whitelist entry, and a second Pricer.
pub fn lab(stage: Stage) -> World {
    let mut world = World::at(Stage::Upgraded);
    let boss = world.boss();
    let b = boss.pubkey();
    world.fork.actor(ADMIN);
    world.fork.actor(NEW_BOSS);
    let victim = world.trader(VICTIM, FUNDS);
    world.trader(ATTACKER, FUNDS);
    let onyc = world.fork.svm.get_account(&ONYC).unwrap();
    world.fork.svm.set_account(spare_mint(), onyc).unwrap();
    // The legacy BUFFER accrues and its reserve holds ONyc, as it would in use.
    world.fork.fund(
        &find_reserve_vault_authority_pda().0,
        &ONYC,
        5_000_000_000_000,
    );
    world.boss_each(vec![
        build_add_admin_ix(&b, &key(ADMIN).pubkey()),
        build_propose_boss_ix(&b, &key(NEW_BOSS).pubkey()),
        build_set_buffer_gross_yield_ix(&b, &main_offer(), &ONYC, 250_000),
        build_set_buffer_fee_config_ix(&b, &main_offer(), &ONYC, 100, 1_000, true),
    ]);
    world.fork.must(
        &redeem_create(&victim.pubkey(), &USDC, 4_000_000_000, PENDING_REDEMPTION),
        &[&victim],
    );
    if stage >= Stage::Registered {
        world.advance_to(Stage::Registered);
        let now = world.fork.now() as u64;
        let vector = PricingVector {
            start_time: now,
            base_time: now,
            base_price: 1_500_000_000,
            apr: 0,
            price_fix_duration: 86_400,
        };
        world.boss_each(vec![
            create_pricer(&b, &ONYC, SPARE_PRICER),
            add_pricer_vector(&b, &pricer_at(&ONYC, SPARE_PRICER), vector),
        ]);
    }
    if stage >= Stage::SideBySide {
        world.advance_to(Stage::SideBySide);
        let offer = offers::redeem(&USDC);
        let create = create_request(
            &world.fork,
            &offer,
            &victim.pubkey(),
            PENDING_REQUEST,
            3_000_000_000,
            None,
        );
        world.fork.must_v0(&[create], &[&victim]);
        world.boss_each(vec![
            add_to_whitelist(&b, &offers::buy_whitelisted(&USDC), &victim.pubkey()),
            add_to_whitelist(&b, &offers::buy_whitelisted(&USDC), &key(ATTACKER).pubkey()),
        ]);
    }
    world.advance_to(stage);
    if stage >= Stage::Switched {
        world
            .fork
            .fund(&buffer_vaults(&ONYC)[0], &ONYC, 5_000_000_000_000);
    }
    world.fork.advance(3_600);
    world
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Authority {
    Boss,
    Worker,
    /// The managed token's configured bridge settler, `World::ccip` in the table (the
    /// key standing in for a CCIP pool's signer).
    BridgeSettler,
}

/// One privileged call: built for its real authority, at the stage where it applies.
pub struct Row {
    /// The instruction under test, as named in `lib.rs`.
    pub name: &'static str,
    pub authority: Authority,
    pub stage: Stage,
    /// Brings the world into a state where the real authority's call succeeds.
    pub prepare: Option<fn(&mut World)>,
    pub build: fn(&World) -> Vec<Instruction>,
    /// False for instructions that can only ever run once and already did on
    /// mainnet; for those only the rejection of other signers is checked.
    pub repeatable: bool,
}

pub fn row(
    name: &'static str,
    authority: Authority,
    stage: Stage,
    build: fn(&World) -> Vec<Instruction>,
) -> Row {
    Row {
        name,
        authority,
        stage,
        prepare: None,
        build,
        repeatable: true,
    }
}

impl Row {
    pub fn after(mut self, prepare: fn(&mut World)) -> Self {
        self.prepare = Some(prepare);
        self
    }
    pub fn once(mut self) -> Self {
        self.repeatable = false;
        self
    }
}

thread_local! {
    static BOSS: std::cell::Cell<Pubkey> = std::cell::Cell::new(key(1).pubkey());
}

/// The boss the table builds its instructions for: the test key by default.
pub fn b() -> Pubkey {
    BOSS.with(|boss| boss.get())
}

/// Builds the table's instructions for another boss on this thread, for example a
/// multisig vault.
pub fn build_for_boss(boss: Pubkey) {
    BOSS.with(|current| current.set(boss));
}

pub fn wk() -> Pubkey {
    key(2).pubkey()
}

pub fn victim() -> Pubkey {
    key(VICTIM).pubkey()
}

pub fn future_vector(world: &World) -> PricingVector {
    let start = world.fork.now() as u64 + 500;
    PricingVector {
        start_time: start,
        base_time: start,
        base_price: 1_400_000_000,
        apr: 50_000,
        price_fix_duration: 86_400,
    }
}

pub fn spare_offer(world: &World) -> OfferParts {
    let mut parts = mirror_offers(&world.fork)[1];
    parts.instance = 99;
    parts
}

pub fn give_onyc_mint_authority(world: &mut World, authority: &Pubkey) {
    let mut mint = world.fork.svm.get_account(&ONYC).unwrap();
    mint.data[4..36].copy_from_slice(authority.as_ref());
    world.fork.svm.set_account(ONYC, mint).unwrap();
}

pub fn permission_table() -> Vec<Row> {
    use Authority::{Boss, BridgeSettler, Worker};
    use Stage::{Multisig, Registered, SideBySide, Switched, Upgraded};
    vec![
        // ---- legacy governance
        row("propose_boss", Boss, SideBySide, |_| {
            vec![build_propose_boss_ix(&b(), &key(70).pubkey())]
        }),
        row("add_admin", Boss, SideBySide, |_| {
            vec![build_add_admin_ix(&b(), &key(71).pubkey())]
        }),
        row("remove_admin", Boss, SideBySide, |_| {
            vec![build_remove_admin_ix(&b(), &key(ADMIN).pubkey())]
        }),
        row("clear_admins", Boss, SideBySide, |_| {
            vec![build_clear_admins_ix(&b())]
        }),
        row("add_approver", Boss, SideBySide, |_| {
            vec![build_add_approver_ix(&b(), &key(72).pubkey())]
        }),
        row("remove_approver", Boss, SideBySide, |w| {
            vec![build_remove_approver_ix(&b(), &w.approver.pubkey())]
        }),
        row("set_worker", Boss, SideBySide, |_| {
            vec![build_set_worker_ix(&b(), &key(73).pubkey())]
        }),
        row("set_onyc_mint", Boss, SideBySide, |_| {
            vec![build_set_onyc_mint_ix(&b(), &spare_mint())]
        }),
        row("set_main_offer", Boss, SideBySide, |_| {
            vec![build_set_main_offer_ix(
                &b(),
                &find_offer_pda(&USDG, &ONYC).0,
            )]
        }),
        row("configure_max_supply", Boss, SideBySide, |_| {
            vec![build_configure_max_supply_ix(&b(), u64::MAX / 2)]
        }),
        row("configure_max_mint_amount", Boss, SideBySide, |_| {
            vec![build_configure_max_mint_amount_ix(&b(), 1_000_000_000_000)]
        }),
        row("close_state", Boss, SideBySide, |_| {
            vec![build_close_state_ix(&b())]
        }),
        row("initialize", Boss, SideBySide, |_| {
            vec![build_initialize_ix(&b(), &ONYC)]
        })
        .once(),
        row(
            "initialize_permissionless_authority",
            Boss,
            SideBySide,
            |_| {
                vec![build_initialize_permissionless_authority_ix(
                    &b(),
                    "permissionless-1",
                )]
            },
        )
        .once(),
        // ---- legacy offers
        row("make_offer", Boss, SideBySide, |_| {
            vec![build_make_offer_ix(
                &b(),
                &USDC,
                &spare_mint(),
                0,
                false,
                true,
                &TOKEN_PROGRAM_ID,
            )]
        }),
        row("add_offer_vector", Boss, SideBySide, |w| {
            let start = w.fork.now() as u64 + 500;
            vec![build_add_offer_vector_ix(
                &b(),
                &USDC,
                &ONYC,
                Some(start),
                start,
                1_300_000_000,
                50_000,
                86_400,
            )]
        }),
        row("delete_offer_vector", Boss, SideBySide, |w| {
            let offer = read_offer(&w.fork.svm, &USDG, &ONYC);
            let latest = offer.vectors.iter().map(|v| v.start_time).max().unwrap();
            vec![build_delete_offer_vector_ix(&b(), &USDG, &ONYC, latest)]
        })
        .after(|world| {
            let start = world.fork.now() as u64 + 500;
            world.boss_each(vec![build_add_offer_vector_ix(
                &b(),
                &USDG,
                &ONYC,
                Some(start),
                start,
                1_300_000_000,
                50_000,
                86_400,
            )]);
        }),
        row("delete_all_offer_vectors", Boss, SideBySide, |_| {
            vec![build_delete_all_offer_vectors_ix(&b(), &USDG, &ONYC)]
        }),
        row("update_offer_fee", Boss, SideBySide, |_| {
            vec![build_update_offer_fee_ix(&b(), &USDC, &ONYC, 10)]
        }),
        row("update_offer_permissionless_fee", Boss, SideBySide, |_| {
            vec![build_update_offer_permissionless_fee_ix(
                &b(),
                &USDC,
                &ONYC,
                10,
            )]
        }),
        row("configure_prop_amm", Boss, SideBySide, |_| {
            vec![build_configure_prop_amm_ix(
                &b(),
                &USDG,
                &ONYC,
                true,
                2_000,
                21_000,
            )]
        }),
        row("offer_vault_withdraw", Boss, SideBySide, |_| {
            vec![build_offer_vault_withdraw_ix(
                &b(),
                &ONYC,
                1,
                &TOKEN_PROGRAM_ID,
            )]
        }),
        // ---- legacy redemptions
        row("make_redemption_offer", Boss, SideBySide, |_| {
            vec![build_make_redemption_offer_ix(
                &b(),
                &ONYC,
                &USDT,
                25,
                &TOKEN_PROGRAM_ID,
                &TOKEN_PROGRAM_ID,
            )]
        }),
        row("update_redemption_offer_fee", Boss, SideBySide, |_| {
            vec![build_update_redemption_offer_fee_ix(&b(), &ONYC, &USDC, 30)]
        }),
        row(
            "update_redemption_offer_prop_amm_sell_fee",
            Boss,
            SideBySide,
            |_| {
                vec![build_update_redemption_offer_prop_amm_sell_fee_ix(
                    &b(),
                    &ONYC,
                    &USDG,
                    30,
                )]
            },
        ),
        row(
            "update_redemption_offer_vault_target",
            Boss,
            SideBySide,
            |_| {
                vec![build_update_redemption_offer_vault_target_ix(
                    &b(),
                    &ONYC,
                    &USDC,
                    500,
                )]
            },
        ),
        row("redemption_vault_withdraw", Boss, SideBySide, |_| {
            vec![build_redemption_vault_withdraw_ix(
                &b(),
                &USDG,
                1_000_000,
                &TOKEN_2022_PROGRAM_ID,
            )]
        }),
        row("fulfill_redemption_request", Worker, SideBySide, |_| {
            redeem_fulfill(&wk(), &victim(), &USDC, PENDING_REDEMPTION, 4_000_000_000)
        }),
        // ---- legacy vaults, minting, BUFFER, stats
        row(
            "set_configurable_vault_destination",
            Boss,
            SideBySide,
            |_| {
                vec![build_set_configurable_vault_destination_ix(
                    &b(),
                    &find_offer_fee_vault_pda().0,
                    0,
                    &key(74).pubkey(),
                )]
            },
        ),
        row("transfer_mint_authority_to_boss", Boss, SideBySide, |_| {
            vec![build_transfer_mint_authority_to_boss_ix(
                &b(),
                &ONYC,
                &TOKEN_PROGRAM_ID,
            )]
        }),
        row(
            "transfer_mint_authority_to_program",
            Boss,
            SideBySide,
            |_| {
                vec![build_transfer_mint_authority_to_program_ix(
                    &b(),
                    &ONYC,
                    &TOKEN_PROGRAM_ID,
                )]
            },
        )
        .after(|world| give_onyc_mint_authority(world, &b())),
        row("mint_to", Boss, SideBySide, |w| {
            mint_to(&w.fork, &b(), 1_000_000_000)
        }),
        row("mint_to", Boss, Switched, |w| {
            vec![mint_to_full(&w.fork, &b(), 1_000_000_000, w.multisig)]
        }),
        row("initialize_buffer", Boss, SideBySide, |_| {
            vec![build_initialize_buffer_ix(&b(), &main_offer(), &ONYC)]
        })
        .once(),
        row("settle_buffer", Worker, SideBySide, |_| settle(&wk())),
        row("set_buffer_gross_apr", Boss, SideBySide, |_| {
            vec![build_set_buffer_gross_yield_ix(
                &b(),
                &main_offer(),
                &ONYC,
                300_000,
            )]
        }),
        row("set_buffer_fee_config", Boss, SideBySide, |_| {
            vec![build_set_buffer_fee_config_ix(
                &b(),
                &main_offer(),
                &ONYC,
                200,
                2_000,
                true,
            )]
        }),
        row("burn_for_nav_increase", Boss, SideBySide, |_| {
            vec![build_burn_for_nav_increase_ix(
                &b(),
                &main_offer(),
                &ONYC,
                1_000_000,
            )]
        }),
        row("withdraw_reserve_vault", Boss, SideBySide, |_| {
            vec![build_withdraw_reserve_vault_ix(&b(), &ONYC, 1_000_000_000)]
        }),
        row(
            "set_circulating_supply_excluded_accounts",
            Boss,
            SideBySide,
            |_| {
                vec![build_set_circulating_supply_excluded_accounts_ix(
                    &b(),
                    &[key(75).pubkey()],
                )]
            },
        ),
        // ---- modular: managed token, Pricer, stats, BUFFER
        row("register_managed_token", Boss, SideBySide, |_| {
            vec![register(&b(), &spare_mint())]
        }),
        row("unregister_managed_token", Boss, SideBySide, |_| {
            vec![unregister(&b(), &spare_mint())]
        })
        .after(|world| {
            world.boss_each(vec![
                register(&b(), &spare_mint()),
                set_managed_token_enabled_of(&b(), &spare_mint(), false),
            ])
        }),
        row("set_managed_token_mint_limits", Boss, SideBySide, |_| {
            vec![set_mint_limits(&b(), u64::MAX / 2, 1_000_000_000_000)]
        }),
        row("set_managed_token_enabled", Boss, SideBySide, |_| {
            vec![set_managed_token_enabled(&b(), false)]
        }),
        row("create_pricer", Boss, SideBySide, |_| {
            vec![create_pricer(&b(), &ONYC, 9)]
        }),
        row("add_pricer_vector", Boss, SideBySide, |w| {
            vec![add_pricer_vector(
                &b(),
                &pricer_at(&ONYC, SPARE_PRICER),
                future_vector(w),
            )]
        }),
        row("add_pricer_vector", Boss, Switched, |w| {
            vec![add_pricer_vector(&b(), &pricer(), future_vector(w))]
        }),
        row("delete_pricer_vector", Boss, SideBySide, |w| {
            let address = pricer_at(&ONYC, SPARE_PRICER);
            let vectors = w.fork.read::<Pricer>(&address).vectors;
            let latest = vectors.iter().map(|v| v.start_time).max().unwrap();
            vec![delete_pricer_vector(&b(), &address, latest)]
        })
        .after(|world| {
            let vector = future_vector(world);
            world.boss_each(vec![add_pricer_vector(
                &b(),
                &pricer_at(&ONYC, SPARE_PRICER),
                vector,
            )]);
        }),
        row("delete_all_pricer_vectors", Boss, SideBySide, |_| {
            vec![delete_all_pricer_vectors(
                &b(),
                &pricer_at(&ONYC, SPARE_PRICER),
            )]
        }),
        row("set_pricer_enabled", Boss, SideBySide, |_| {
            vec![set_pricer_enabled(&b(), &pricer(), false)]
        }),
        row("sync_onyc_pricer_from_main_offer", Boss, SideBySide, |_| {
            vec![sync_pricer(&b())]
        }),
        row(
            "set_managed_token_supply_exclusions",
            Boss,
            SideBySide,
            |_| vec![set_exclusions(&b(), &[ata(&victim(), &ONYC)])],
        ),
        row(
            "initialize_managed_token_market_stats",
            Boss,
            SideBySide,
            |_| vec![initialize_per_mint_stats(&b())],
        ),
        row("unset_managed_token_market_stats", Boss, SideBySide, |_| {
            vec![unset_stats(&b())]
        }),
        row("set_managed_token_market_stats", Boss, SideBySide, |_| {
            vec![select_stats(&b(), &legacy_stats())]
        })
        .after(|world| world.boss_each(vec![unset_stats(&b())])),
        row("initialize_managed_token_buffer", Boss, Registered, |_| {
            vec![initialize_buffer_of(&b(), &spare_mint())]
        })
        .after(|world| {
            world.boss_each(vec![
                register(&b(), &spare_mint()),
                create_pricer(&b(), &spare_mint(), 0),
            ])
        }),
        row("switch_onyc_buffer_to_per_mint", Boss, SideBySide, |w| {
            vec![switch_buffer(&b(), w.multisig)]
        }),
        row("settle_managed_token_buffer", Worker, Switched, |w| {
            vec![settle_managed(&w.fork, &wk())]
        }),
        row(
            "settle_managed_token_buffer_for_bridge",
            BridgeSettler,
            Switched,
            |w| {
                vec![settle_managed_for_bridge(
                    &w.fork,
                    &w.ccip.pubkey(),
                    BridgeSupplyChange::Mint(1),
                )]
            },
        )
        .after(|world| {
            let ccip = world.ccip.pubkey();
            world.boss_each(vec![set_bridge_settler(&b(), &ccip)]);
        }),
        row("set_managed_token_bridge_settler", Boss, Switched, |w| {
            vec![set_bridge_settler(&b(), &w.ccip.pubkey())]
        }),
        row("set_managed_token_buffer_settings", Boss, Switched, |w| {
            let settings = BufferSettings {
                gross_apr: 300_000,
                management_fee_basis_points: 10,
                performance_fee_basis_points: 100,
                performance_fee_high_watermark_enabled: false,
            };
            vec![set_buffer_settings(&w.fork, &b(), settings)]
        }),
        row("burn_managed_token_for_nav_increase", Boss, Switched, |w| {
            vec![burn_for_nav(&w.fork, &b(), 1_000_000)]
        }),
        row("enable_managed_token_mint_multisig", Boss, Switched, |w| {
            vec![toggle_multisig(&b(), &w.multisig.unwrap(), true)]
        })
        .after(|world| {
            let multisig = world.multisig.unwrap();
            give_onyc_mint_authority(world, &multisig);
        }),
        row("disable_managed_token_mint_multisig", Boss, Multisig, |w| {
            vec![toggle_multisig(&b(), &w.multisig.unwrap(), false)]
        }),
        // ---- modular: components and offers
        row("create_quoter", Boss, SideBySide, |_| {
            vec![create_quoter_at(&b(), QuoterKind::Nav, 9)]
        }),
        row("set_quoter_enabled", Boss, SideBySide, |_| {
            vec![set_quoter_enabled(&b(), QuoterKind::Nav, false)]
        }),
        row("create_vault_config", Boss, SideBySide, |_| {
            vec![create_vault(
                &b(),
                VaultKind::Fee,
                9,
                &key(ATTACKER).pubkey(),
                0,
                0,
                0,
            )]
        }),
        row("update_vault_config", Boss, SideBySide, |_| {
            vec![update_vault(
                &b(),
                &fee_vault(),
                &key(ATTACKER).pubkey(),
                0,
                0,
                0,
            )]
        }),
        row("create_fee_config", Boss, SideBySide, |_| {
            vec![create_fee_config(&b(), 6, 77, 0)]
        }),
        row("update_fee_config", Boss, SideBySide, |_| {
            vec![update_fee_config(
                &b(),
                &fee_config(fee_instance(6, 0)),
                5,
                0,
            )]
        }),
        row("set_fee_config_enabled", Boss, SideBySide, |_| {
            vec![set_fee_config_enabled(
                &b(),
                &fee_config(fee_instance(6, 0)),
                false,
            )]
        }),
        row("create_prop_amm_state", Boss, SideBySide, |w| {
            let quoter = quoter_at(QuoterKind::PropAmm, 9);
            vec![create_prop_amm_state_for(
                &b(),
                &quoter,
                legacy_prop_amm_config(&w.fork),
            )]
        })
        .after(|world| world.boss_each(vec![create_quoter_at(&b(), QuoterKind::PropAmm, 9)])),
        row("update_prop_amm_config", Boss, SideBySide, |w| {
            let mut config = legacy_prop_amm_config(&w.fork);
            config.curve_peg_haircut_bps = 1;
            vec![update_prop_amm_config(&b(), config)]
        }),
        row("set_prop_amm_cadence_u0_max", Boss, SideBySide, |_| {
            vec![set_prop_amm_cadence_u0_max(&b(), 1_000)]
        }),
        row("create_offer_config", Boss, SideBySide, |w| {
            vec![create_offer(&b(), &spare_offer(w))]
        }),
        row("update_offer_config", Boss, SideBySide, |w| {
            let mut parts = mirror_offers(&w.fork)[1];
            parts.pricer = pricer_at(&ONYC, SPARE_PRICER);
            vec![update_offer(&b(), &parts)]
        }),
        row("set_offer_config_enabled", Boss, SideBySide, |_| {
            vec![set_offer_enabled(&b(), &offers::buy(&USDC), false)]
        }),
        row("set_offer_pressure_state", Boss, SideBySide, |_| {
            vec![set_offer_pressure_state(
                &b(),
                &offers::buy(&USDG),
                QuoterKind::Nav,
                true,
            )]
        }),
        row("add_to_whitelist", Boss, SideBySide, |_| {
            vec![add_to_whitelist(
                &b(),
                &offers::buy_whitelisted(&USDC),
                &key(76).pubkey(),
            )]
        }),
        row("remove_from_whitelist", Boss, SideBySide, |_| {
            vec![remove_from_whitelist(
                &b(),
                &offers::buy_whitelisted(&USDC),
                &victim(),
            )]
        }),
        row("fulfill_fulfillment_request", Worker, SideBySide, |w| {
            vec![fill_request(
                &w.fork,
                &wk(),
                &offers::redeem(&USDC),
                &victim(),
                PENDING_REQUEST,
                remaining_request_input(
                    &w.fork,
                    &offers::redeem(&USDC),
                    &victim(),
                    PENDING_REQUEST,
                ),
                w.multisig,
            )]
        }),
        // Liquidity, BUFFER reserve and Haircut vaults pay out only on the boss's call.
        row("withdraw_vault_config", Boss, SideBySide, |_| {
            vec![withdraw_vault(
                &b(),
                &liquidity_vault(&USDC),
                &USDC,
                &b(),
                1_000_000,
            )]
        }),
        row("initialize_managed_token_buffer", Boss, Upgraded, |_| {
            vec![initialize_buffer(&b())]
        })
        .once(),
    ]
}

/// The same instructions with `from` replaced by `to` wherever it is an account.
pub fn as_signer(instructions: &[Instruction], from: &Pubkey, to: &Pubkey) -> Vec<Instruction> {
    instructions
        .iter()
        .cloned()
        .map(|mut instruction| {
            for meta in &mut instruction.accounts {
                if meta.pubkey == *from {
                    meta.pubkey = *to;
                }
            }
            instruction
        })
        .collect()
}

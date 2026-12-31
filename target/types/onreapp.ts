/**
 * Program IDL in camelCase format in order to be used in JS/TS.
 *
 * Note that this is only a type helper and is not the actual IDL. The original
 * IDL can be found at `target/idl/onreapp.json`.
 */
export type Onreapp = {
  "address": "onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe",
  "metadata": {
    "name": "onreapp",
    "version": "1.0.0",
    "spec": "0.1.0",
    "description": "Created with Anchor"
  },
  "docs": [
    "The main program module for the Onre App.",
    "",
    "This module defines the entry points for all program instructions. It facilitates",
    "creation and management of offers where users provide `token_in` and receive",
    "`token_out`. A key feature is the dynamic pricing model for offers, where the",
    "`token_out` amount for a given `token_in` amount changes over time based on",
    "configured pricing vectors.",
    "",
    "Core functionalities include:",
    "- Making offers with dynamic pricing (`make_offer`).",
    "- Taking modular permissioned NAV offers (`take_offer`) and existing offers",
    "(`take_offer_v2`, `take_offer_permissionless_v2`).",
    "- Managing offer vectors for price control (`add_offer_vector`, `delete_offer_vector`).",
    "- Program state initialization and management (`initialize`, `propose_boss`, `accept_boss`, `add_admin`, `remove_admin`).",
    "- Vault operations for token deposits and withdrawals (`offer_vault_deposit`, `offer_vault_withdraw`).",
    "- Market-stat snapshots (`refresh_market_stats`), read directly from the `MarketStats` PDA.",
    "- Mint authority management (`transfer_mint_authority_to_program`, `transfer_mint_authority_to_boss`).",
    "- Emergency controls (`set_kill_switch`) and approval mechanisms (`add_approver`, `remove_approver`).",
    "",
    "# Dynamic Pricing Model",
    "The price for offers is determined by time-based vectors with APR (Annual Percentage Rate) growth:",
    "- `start_time`: The timestamp when the vector becomes active.",
    "- `base_time`: The timestamp used as the elapsed-time baseline for price growth.",
    "- `base_price`: The price at `base_time` with 9 decimal precision.",
    "- `apr`: Annual percentage rate with scale=6 (e.g., 10_000 = 1%, 1_000_000 = 100%).",
    "- `price_fix_duration`: Duration in seconds for each discrete pricing step.",
    "The price increases over time based on the APR, calculated in discrete intervals.",
    "",
    "# Security",
    "- Access controls are enforced, for example, ensuring only the `boss` can create offers or update critical state.",
    "- PDA (Program Derived Address) accounts are used for offer and token authorities, ensuring ownership.",
    "- Events are emitted for significant actions (e.g., `OfferMadeEvent`, `OfferTakenEvent`) for off-chain traceability."
  ],
  "instructions": [
    {
      "name": "acceptBoss",
      "docs": [
        "Accepts the proposed boss transfer.",
        "",
        "Delegates to `accept_boss::accept_boss` to complete the ownership transfer.",
        "This is the second step in a two-step ownership transfer process.",
        "Only the proposed boss can call this instruction to accept and become the new boss.",
        "Emits a `BossAcceptedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `AcceptBoss`."
      ],
      "discriminator": [
        152,
        63,
        117,
        209,
        67,
        11,
        250,
        242
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the boss and proposed_boss",
            "",
            "Must be mutable to allow boss field modification."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "newBoss",
          "docs": [
            "The proposed new boss account accepting the ownership transfer"
          ],
          "signer": true
        }
      ],
      "args": []
    },
    {
      "name": "addAdmin",
      "docs": [
        "Adds a new admin to the state.",
        "",
        "Delegates to `state_operations::add_admin` to add a new admin to the admin list.",
        "Only the boss can call this instruction to add new admins.",
        "# Arguments",
        "- `ctx`: Context for `AddAdmin`.",
        "- `new_admin`: Public key of the new admin to be added."
      ],
      "discriminator": [
        177,
        236,
        33,
        205,
        124,
        152,
        55,
        186
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the admin list",
            "",
            "Must be mutable to allow admin list modifications and have the",
            "boss account as the authorized signer for admin management."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to add new admins"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newAdmin",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "addApprover",
      "docs": [
        "Adds a trusted authority for approval verification.",
        "",
        "This instruction allows the boss to add an approver to one of the two available",
        "approver slots. If both slots are already filled, the instruction will fail.",
        "",
        "# Arguments",
        "- `ctx`: Context for `AddApprover`.",
        "- `approver`: Public key of the approver to add."
      ],
      "discriminator": [
        213,
        245,
        135,
        79,
        129,
        129,
        22,
        80
      ],
      "accounts": [
        {
          "name": "state",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "approver",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "addOfferVector",
      "docs": [
        "Adds a time vector to an existing offer.",
        "",
        "Delegates to `offer::add_offer_vector`.",
        "Creates a pricing vector for the specified offer. If `start_time` is not supplied,",
        "the vector starts at `max(base_time, current_time)`.",
        "Emits an `OfferVectorAddedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `AddOfferVector`.",
        "- `start_time`: Unix timestamp when the vector becomes active.",
        "- `base_time`: Unix timestamp used as the elapsed-time baseline for price growth.",
        "- `base_price`: Price at the beginning of the vector.",
        "- `apr`: Annual Percentage Rate (APR) (see OfferVector::apr for details).",
        "- `price_fix_duration`: Duration in seconds for each price interval."
      ],
      "discriminator": [
        198,
        139,
        180,
        6,
        156,
        171,
        188,
        61
      ],
      "accounts": [
        {
          "name": "offer",
          "docs": [
            "The offer account to which the pricing vector will be added",
            "",
            "This account is validated as a PDA derived from token mint addresses",
            "and contains the array of pricing vectors for the offer."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint account for offer validation"
          ]
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint account for offer validation"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to add pricing vectors to offers"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "startTime",
          "type": {
            "option": "u64"
          }
        },
        {
          "name": "baseTime",
          "type": "u64"
        },
        {
          "name": "basePrice",
          "type": "u64"
        },
        {
          "name": "apr",
          "type": "u64"
        },
        {
          "name": "priceFixDuration",
          "type": "u64"
        }
      ]
    },
    {
      "name": "addPricerVector",
      "docs": [
        "Appends a Pricer vector after evicting vectors older than the previously",
        "active one (shared rule with legacy offers and EVM); boss only."
      ],
      "discriminator": [
        124,
        225,
        78,
        186,
        87,
        216,
        198,
        154
      ],
      "accounts": [
        {
          "name": "pricer",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "vector",
          "type": {
            "defined": {
              "name": "pricingVector"
            }
          }
        }
      ]
    },
    {
      "name": "addToWhitelist",
      "docs": [
        "Whitelists `user` on a Whitelisted offer by creating its `WhitelistEntry`; boss only."
      ],
      "discriminator": [
        157,
        211,
        52,
        54,
        144,
        81,
        5,
        55
      ],
      "accounts": [
        {
          "name": "offerConfig",
          "docs": [
            "Only Whitelisted offers read entries; on any other offer one would do nothing."
          ]
        },
        {
          "name": "whitelistEntry",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  119,
                  104,
                  105,
                  116,
                  101,
                  108,
                  105,
                  115,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "offerConfig"
              },
              {
                "kind": "arg",
                "path": "user"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "user",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "burnForNavIncrease",
      "docs": [
        "Burns ONyc from the BUFFER reserve vault to preserve NAV after an asset-base adjustment.",
        "",
        "Callable by boss only."
      ],
      "discriminator": [
        8,
        13,
        69,
        178,
        183,
        45,
        102,
        205
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "bufferState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "onycMint",
          "writable": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "offerVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "reserveVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "reserveVaultOnycAccount",
          "writable": true
        },
        {
          "name": "managementFeeVault",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  109,
                  101,
                  110,
                  116,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "managementFeeVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "managementFeeVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "performanceFeeVault",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  112,
                  101,
                  114,
                  102,
                  111,
                  114,
                  109,
                  97,
                  110,
                  99,
                  101,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "performanceFeeVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "performanceFeeVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "assetAdjustmentAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "burnManagedTokenForNavIncrease",
      "docs": [
        "Boss-only burn of per-mint BUFFER reserve tokens that keeps the canonical",
        "NAV after removing `asset_adjustment_amount` from the asset base."
      ],
      "discriminator": [
        242,
        44,
        110,
        199,
        83,
        167,
        47,
        136
      ],
      "accounts": [
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "state",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedMint"
                  }
                ]
              }
            },
            {
              "name": "managedMint",
              "docs": [
                "Program control in the configured direct or multisig mode is checked before accrual."
              ],
              "writable": true
            },
            {
              "name": "mintAuthority",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      105,
                      110,
                      116,
                      95,
                      97,
                      117,
                      116,
                      104,
                      111,
                      114,
                      105,
                      116,
                      121
                    ]
                  }
                ]
              }
            },
            {
              "name": "mintMultisig",
              "docs": [
                "equal it; omitted for direct PDA minting. See `utils::program_minter`."
              ],
              "optional": true
            },
            {
              "name": "tokenProgram"
            },
            {
              "name": "bufferState",
              "docs": [
                "and embedded mint. Standalone operations require initialized state."
              ],
              "writable": true
            },
            {
              "name": "bufferPricer",
              "docs": [
                "Canonical USD instance-zero Pricer driving accrual and reporting valuation."
              ],
              "optional": true
            },
            {
              "name": "reserveToken",
              "writable": true
            },
            {
              "name": "managementToken",
              "writable": true
            },
            {
              "name": "performanceToken",
              "writable": true
            }
          ]
        },
        {
          "name": "boss",
          "signer": true
        },
        {
          "name": "reserveVault",
          "docs": [
            "its reserve ATA; must also equal the reserve vault stored in the BUFFER state."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "bufferAccounts.managedMint",
                "account": "managedBufferAccounts"
              }
            ]
          }
        },
        {
          "name": "marketStats",
          "docs": [
            "ignored otherwise."
          ],
          "writable": true
        },
        {
          "name": "legacyMarketStats",
          "docs": [
            "mint is ONyc and refreshed once it exists; ignored for other mints."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "supplyExclusions",
          "docs": [
            "may be absent except for ONyc."
          ]
        }
      ],
      "args": [
        {
          "name": "assetAdjustmentAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "cancelFulfillmentRequest",
      "docs": [
        "Returns a request's unfilled escrow to its user and closes it. The upfront",
        "fee stays in the fee vault. The user or worker can cancel while killed."
      ],
      "discriminator": [
        66,
        17,
        11,
        224,
        38,
        54,
        21,
        18
      ],
      "accounts": [
        {
          "name": "fulfillmentRequest",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  117,
                  108,
                  102,
                  105,
                  108,
                  108,
                  109,
                  101,
                  110,
                  116,
                  95,
                  114,
                  101,
                  113,
                  117,
                  101,
                  115,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "fulfillmentRequest.offerConfig",
                "account": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "fulfillmentRequest.user",
                "account": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "fulfillmentRequest.requestId",
                "account": "fulfillmentRequest"
              }
            ]
          }
        },
        {
          "name": "offerConfig",
          "docs": [
            "The request's offer, which fixes the escrowed mint. Need not be enabled."
          ],
          "relations": [
            "fulfillmentRequest"
          ]
        },
        {
          "name": "user",
          "writable": true,
          "relations": [
            "fulfillmentRequest"
          ]
        },
        {
          "name": "signer",
          "docs": [
            "The request's user or the worker."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenInMint"
        },
        {
          "name": "escrowTokenIn",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "userTokenIn",
          "docs": [
            "Recreated at the signer's expense if the user closed it."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "cancelRedemptionRequest",
      "docs": [
        "Cancels a redemption request.",
        "",
        "Delegates to `redemption::cancel_redemption_request`.",
        "This instruction cancels an unfulfilled or partially fulfilled redemption request.",
        "The request can be cancelled by the redeemer, worker, or boss. Upon",
        "cancellation, the unfulfilled token_in amount is returned to the redeemer, that",
        "returned amount is subtracted from the redemption offer's requested_redemptions,",
        "and the redemption request account is closed.",
        "Emits a `RedemptionRequestCancelledEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `CancelRedemptionRequest`.",
        "",
        "# Access Control",
        "- Signer must be one of: redeemer, worker, or boss",
        "- Request must have an unfulfilled amount remaining."
      ],
      "discriminator": [
        77,
        155,
        4,
        179,
        114,
        233,
        162,
        45
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing worker and boss authorization."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionOffer",
          "docs": [
            "The redemption offer account"
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenInMint",
                "account": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenOutMint",
                "account": "redemptionOffer"
              }
            ]
          }
        },
        {
          "name": "redemptionRequest",
          "docs": [
            "The redemption request account to cancel",
            "Account is closed after cancellation and rent is returned to the worker."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  114,
                  101,
                  113,
                  117,
                  101,
                  115,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "redemptionRequest.offer",
                "account": "redemptionRequest"
              },
              {
                "kind": "account",
                "path": "redemptionRequest.redeemer",
                "account": "redemptionRequest"
              },
              {
                "kind": "account",
                "path": "redemptionRequest.requestId",
                "account": "redemptionRequest"
              }
            ]
          }
        },
        {
          "name": "signer",
          "docs": [
            "The signer who is cancelling the request",
            "Can be either the redeemer, worker, or boss."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "redeemer",
          "docs": [
            "The redeemer's account (authority for the token account)"
          ]
        },
        {
          "name": "worker",
          "docs": [
            "Worker receives the rent from closing the redemption request."
          ],
          "writable": true
        },
        {
          "name": "redemptionVaultAuthority",
          "docs": [
            "Program-derived authority that controls redemption vault token accounts",
            "",
            "This PDA manages the redemption vault token accounts and enables the program",
            "to return locked tokens when requests are cancelled."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The token mint for token_in (input token)"
          ]
        },
        {
          "name": "vaultTokenAccount",
          "docs": [
            "Redemption vault's token account serving as the source of locked tokens",
            "",
            "Contains the tokens that were locked when the request was created."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "redeemerTokenAccount",
          "docs": [
            "Redeemer's token account serving as the destination for returned tokens",
            "",
            "Receives back the tokens that were locked in the redemption request.",
            "Created if needed in case the redeemer closed their account after locking all tokens."
          ],
          "writable": true
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program interface for transfer operations"
          ]
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        }
      ],
      "args": []
    },
    {
      "name": "clearAdmins",
      "docs": [
        "Clears all admins from the state.",
        "",
        "Delegates to `state_operations::clear_admins` to remove all admins from the admin list.",
        "Only the boss can call this instruction to clear all admins."
      ],
      "discriminator": [
        39,
        200,
        132,
        30,
        196,
        160,
        73,
        55
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the admin list to be cleared",
            "",
            "Must be mutable to allow admin list modifications and have the",
            "boss account as the authorized signer for admin management."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to clear all admin privileges"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "closeState",
      "docs": [
        "Closes the program state account and returns the rent to the boss.",
        "",
        "Delegates to `state_operations::close_state`.",
        "This instruction closes the current main state account, clears its data,",
        "and transfers its rent balance back to the boss. The closed state data",
        "cannot be recovered; the state PDA can be initialized again later.",
        "Only the boss can call this instruction.",
        "Emits a `StateClosedEvent` upon success.",
        "",
        "# Warning",
        "This is a destructive operation for the current state configuration.",
        "Use with extreme caution.",
        "",
        "# Arguments",
        "- `ctx`: Context for `CloseState`."
      ],
      "discriminator": [
        25,
        1,
        184,
        101,
        200,
        245,
        210,
        246
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "The state account to be closed and its rent reclaimed",
            "",
            "This account is validated as a PDA derived from the \"state\" seed.",
            "The account will be closed and its rent transferred to the boss.",
            ""
          ],
          "writable": true
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to close the state and receive rent",
            "",
            "Must match the boss stored in the state account.",
            "This signer will receive the rent from the closed state account."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program required for account closure and rent transfer"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "configureMaxMintAmount",
      "docs": [
        "Configures the maximum amount allowed in one logical program mint operation.",
        "",
        "Setting to 0 removes the cap. BUFFER accrual checks the cap against the",
        "total gross accrual before splitting it across reserve and fee vaults."
      ],
      "discriminator": [
        7,
        197,
        225,
        52,
        209,
        53,
        89,
        172
      ],
      "accounts": [
        {
          "name": "state",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "maxMintAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "configureMaxSupply",
      "docs": [
        "Configures the maximum supply cap for program-controlled minting paths.",
        "",
        "Delegates to `state_operations::configure_max_supply`.",
        "This instruction allows the boss to set or update the maximum supply cap",
        "that restricts program-controlled token minting. Setting to 0 removes the cap.",
        "Emits a `MaxSupplyConfiguredEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `ConfigureMaxSupply`.",
        "- `max_supply`: The maximum supply cap in base units (0 = no cap)."
      ],
      "discriminator": [
        145,
        100,
        133,
        229,
        142,
        59,
        96,
        62
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the max supply configuration",
            "",
            "Must be mutable to allow max supply updates and have the boss account",
            "as the authorized signer for supply cap management."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to configure the max supply"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "maxSupply",
          "type": "u64"
        }
      ]
    },
    {
      "name": "configurePropAmm",
      "discriminator": [
        235,
        104,
        216,
        250,
        252,
        160,
        107,
        181
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "offer",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "assetMint"
              },
              {
                "kind": "account",
                "path": "state.onycMint",
                "account": "state"
              }
            ]
          }
        },
        {
          "name": "assetMint"
        },
        {
          "name": "propAmmPairState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  97,
                  105,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "offer"
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "enabled",
          "type": "bool"
        },
        {
          "name": "curvePegHaircutBps",
          "type": "u16"
        },
        {
          "name": "curveExponentScaled",
          "type": "u32"
        },
        {
          "name": "cadenceThreshold",
          "type": "u32"
        },
        {
          "name": "cadenceWaveScaled",
          "type": "u32"
        },
        {
          "name": "epochDurationSeconds",
          "type": "i64"
        },
        {
          "name": "wallSensitivityScaled",
          "type": "u32"
        },
        {
          "name": "minimumSellHaircutOnyc",
          "type": "u64"
        }
      ]
    },
    {
      "name": "createFeeConfig",
      "docs": [
        "Creates a reusable fee policy for input tokens with `token_decimals`",
        "decimals, with a Fee vault; boss only."
      ],
      "discriminator": [
        214,
        172,
        105,
        64,
        8,
        228,
        209,
        204
      ],
      "accounts": [
        {
          "name": "feeVault"
        },
        {
          "name": "feeConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  101,
                  101,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "arg",
                "path": "instanceId"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "instanceId",
          "type": "u64"
        },
        {
          "name": "tokenDecimals",
          "type": "u8"
        },
        {
          "name": "basisPoints",
          "type": "u16"
        },
        {
          "name": "minimumFeeAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "createFulfillmentRequest",
      "docs": [
        "Pays the upfront fee and escrows net input for a Worker-execution offer",
        "under a user-chosen `request_id`. Permissioned offers require an approval.",
        "Blocked by the kill switch."
      ],
      "discriminator": [
        216,
        30,
        11,
        86,
        255,
        55,
        153,
        17
      ],
      "accounts": [
        {
          "name": "config",
          "accounts": [
            {
              "name": "offerConfig",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      111,
                      102,
                      102,
                      101,
                      114,
                      95,
                      99,
                      111,
                      110,
                      102,
                      105,
                      103
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.tokenInMint",
                    "account": "offerConfig"
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.tokenOutMint",
                    "account": "offerConfig"
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.instanceId",
                    "account": "offerConfig"
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedToken.managedMint",
                    "account": "managedTokenConfig"
                  }
                ]
              }
            },
            {
              "name": "pricer",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "quoter",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "feeConfig",
              "docs": [
                "Re-checked against the offer's input decimals, which execution also checks",
                "against the input mint."
              ],
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "proceedsVault",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "feeVault",
              "relations": [
                "feeConfig"
              ]
            }
          ]
        },
        {
          "name": "tokenInMint"
        },
        {
          "name": "userTokenIn",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "fulfillmentRequest",
          "docs": [
            "Fails if the user already has an open request with this ID on this offer."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  117,
                  108,
                  102,
                  105,
                  108,
                  108,
                  109,
                  101,
                  110,
                  116,
                  95,
                  114,
                  101,
                  113,
                  117,
                  101,
                  115,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "config.offerConfig",
                "account": "takeOfferConfigAccounts"
              },
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "arg",
                "path": "requestId"
              }
            ]
          }
        },
        {
          "name": "escrowTokenIn",
          "docs": [
            "The request's input-mint ATA, holding the escrowed input until filled. Accepted",
            "if someone created it first, so its predictable address cannot block the ID."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenOutMint"
        },
        {
          "name": "userTokenOut",
          "docs": [
            "The user's output ATA, created here at the user's expense if missing.",
            "Fills recreate it at the worker's expense if it has since closed."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "instructionsSysvar",
          "address": "Sysvar1nstructions1111111111111111111111111"
        },
        {
          "name": "user",
          "docs": [
            "Pays the request and escrow rent, refunded when the request closes, and the",
            "output ATA if missing."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "feeTokenIn",
          "docs": [
            "The configured Fee vault's input ATA receives the upfront fee."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "config.feeVault",
                "account": "takeOfferConfigAccounts"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        }
      ],
      "args": [
        {
          "name": "requestId",
          "type": "u64"
        },
        {
          "name": "inputAmount",
          "type": "u64"
        },
        {
          "name": "approvalMessage",
          "type": {
            "option": {
              "defined": {
                "name": "approvalMessage"
              }
            }
          }
        }
      ]
    },
    {
      "name": "createOfferConfig",
      "docs": [
        "Creates a directed offer referencing compatible existing components; boss only.",
        "Identified by the mint pair and a boss-chosen `instance_id`, not by its modes."
      ],
      "discriminator": [
        55,
        234,
        207,
        228,
        72,
        114,
        21,
        101
      ],
      "accounts": [
        {
          "name": "tokenInMint"
        },
        {
          "name": "tokenOutMint"
        },
        {
          "name": "managedToken"
        },
        {
          "name": "assetManagedRegistration",
          "docs": [
            "PDA and requires empty data, enforcing exactly one managed mint."
          ]
        },
        {
          "name": "pricer"
        },
        {
          "name": "quoter"
        },
        {
          "name": "propAmmState",
          "optional": true
        },
        {
          "name": "feeConfig"
        },
        {
          "name": "proceedsVault"
        },
        {
          "name": "sourceVault",
          "optional": true
        },
        {
          "name": "destinationVault",
          "optional": true
        },
        {
          "name": "haircutVault",
          "docs": [
            "Haircut-kind vault; required exactly for Prop AMM sells without a destination."
          ],
          "optional": true
        },
        {
          "name": "offerConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              },
              {
                "kind": "arg",
                "path": "instanceId"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "instanceId",
          "type": "u64"
        },
        {
          "name": "access",
          "type": {
            "defined": {
              "name": "offerAccess"
            }
          }
        },
        {
          "name": "execution",
          "type": {
            "defined": {
              "name": "offerExecution"
            }
          }
        }
      ]
    },
    {
      "name": "createPricer",
      "docs": [
        "Creates an independent Pricer with no pricing vectors; boss only."
      ],
      "discriminator": [
        8,
        109,
        250,
        99,
        58,
        187,
        216,
        66
      ],
      "accounts": [
        {
          "name": "managedToken"
        },
        {
          "name": "pricer",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "instanceId",
          "type": "u64"
        },
        {
          "name": "denomination",
          "type": {
            "defined": {
              "name": "pricingDenomination"
            }
          }
        }
      ]
    },
    {
      "name": "createPropAmmState",
      "docs": [
        "Creates immutable pair binding and initial pressure state for a Prop AMM quoter; boss only."
      ],
      "discriminator": [
        127,
        89,
        184,
        159,
        162,
        159,
        240,
        77
      ],
      "accounts": [
        {
          "name": "quoter"
        },
        {
          "name": "managedToken"
        },
        {
          "name": "assetMint"
        },
        {
          "name": "propAmmState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109
                ]
              },
              {
                "kind": "account",
                "path": "quoter"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "config",
          "type": {
            "defined": {
              "name": "propAmmConfig"
            }
          }
        }
      ]
    },
    {
      "name": "createQuoter",
      "docs": [
        "Creates a reusable NAV or Prop AMM quoter instance; boss only."
      ],
      "discriminator": [
        239,
        61,
        251,
        169,
        209,
        128,
        143,
        223
      ],
      "accounts": [
        {
          "name": "quoter",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "kind",
          "type": {
            "defined": {
              "name": "quoterKind"
            }
          }
        },
        {
          "name": "instanceId",
          "type": "u64"
        }
      ]
    },
    {
      "name": "createRedemptionRequest",
      "docs": [
        "Creates a redemption request.",
        "",
        "Delegates to `redemption::create_redemption_request`.",
        "This instruction creates a new redemption request that allows users to request",
        "redemption of token_in tokens for token_out tokens at a future time. Anyone can",
        "create a redemption request by paying for the PDA rent.",
        "Emits a `RedemptionRequestCreatedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `CreateRedemptionRequest`.",
        "- `amount`: Amount of token_in tokens to redeem.",
        "- `request_id`: Frontend-generated ID used with the offer and redeemer to derive the PDA."
      ],
      "discriminator": [
        201,
        53,
        181,
        254,
        115,
        137,
        70,
        151
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account for kill switch validation"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionOffer",
          "docs": [
            "The redemption offer account. It remains writable to update aggregate pending redemptions."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenInMint",
                "account": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenOutMint",
                "account": "redemptionOffer"
              }
            ]
          }
        },
        {
          "name": "offer",
          "docs": [
            "The original offer associated with the redemption offer."
          ]
        },
        {
          "name": "redemptionRequest",
          "docs": [
            "The redemption request account",
            "PDA derived from the redemption offer, redeemer, and request ID bytes."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  114,
                  101,
                  113,
                  117,
                  101,
                  115,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redeemer"
              },
              {
                "kind": "arg",
                "path": "requestId"
              }
            ]
          }
        },
        {
          "name": "redeemer",
          "docs": [
            "User requesting the redemption (pays for account creation)"
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "redemptionVaultAuthority",
          "docs": [
            "Program-derived authority that controls redemption vault token accounts",
            "",
            "This PDA manages the redemption vault token accounts and enables the program",
            "to hold tokens until redemption requests are fulfilled or cancelled."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The token mint for token_in (input token)"
          ]
        },
        {
          "name": "redeemerTokenAccount",
          "docs": [
            "Redeemer's token account serving as the source of deposited tokens",
            "",
            "Must have sufficient balance to cover the requested amount."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redeemer"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenAccount",
          "docs": [
            "Redemption vault's token account serving as the destination for locked tokens",
            "",
            "Must exist. Stores tokens that are locked until the redemption request is",
            "fulfilled or cancelled."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program interface for transfer operations"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        },
        {
          "name": "requestId",
          "type": "string"
        }
      ]
    },
    {
      "name": "createVaultConfig",
      "docs": [
        "Creates a vault configuration without creating ATAs or moving tokens; boss only."
      ],
      "discriminator": [
        117,
        28,
        147,
        30,
        138,
        78,
        193,
        39
      ],
      "accounts": [
        {
          "name": "vault",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "kind",
          "type": {
            "defined": {
              "name": "vaultKind"
            }
          }
        },
        {
          "name": "instanceId",
          "type": "u64"
        },
        {
          "name": "withdrawalDestination",
          "type": "pubkey"
        },
        {
          "name": "refillTargetBps",
          "type": "u16"
        },
        {
          "name": "refillShareBps",
          "type": "u16"
        },
        {
          "name": "hardWallTargetBps",
          "type": "u16"
        }
      ]
    },
    {
      "name": "deleteAllOfferVectors",
      "docs": [
        "Deletes all time vectors from an offer.",
        "",
        "Delegates to `offer::delete_all_offer_vectors`.",
        "Removes all time vectors from the offer regardless of their timing (past, active, or future).",
        "Only the boss can delete time vectors from offers.",
        "Emits a `AllOfferVectorsDeletedEvent` event upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `DeleteAllOfferVectors`."
      ],
      "discriminator": [
        26,
        201,
        38,
        207,
        76,
        51,
        79,
        15
      ],
      "accounts": [
        {
          "name": "offer",
          "docs": [
            "The offer account from which all pricing vectors will be deleted",
            "",
            "This account is validated as a PDA derived from token mint addresses",
            "and contains the array of pricing vectors for the offer."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint account for offer validation"
          ]
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint account for offer validation"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to delete pricing vectors from offers"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "deleteAllPricerVectors",
      "docs": [
        "Deletes every Pricer vector, including the active one; boss only."
      ],
      "discriminator": [
        46,
        39,
        64,
        149,
        229,
        73,
        244,
        201
      ],
      "accounts": [
        {
          "name": "pricer",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "deleteOfferVector",
      "docs": [
        "Deletes a time vector from an offer.",
        "",
        "Delegates to `offer::delete_offer_vector`.",
        "Removes the specified time vector from the offer by setting it to default values.",
        "Only the boss can delete time vectors from offers.",
        "Emits an `OfferVectorDeletedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `DeleteOfferVector`.",
        "- `vector_start_time`: Start time of the vector to delete."
      ],
      "discriminator": [
        87,
        40,
        79,
        151,
        78,
        121,
        46,
        159
      ],
      "accounts": [
        {
          "name": "offer",
          "docs": [
            "The offer account from which the pricing vector will be deleted",
            "",
            "This account is validated as a PDA derived from token mint addresses",
            "and contains the array of pricing vectors for the offer."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint account for offer validation"
          ]
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint account for offer validation"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to delete pricing vectors from offers"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "vectorStartTime",
          "type": "u64"
        }
      ]
    },
    {
      "name": "deletePricerVector",
      "docs": [
        "Deletes one Pricer vector that has not started yet; boss only."
      ],
      "discriminator": [
        141,
        68,
        135,
        192,
        174,
        75,
        205,
        223
      ],
      "accounts": [
        {
          "name": "pricer",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "vectorStartTime",
          "type": "u64"
        }
      ]
    },
    {
      "name": "depositReserveVault",
      "docs": [
        "Deposits ONyc into the BUFFER reserve vault.",
        "",
        "Callable by any signer."
      ],
      "discriminator": [
        159,
        91,
        174,
        234,
        207,
        12,
        167,
        9
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "bufferState",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "reserveVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "onycMint",
          "relations": [
            "state",
            "bufferState"
          ]
        },
        {
          "name": "depositorOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "depositor"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "reserveVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "reserveVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "depositor",
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "depositVaultConfig",
      "docs": [
        "Deposit into a canonical VaultConfig ATA; any depositor, subject to the kill switch."
      ],
      "discriminator": [
        227,
        223,
        249,
        199,
        235,
        241,
        117,
        182
      ],
      "accounts": [
        {
          "name": "vault"
        },
        {
          "name": "mint"
        },
        {
          "name": "depositorTokenAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "depositor"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "mint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "mint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "depositor",
          "writable": true,
          "signer": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "disableManagedTokenMintMultisig",
      "docs": [
        "Restores direct PDA minting, reclaiming mint authority from the configured",
        "multisig if it still holds it; boss only."
      ],
      "discriminator": [
        156,
        163,
        76,
        43,
        84,
        144,
        166,
        205
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "managedMint",
          "writable": true
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "mintMultisig",
          "docs": [
            "mint authority; disable requires the currently configured multisig."
          ]
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "enableManagedTokenMintMultisig",
      "docs": [
        "Switches the managed token's modular minting to a 1-of-N SPL multisig that already",
        "holds mint authority and includes the program mint-authority PDA; boss only.",
        "Legacy instructions keep minting directly."
      ],
      "discriminator": [
        39,
        241,
        27,
        125,
        150,
        187,
        228,
        65
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "managedMint",
          "writable": true
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "mintMultisig",
          "docs": [
            "mint authority; disable requires the currently configured multisig."
          ]
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "tokenProgram"
        }
      ],
      "args": []
    },
    {
      "name": "fulfillFulfillmentRequest",
      "docs": [
        "Worker fill of part or all of the unfilled escrow at the current price.",
        "The fee is paid at request creation. A full fill closes the request.",
        "Blocked by the kill switch."
      ],
      "discriminator": [
        102,
        30,
        192,
        128,
        103,
        156,
        164,
        75
      ],
      "accounts": [
        {
          "name": "config",
          "accounts": [
            {
              "name": "offerConfig",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      111,
                      102,
                      102,
                      101,
                      114,
                      95,
                      99,
                      111,
                      110,
                      102,
                      105,
                      103
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.tokenInMint",
                    "account": "offerConfig"
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.tokenOutMint",
                    "account": "offerConfig"
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.instanceId",
                    "account": "offerConfig"
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedToken.managedMint",
                    "account": "managedTokenConfig"
                  }
                ]
              }
            },
            {
              "name": "pricer",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "quoter",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "feeConfig",
              "docs": [
                "Re-checked against the offer's input decimals, which execution also checks",
                "against the input mint."
              ],
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "proceedsVault",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "feeVault",
              "relations": [
                "feeConfig"
              ]
            }
          ]
        },
        {
          "name": "fulfillmentRequest",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  117,
                  108,
                  102,
                  105,
                  108,
                  108,
                  109,
                  101,
                  110,
                  116,
                  95,
                  114,
                  101,
                  113,
                  117,
                  101,
                  115,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "fulfillmentRequest.offerConfig",
                "account": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "fulfillmentRequest.user",
                "account": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "fulfillmentRequest.requestId",
                "account": "fulfillmentRequest"
              }
            ]
          }
        },
        {
          "name": "user",
          "docs": [
            "request closes, its rent."
          ],
          "writable": true,
          "relations": [
            "fulfillmentRequest"
          ]
        },
        {
          "name": "escrowTokenIn",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "fulfillmentRequest"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "userTokenOut",
          "docs": [
            "The user's output ATA. The worker recreates it if missing."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "proceedsTokenIn",
          "docs": [
            "Required exactly for asset-to-managed offers, as on `take_offer`."
          ],
          "writable": true,
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "config.proceedsVault",
                "account": "takeOfferConfigAccounts"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "feeTokenIn",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "config.feeVault",
                "account": "takeOfferConfigAccounts"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "buffer",
          "accounts": [
            {
              "name": "bufferState",
              "docs": [
                "used whenever it is the active BUFFER. A substitute cannot bypass initialized",
                "accrual. ONyc before the one-way switch accrues the legacy accounts below."
              ],
              "writable": true
            },
            {
              "name": "bufferPricer",
              "docs": [
                "Canonical USD instance-zero Pricer, required for initialized per-mint BUFFER,",
                "and for token-wide liquidity targets or market stats when the offer selects",
                "another Pricer. The offer's selected Pricer does not control token-wide values."
              ],
              "optional": true
            },
            {
              "name": "marketStats",
              "docs": [
                "ignored otherwise."
              ],
              "writable": true
            },
            {
              "name": "legacyMarketStats",
              "docs": [
                "when the managed mint is ONyc, which always refreshes it from the canonical",
                "Pricer (address validated in the handler, created on first use with `user`",
                "paying); ignored for other mints."
              ],
              "writable": true,
              "optional": true
            },
            {
              "name": "supplyExclusions",
              "docs": [
                "(liquidity targets and market stats); may be absent except for ONyc."
              ]
            },
            {
              "name": "bufferReserveToken",
              "writable": true
            },
            {
              "name": "bufferManagementToken",
              "writable": true
            },
            {
              "name": "bufferPerformanceToken",
              "writable": true
            },
            {
              "name": "mintMultisig",
              "docs": [
                "equal it; omitted for direct PDA minting. See `utils::program_minter`."
              ],
              "optional": true
            },
            {
              "name": "legacyBufferState",
              "docs": [
                "one-way BUFFER switch, which it then accrues; ignored afterwards and for other",
                "mints. Clients can supply it alongside the per-mint BUFFER accounts at all",
                "times, so the switch needs no account changes."
              ],
              "writable": true,
              "optional": true
            },
            {
              "name": "legacyBufferReserveToken",
              "writable": true,
              "optional": true
            },
            {
              "name": "legacyBufferManagementToken",
              "writable": true,
              "optional": true
            },
            {
              "name": "legacyBufferPerformanceToken",
              "writable": true,
              "optional": true
            }
          ]
        },
        {
          "name": "worker",
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "custody",
          "accounts": [
            {
              "name": "propAmmState",
              "docs": [
                "Required exactly when OfferConfig.pressure_state is configured, including",
                "linked NAV offers. Validated against the stored reference and mint pair."
              ],
              "writable": true,
              "optional": true
            },
            {
              "name": "sourceVault",
              "optional": true
            },
            {
              "name": "sourceTokenOut",
              "writable": true,
              "optional": true
            },
            {
              "name": "destinationVault",
              "optional": true
            },
            {
              "name": "destinationTokenIn",
              "writable": true,
              "optional": true
            },
            {
              "name": "haircutVault",
              "optional": true
            },
            {
              "name": "haircutTokenIn",
              "writable": true,
              "optional": true
            }
          ]
        }
      ],
      "args": [
        {
          "name": "inputAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "fulfillRedemptionRequest",
      "docs": [
        "Fulfills a redemption request with ONyc buffer accrual support.",
        "",
        "Delegates to `redemption::fulfill_redemption_request`."
      ],
      "discriminator": [
        140,
        124,
        139,
        242,
        179,
        153,
        208,
        66
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "offer"
        },
        {
          "name": "redemptionOffer",
          "writable": true
        },
        {
          "name": "redemptionRequest",
          "writable": true
        },
        {
          "name": "redemptionVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "vaultTokenInAccount",
          "writable": true
        },
        {
          "name": "vaultTokenOutAccount",
          "writable": true
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "userTokenOutAccount",
          "writable": true
        },
        {
          "name": "offerProceedsVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  112,
                  114,
                  111,
                  99,
                  101,
                  101,
                  100,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "offerProceedsTokenInAccount",
          "writable": true
        },
        {
          "name": "redemptionFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionFeeTokenInAccount",
          "writable": true
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redeemer"
        },
        {
          "name": "worker",
          "writable": true,
          "signer": true
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "offerVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "offerVaultOnycAccount"
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "mainOffer"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "initialize",
      "docs": [
        "Initializes the program state and authority accounts.",
        "",
        "Delegates to `initialize::initialize` to set the initial boss in the state account."
      ],
      "discriminator": [
        175,
        175,
        109,
        31,
        13,
        152,
        155,
        237
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "The program state account to be created and initialized",
            "",
            "This account stores all global program configuration including:",
            "- Boss public key (program authority)",
            "- Kill switch state (initially disabled)",
            "- ONyc mint reference",
            "- Admin list (initially empty)",
            "- Approver for signature verification (initially unset)",
            "",
            "The account is created as a PDA derived from the \"state\" seed to ensure",
            "deterministic addressing and program ownership."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "mintAuthority",
          "docs": [
            "The offer mint authority account to initialize, rent paid by `boss`."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "offerVaultAuthority",
          "docs": [
            "The offer vault authority account to initialize, rent paid by `boss`."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The initial boss who will have full authority over the program",
            "",
            "This signer becomes the program's boss and gains the ability to:",
            "- Create and manage offers",
            "- Update program state (boss, admins, kill switch, approver)",
            "- Perform administrative operations",
            "- Pay for the state account creation"
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "program",
          "address": "onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe"
        },
        {
          "name": "programData",
          "docs": [
            "We'll verify its address in code."
          ],
          "optional": true
        },
        {
          "name": "onycMint",
          "docs": [
            "The ONyc token mint that this program will manage",
            "",
            "This mint represents the protocol's native token and is used for:",
            "- Token minting operations when program has mint authority",
            "- Reference in various program calculations and operations"
          ]
        },
        {
          "name": "systemProgram",
          "docs": [
            "Solana System program required for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeBuffer",
      "docs": [
        "Initializes the standalone BUFFER pool state and vault accounts.",
        "",
        "Creates BUFFER state as a separate PDA so existing offer/redemption state",
        "remains unchanged. Only the boss can initialize BUFFER."
      ],
      "discriminator": [
        43,
        127,
        69,
        196,
        129,
        6,
        159,
        210
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "bufferState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "reserveVaultAuthority",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "managementFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  109,
                  101,
                  110,
                  116,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "performanceFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  112,
                  101,
                  114,
                  102,
                  111,
                  114,
                  109,
                  97,
                  110,
                  99,
                  101,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "onycMint",
          "relations": [
            "state"
          ]
        },
        {
          "name": "offer"
        },
        {
          "name": "reserveVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "reserveVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "managementFeeVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "managementFeeVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "performanceFeeVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "performanceFeeVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeManagedTokenBuffer",
      "docs": [
        "Creates per-managed-mint BUFFER state and dedicated vault configurations; boss only.",
        "Existing singleton BUFFER settlement remains unchanged."
      ],
      "discriminator": [
        114,
        35,
        245,
        182,
        151,
        152,
        3,
        102
      ],
      "accounts": [
        {
          "name": "managedToken"
        },
        {
          "name": "managedMint"
        },
        {
          "name": "pricer"
        },
        {
          "name": "bufferState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "reserveVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "managementFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "performanceFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  112,
                  101,
                  114,
                  102,
                  111,
                  114,
                  109,
                  97,
                  110,
                  99,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializeManagedTokenMarketStats",
      "docs": [
        "Creates a `[\"market_stats\", mint]` MarketStats account and selects it for the",
        "managed token's modular reporting; boss only."
      ],
      "discriminator": [
        121,
        50,
        126,
        76,
        148,
        121,
        220,
        61
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "initializePermissionlessAuthority",
      "docs": [
        "Initializes a permissionless account.",
        "",
        "Delegates to `initialize::initialize_permissionless_authority` to create a new permissionless account.",
        "The account is created as a PDA with the seed \"permissionless-1\".",
        "Only the boss can initialize permissionless accounts."
      ],
      "discriminator": [
        89,
        93,
        43,
        180,
        148,
        16,
        238,
        24
      ],
      "accounts": [
        {
          "name": "permissionlessAuthority",
          "docs": [
            "The permissionless account to be created.",
            "",
            "# Note",
            "- Space is allocated as `8 + PermissionlessAuthority::INIT_SPACE` bytes",
            "- Seeded with hardcoded \"permissionless-1\" for PDA derivation"
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  101,
                  114,
                  109,
                  105,
                  115,
                  115,
                  105,
                  111,
                  110,
                  108,
                  101,
                  115,
                  115,
                  45,
                  49
                ]
              }
            ]
          }
        },
        {
          "name": "state",
          "docs": [
            "The program state account, used to verify boss authorization."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account that authorizes and pays for the permissionless account creation."
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "docs": [
            "Solana System program for account creation and rent payment."
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "name",
          "type": "string"
        }
      ]
    },
    {
      "name": "makeOffer",
      "docs": [
        "Creates an offer.",
        "",
        "Delegates to `offer::make_offer`.",
        "Initializes the offer account for a token pair; pricing vectors are added separately.",
        "Emits an `OfferMadeEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `MakeOffer`.",
        "- `fee_basis_points`: Fee in basis points (e.g., 500 = 5%) charged when taking the offer."
      ],
      "discriminator": [
        214,
        98,
        97,
        35,
        59,
        12,
        44,
        178
      ],
      "accounts": [
        {
          "name": "vaultAuthority",
          "docs": [
            "Program-derived authority that controls offer vault token accounts",
            "",
            "This PDA manages token transfers and burning operations when the program",
            "has mint authority for efficient burn/mint architecture."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint for the offer"
          ]
        },
        {
          "name": "tokenInProgram",
          "docs": [
            "Token program interface for the input token"
          ]
        },
        {
          "name": "vaultTokenInAccount",
          "docs": [
            "Vault account for storing input tokens during burn/mint operations",
            "",
            "Created automatically if needed. Used for temporary token storage",
            "when the program has mint authority and needs to burn tokens."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint for the offer"
          ]
        },
        {
          "name": "offer",
          "docs": [
            "The offer account storing exchange configuration and pricing vectors",
            "",
            "This account is derived from token mint addresses ensuring unique",
            "offers per token pair. Contains fee settings, approval requirements,",
            "and pricing vector array for dynamic pricing."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to create offers and pay for account creation"
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "feeBasisPoints",
          "type": "u16"
        },
        {
          "name": "needsApproval",
          "type": "bool"
        },
        {
          "name": "allowPermissionless",
          "type": "bool"
        }
      ]
    },
    {
      "name": "makeRedemptionOffer",
      "docs": [
        "Creates a redemption offer for converting output tokens from standard offers back",
        "to input tokens.",
        "",
        "Delegates to `redemption::make_redemption_offer`.",
        "This instruction initializes a new redemption offer that allows users to redeem",
        "token_out tokens from standard Offer (e.g. ONyc) for token_in tokens (e.g., USDC) at",
        "the current NAV price. The redemption offer is the inverse of the standard Offer.",
        "",
        "The redemption offer PDA is derived with reversed token order compared to the",
        "original offer, reflecting the inverse nature of the redemption operation.",
        "Emits a `RedemptionOfferCreatedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `MakeRedemptionOffer`.",
        "- `fee_basis_points`: Fee in basis points, capped at 1000 bps (10%).",
        "- `fee_basis_points_prop_amm_sell`: Prop AMM sell fee in basis points, capped at 1000 bps (10%).",
        "",
        "# Access Control",
        "- Only the boss can call this instruction"
      ],
      "discriminator": [
        6,
        130,
        180,
        160,
        163,
        166,
        51,
        41
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "offer",
          "docs": [
            "The original offer that this redemption offer is associated with",
            "",
            "The redemption offer uses the inverse token pair of the original offer.",
            "The offer must be derived from redemption offer token_out_mint (token_in in original offer)",
            "and token_in_mint (token_out in original offer)."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ]
          }
        },
        {
          "name": "redemptionVaultAuthority",
          "docs": [
            "Program-derived authority that controls redemption offer vault token accounts",
            "",
            "This PDA manages token transfers for redemption operations."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint for redemptions (token_in_mint)",
            "",
            "This corresponds to the token_out_mint from the original offer."
          ]
        },
        {
          "name": "tokenInProgram",
          "docs": [
            "Token program interface for the input token"
          ]
        },
        {
          "name": "vaultTokenInAccount",
          "docs": [
            "Vault account for storing input tokens during redemption operations",
            "",
            "Created automatically if needed. Used for holding ONyc tokens before burning."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint for redemptions (e.g., USDC)",
            "",
            "This is the token_in_mint from the original offer."
          ]
        },
        {
          "name": "tokenOutProgram",
          "docs": [
            "Token program interface for the output token"
          ]
        },
        {
          "name": "vaultTokenOutAccount",
          "docs": [
            "Vault account for storing output tokens (e.g., USDC) for redemption payouts",
            "",
            "Created automatically if needed. Used for distributing output tokens to redeemers."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "redemptionOffer",
          "docs": [
            "The redemption offer account storing redemption configuration",
            "",
            "This account is derived from token mint addresses in the same order as Offer",
            "but with the tokens reversed (token_in from Offer becomes token_out here)."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "Boss creating and funding the redemption offer."
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "feeBasisPoints",
          "type": "u16"
        },
        {
          "name": "feeBasisPointsPropAmmSell",
          "type": "u16"
        }
      ]
    },
    {
      "name": "mintTo",
      "docs": [
        "Mints ONyc tokens to the boss's account.",
        "",
        "Delegates to `mint_authority::mint_to` to mint ONyc tokens.",
        "Only the boss can call this instruction to mint ONyc tokens to their account.",
        "The program must have mint authority for the ONyc token.",
        "Pass every configured excluded token account in order as read-only remaining",
        "accounts. The exclusion cache is refreshed after minting, before market stats.",
        "Emits an `OnycTokensMintedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `MintTo`.",
        "- `amount`: Amount of ONyc tokens to mint."
      ],
      "discriminator": [
        241,
        34,
        48,
        186,
        37,
        179,
        123,
        192
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "The program state account containing boss and ONyc mint validation"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss authorized to perform minting operations",
            "",
            "Must be the boss stored in the program state and pay for any",
            "account creation if the token account doesn't exist."
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "onycMint",
          "docs": [
            "The ONyc token mint account for minting new tokens",
            "",
            "Must match the ONyc mint stored in program state and be mutable",
            "to allow supply updates during minting."
          ],
          "writable": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "bossOnycAccount",
          "docs": [
            "The boss's ONyc token account to receive minted tokens",
            "",
            "If the account doesn't exist, it will be created automatically",
            "as an Associated Token Account with the boss as the authority."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "boss"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "mintAuthority",
          "docs": [
            "Program-derived account that serves as the mint authority",
            "",
            "This PDA must be the current mint authority for the ONyc token.",
            "Validated to ensure the program has permission to mint tokens.",
            "Before the ONyc BUFFER switch it must be the direct mint authority; after it,",
            "the configured program minter (direct or mint multisig) is checked in the handler."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "SPL Token program for minting operations"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program required for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "managedToken",
          "docs": [
            "ONyc's `ManagedTokenConfig`: per-mint caps and the configured mint multisig."
          ],
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        },
        {
          "name": "mintMultisig",
          "docs": [
            "equal it. See `utils::program_minter`."
          ],
          "optional": true
        },
        {
          "name": "perMintBufferState",
          "docs": [
            "owner, discriminator and embedded mint."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "bufferPricer",
          "docs": [
            "Canonical USD instance-zero Pricer driving the per-mint BUFFER."
          ],
          "optional": true
        },
        {
          "name": "perMintReserveToken",
          "writable": true,
          "optional": true
        },
        {
          "name": "perMintManagementToken",
          "writable": true,
          "optional": true
        },
        {
          "name": "perMintPerformanceToken",
          "writable": true,
          "optional": true
        },
        {
          "name": "managedMarketStats",
          "docs": [
            "refresh; `None` when nothing or the legacy singleton is selected."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "supplyExclusions",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  117,
                  115,
                  105,
                  111,
                  110,
                  115
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        },
        {
          "name": "legacyExcludedAccounts",
          "docs": [
            "Required until per-mint exclusions are configured, even if this PDA is uninitialized."
          ],
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  97,
                  99,
                  99,
                  111,
                  117,
                  110,
                  116,
                  115
                ]
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "offerVaultDeposit",
      "docs": [
        "Deposits tokens into the offer vault.",
        "",
        "Delegates to `vault_operations::offer_vault_deposit`.",
        "Transfers tokens from the depositor's token account to the offer vault token account for the specified mint.",
        "Creates vault token account if it doesn't exist using init_if_needed.",
        "",
        "# Arguments",
        "- `ctx`: Context for `OfferVaultDeposit`.",
        "- `amount`: Amount of tokens to deposit."
      ],
      "discriminator": [
        69,
        131,
        100,
        85,
        82,
        151,
        72,
        74
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing kill switch status"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "vaultAuthority",
          "docs": [
            "Program-derived authority that controls vault token accounts",
            "",
            "This PDA manages the vault token accounts and enables the program",
            "to distribute tokens during offer executions."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenMint",
          "docs": [
            "The token mint for the deposit operation"
          ]
        },
        {
          "name": "depositorTokenAccount",
          "docs": [
            "Depositor's token account serving as the source of deposited tokens",
            "",
            "Must have sufficient balance to cover the requested deposit amount."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "depositor"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenAccount",
          "docs": [
            "Vault's token account serving as the destination for deposited tokens",
            "",
            "Created automatically if it doesn't exist. Stores tokens that can be",
            "distributed during offer executions when minting is not available."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "depositor",
          "docs": [
            "The depositor account paying for account creation and providing tokens"
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program interface for transfer operations"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "offerVaultWithdraw",
      "docs": [
        "Withdraws tokens from the offer vault.",
        "",
        "Delegates to `vault_operations::offer_vault_withdraw`.",
        "Transfers tokens from offer vault's token account to boss's account for the specified mint.",
        "Creates boss token account if it doesn't exist using init_if_needed.",
        "Only the boss can call this instruction.",
        "",
        "# Arguments",
        "- `ctx`: Context for `OfferVaultWithdraw`.",
        "- `amount`: Amount of tokens to withdraw."
      ],
      "discriminator": [
        230,
        135,
        129,
        48,
        138,
        202,
        20,
        72
      ],
      "accounts": [
        {
          "name": "vaultAuthority",
          "docs": [
            "Program-derived authority that controls vault token accounts",
            "",
            "This PDA manages the vault token accounts and signs the withdrawal",
            "transfer using program-derived signatures."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenMint",
          "docs": [
            "The token mint for the withdrawal operation"
          ]
        },
        {
          "name": "bossTokenAccount",
          "docs": [
            "Boss's token account serving as the destination for withdrawn tokens",
            "",
            "Created automatically if it doesn't exist. Receives tokens withdrawn",
            "from the vault for boss fund management."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "boss"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenAccount",
          "docs": [
            "Vault's token account serving as the source of withdrawn tokens",
            "",
            "Must have sufficient balance to cover the requested withdrawal amount.",
            "Controlled by the vault authority PDA."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to withdraw tokens and pay for account creation"
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program interface for transfer operations"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "openSwapBuy",
      "discriminator": [
        143,
        202,
        194,
        184,
        129,
        189,
        219,
        139
      ],
      "accounts": [
        {
          "name": "offer"
        },
        {
          "name": "propAmmPairState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  97,
                  105,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "offer"
              }
            ]
          }
        },
        {
          "name": "redemptionOffer",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "offerVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "offerVaultTokenInAccount",
          "writable": true
        },
        {
          "name": "offerVaultTokenOutAccount",
          "writable": true
        },
        {
          "name": "redemptionVaultTokenInAccount",
          "writable": true
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "userTokenInAccount",
          "writable": true
        },
        {
          "name": "userTokenOutAccount",
          "writable": true
        },
        {
          "name": "propAmmProceedsVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  114,
                  111,
                  99,
                  101,
                  101,
                  100,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "propAmmProceedsTokenInAccount",
          "writable": true
        },
        {
          "name": "propAmmBuyFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  98,
                  117,
                  121,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "propAmmBuyFeeTokenInAccount",
          "writable": true
        },
        {
          "name": "permissionlessAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  101,
                  114,
                  109,
                  105,
                  115,
                  115,
                  105,
                  111,
                  110,
                  108,
                  101,
                  115,
                  115,
                  45,
                  49
                ]
              }
            ]
          }
        },
        {
          "name": "permissionlessTokenInAccount",
          "writable": true
        },
        {
          "name": "permissionlessTokenOutAccount",
          "writable": true
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "instructionsSysvar"
        },
        {
          "name": "user",
          "writable": true,
          "signer": true
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "mainOffer"
        }
      ],
      "args": [
        {
          "name": "tokenInAmount",
          "type": "u64"
        },
        {
          "name": "minimumOut",
          "type": "u64"
        }
      ]
    },
    {
      "name": "openSwapSell",
      "discriminator": [
        93,
        206,
        188,
        72,
        45,
        138,
        181,
        71
      ],
      "accounts": [
        {
          "name": "offer",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ]
          }
        },
        {
          "name": "propAmmPairState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  97,
                  105,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "offer"
              }
            ]
          }
        },
        {
          "name": "redemptionOffer",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "offerVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultTokenInAccount",
          "writable": true
        },
        {
          "name": "redemptionVaultTokenOutAccount",
          "writable": true
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "userTokenInAccount",
          "writable": true
        },
        {
          "name": "userTokenOutAccount",
          "writable": true
        },
        {
          "name": "propAmmProceedsVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  114,
                  111,
                  99,
                  101,
                  101,
                  100,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "propAmmProceedsTokenInAccount",
          "writable": true
        },
        {
          "name": "propAmmSellFeeVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  115,
                  101,
                  108,
                  108,
                  95,
                  102,
                  101,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "propAmmSellFeeTokenInAccount",
          "writable": true
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "instructionsSysvar"
        },
        {
          "name": "user",
          "writable": true,
          "signer": true
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "offerVaultOnycAccount"
        }
      ],
      "args": [
        {
          "name": "tokenInAmount",
          "type": "u64"
        },
        {
          "name": "minimumOut",
          "type": "u64"
        }
      ]
    },
    {
      "name": "proposeBoss",
      "docs": [
        "Proposes a new boss for ownership transfer.",
        "",
        "Delegates to `propose_boss::propose_boss` to propose a new boss authority.",
        "This is the first step in a two-step ownership transfer process.",
        "The proposed boss must then call accept_boss to complete the transfer.",
        "Emits a `BossProposedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `ProposeBoss`.",
        "- `new_boss`: Public key of the proposed new boss."
      ],
      "discriminator": [
        163,
        199,
        158,
        47,
        155,
        78,
        174,
        173
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the boss authority",
            "",
            "Must be mutable to allow proposed_boss field modification and have the current",
            "boss account as the authorized signer."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The current boss account proposing the ownership transfer"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newBoss",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "quoteSwapBuy",
      "discriminator": [
        229,
        148,
        9,
        48,
        34,
        165,
        115,
        166
      ],
      "accounts": [
        {
          "name": "offer"
        },
        {
          "name": "propAmmPairState",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  97,
                  105,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "offer"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenInMint"
        },
        {
          "name": "tokenOutMint"
        }
      ],
      "args": [
        {
          "name": "tokenInAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "quoteSwapSell",
      "discriminator": [
        198,
        1,
        48,
        226,
        172,
        136,
        51,
        251
      ],
      "accounts": [
        {
          "name": "offer"
        },
        {
          "name": "propAmmPairState",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109,
                  95,
                  112,
                  97,
                  105,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "offer"
              }
            ]
          }
        },
        {
          "name": "redemptionOffer",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultTokenOutAccount",
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenInMint"
        },
        {
          "name": "tokenOutMint"
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "marketStats"
        }
      ],
      "args": [
        {
          "name": "tokenInAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "redemptionVaultDeposit",
      "docs": [
        "Deposits tokens into the redemption vault.",
        "",
        "Delegates to `vault_operations::redemption_vault_deposit`.",
        "Transfers tokens from the depositor's token account to the redemption vault token account for the specified mint.",
        "Creates vault token account if it doesn't exist using init_if_needed.",
        "",
        "# Arguments",
        "- `ctx`: Context for `RedemptionVaultDeposit`.",
        "- `amount`: Amount of tokens to deposit."
      ],
      "discriminator": [
        67,
        104,
        107,
        131,
        141,
        2,
        140,
        122
      ],
      "accounts": [
        {
          "name": "redemptionVaultAuthority",
          "docs": [
            "Program-derived authority that controls redemption vault token accounts",
            "",
            "This PDA manages the redemption vault token accounts and enables the program",
            "to distribute tokens during redemption executions."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenMint",
          "docs": [
            "The token mint for the deposit operation"
          ]
        },
        {
          "name": "depositorTokenAccount",
          "docs": [
            "Depositor's token account serving as the source of deposited tokens",
            "",
            "Must have sufficient balance to cover the requested deposit amount."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "depositor"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenAccount",
          "docs": [
            "Redemption vault's token account serving as the destination for deposited tokens",
            "",
            "Created automatically if it doesn't exist. Stores tokens that can be",
            "distributed during redemption executions when minting is not available."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "depositor",
          "docs": [
            "The depositor account paying for account creation and providing tokens"
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing kill switch status.",
            "Kept in the legacy account position for upgrade compatibility."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program interface for transfer operations"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "redemptionVaultWithdraw",
      "docs": [
        "Withdraws tokens from the redemption vault.",
        "",
        "Delegates to `vault_operations::redemption_vault_withdraw`.",
        "Transfers tokens from redemption vault's token account to boss's account for the specified mint.",
        "Creates boss token account if it doesn't exist using init_if_needed.",
        "Only the boss can call this instruction.",
        "",
        "# Arguments",
        "- `ctx`: Context for `RedemptionVaultWithdraw`.",
        "- `amount`: Amount of tokens to withdraw."
      ],
      "discriminator": [
        48,
        214,
        145,
        15,
        168,
        122,
        39,
        48
      ],
      "accounts": [
        {
          "name": "redemptionVaultAuthority",
          "docs": [
            "Program-derived authority that controls redemption vault token accounts",
            "",
            "This PDA manages the redemption vault token accounts and signs the withdrawal",
            "transfer using program-derived signatures."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenMint",
          "docs": [
            "The token mint for the withdrawal operation"
          ]
        },
        {
          "name": "bossTokenAccount",
          "docs": [
            "Boss's token account serving as the destination for withdrawn tokens",
            "",
            "Created automatically if it doesn't exist. Receives tokens withdrawn",
            "from the redemption vault for boss fund management.",
            "Note: init_if_needed implies mutability."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "boss"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenAccount",
          "docs": [
            "Redemption vault's token account serving as the source of withdrawn tokens",
            "",
            "Must have sufficient balance to cover the requested withdrawal amount.",
            "Controlled by the redemption vault authority PDA."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "redemptionVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "tokenMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to withdraw tokens and pay for account creation"
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program interface for transfer operations"
          ]
        },
        {
          "name": "associatedTokenProgram",
          "docs": [
            "Associated Token Program for automatic token account creation"
          ],
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation and rent payment"
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "refreshManagedTokenMarketStats",
      "docs": [
        "Permissionlessly recomputes a managed token's selected MarketStats (and the",
        "legacy singleton for ONyc) from current supply and its canonical Pricer."
      ],
      "discriminator": [
        165,
        58,
        153,
        250,
        162,
        202,
        67,
        55
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "managedToken",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "managedMint"
        },
        {
          "name": "pricer",
          "docs": [
            "Canonical USD instance-zero Pricer of the managed mint, the token-wide",
            "valuation source also used by trades and BUFFER settlement. Its address",
            "binds the mint and USD denomination."
          ]
        },
        {
          "name": "marketStats",
          "docs": [
            "ignored otherwise."
          ],
          "writable": true
        },
        {
          "name": "legacyMarketStats",
          "docs": [
            "other mints. Address validated in the handler; created on first use."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "supplyExclusions",
          "docs": [
            "may be absent except for ONyc."
          ]
        },
        {
          "name": "payer",
          "docs": [
            "Any signer; pays only if the ONyc legacy singleton must be created."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "refreshManagedTokenSupplyExclusions",
      "docs": [
        "Permissionlessly re-caches a managed token's excluded supply from its stored",
        "token accounts, supplied in order as remaining accounts; for ONyc also writes",
        "the legacy cache."
      ],
      "discriminator": [
        60,
        69,
        226,
        202,
        76,
        89,
        87,
        69
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "managedMint"
        },
        {
          "name": "supplyExclusions",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  117,
                  115,
                  105,
                  111,
                  110,
                  115
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "legacyExcludedBalance",
          "docs": [
            "written with the same amount; ignored for other mints. Created on first use."
          ],
          "writable": true,
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "payer",
          "docs": [
            "Any signer; pays only if the ONyc legacy cache must be created."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "refreshMarketStats",
      "docs": [
        "Refreshes the canonical market-stats PDA using current on-chain state.",
        "",
        "Delegates to `market_info::refresh_market_stats`.",
        "Any signer can call this instruction and pay for PDA creation if needed, which",
        "allows backend automation to refresh market stats even on days without purchases.",
        "",
        "# Arguments",
        "- `ctx`: Context for `RefreshMarketStats`."
      ],
      "discriminator": [
        51,
        221,
        140,
        112,
        205,
        53,
        22,
        233
      ],
      "accounts": [
        {
          "name": "mainOffer"
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input mint paired with ONyc for the tracked offer."
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state holding the canonical ONyc mint."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "onycMint",
          "docs": [
            "The canonical ONyc mint for global market stats."
          ],
          "relations": [
            "state"
          ]
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "marketStats",
          "docs": [
            "Canonical global market-stats PDA updated by refreshes and purchases."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "signer",
          "docs": [
            "Any signer can pay for PDA creation and trigger a refresh."
          ],
          "writable": true,
          "signer": true
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program for account creation."
          ],
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "registerManagedToken",
      "docs": [
        "Registers an existing mint in the reusable configuration model; boss only."
      ],
      "discriminator": [
        249,
        58,
        220,
        192,
        241,
        131,
        239,
        181
      ],
      "accounts": [
        {
          "name": "managedMint"
        },
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "removeAdmin",
      "docs": [
        "Removes an admin from the state.",
        "",
        "Delegates to `state_operations::remove_admin` to remove an admin from the admin list.",
        "Only the boss can call this instruction to remove admins.",
        "# Arguments",
        "- `ctx`: Context for `RemoveAdmin`.",
        "- `admin_to_remove`: Public key of the admin to be removed."
      ],
      "discriminator": [
        74,
        202,
        71,
        106,
        252,
        31,
        72,
        183
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the admin list to be modified",
            "",
            "Must be mutable to allow admin list modifications and have the",
            "boss account as the authorized signer for admin management."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to remove admin privileges"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "adminToRemove",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "removeApprover",
      "docs": [
        "Removes a trusted authority from approval verification.",
        "",
        "This instruction allows the boss to remove an approver by their public key.",
        "The approver must exist in either approver1 or approver2 slot, otherwise",
        "the instruction will fail.",
        "",
        "# Arguments",
        "- `ctx`: Context for `RemoveApprover`.",
        "- `approver`: Public key of the approver to remove."
      ],
      "discriminator": [
        214,
        72,
        133,
        48,
        50,
        58,
        227,
        224
      ],
      "accounts": [
        {
          "name": "state",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "approver",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "removeFromWhitelist",
      "docs": [
        "Removes a user from an offer's whitelist by closing its `WhitelistEntry`; boss only."
      ],
      "discriminator": [
        7,
        144,
        216,
        239,
        243,
        236,
        193,
        235
      ],
      "accounts": [
        {
          "name": "whitelistEntry",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "setBufferFeeConfig",
      "docs": [
        "Sets BUFFER fee split parameters.",
        "",
        "Both fee values are expressed in basis points and applied during accrual. When the",
        "performance-fee high-water mark is disabled, every nonzero accrual pays the configured",
        "performance fee regardless of current NAV."
      ],
      "discriminator": [
        68,
        233,
        51,
        70,
        228,
        167,
        74,
        147
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "onycMint",
          "writable": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "offerVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "managementFeeBasisPoints",
          "type": "u16"
        },
        {
          "name": "performanceFeeBasisPoints",
          "type": "u16"
        },
        {
          "name": "performanceFeeHighWatermarkEnabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setBufferGrossApr",
      "docs": [
        "Sets BUFFER gross yield.",
        "",
        "Accepts gross APR from 0% through 100% (scale = 1_000_000). Settles pending",
        "BUFFER accrual using the main offer, refreshes market stats, then updates gross APR."
      ],
      "discriminator": [
        245,
        49,
        142,
        190,
        30,
        123,
        184,
        11
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "onycMint",
          "writable": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "offerVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "marketStats",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  114,
                  107,
                  101,
                  116,
                  95,
                  115,
                  116,
                  97,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        }
      ],
      "args": [
        {
          "name": "grossYield",
          "type": "u64"
        }
      ]
    },
    {
      "name": "setCirculatingSupplyExcludedAccounts",
      "docs": [
        "Replaces the owner list whose ONyc ATAs are excluded from circulating supply.",
        "Accepts at most 20 owners; an empty vector clears the list and unused stored slots are zeroed."
      ],
      "discriminator": [
        109,
        247,
        233,
        248,
        196,
        107,
        17,
        66
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "excludedAccounts",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  97,
                  99,
                  99,
                  111,
                  117,
                  110,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "owners",
          "type": {
            "vec": "pubkey"
          }
        }
      ]
    },
    {
      "name": "setConfigurableVaultDestination",
      "discriminator": [
        133,
        244,
        254,
        4,
        120,
        3,
        31,
        123
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "configurableVault",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "arg",
                "path": "kind"
              }
            ]
          }
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "kind",
          "type": {
            "defined": {
              "name": "configurableVaultKind"
            }
          }
        },
        {
          "name": "withdrawalDestination",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "setFeeConfigEnabled",
      "docs": [
        "Enables or disables a FeeConfig; boss only."
      ],
      "discriminator": [
        233,
        82,
        131,
        216,
        2,
        40,
        222,
        0
      ],
      "accounts": [
        {
          "name": "feeConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  101,
                  101,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "account",
                "path": "feeConfig.instanceId",
                "account": "feeConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "enabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setKillSwitch",
      "docs": [
        "Enables or disables the kill switch.",
        "",
        "Delegates to `state_operations::set_kill_switch` to change the kill switch state.",
        "When enabled (true), the kill switch halts guarded value-moving paths.",
        "When disabled (false), those guarded paths can proceed normally.",
        "",
        "Access control:",
        "- Both boss and admins can enable the kill switch",
        "- Only the boss can disable the kill switch",
        "",
        "# Arguments",
        "- `ctx`: Context for `SetKillSwitch`.",
        "- `enable`: True to enable the kill switch, false to disable it."
      ],
      "discriminator": [
        228,
        119,
        172,
        135,
        209,
        250,
        172,
        216
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the kill switch flag",
            "",
            "Must be mutable to allow kill switch state modifications.",
            "The kill switch prevents guarded execution paths when enabled."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "signer",
          "docs": [
            "The account attempting to modify the kill switch (boss or admin)"
          ],
          "signer": true
        }
      ],
      "args": [
        {
          "name": "enable",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setMainOffer",
      "docs": [
        "Sets the main offer stored in program state.",
        "",
        "Only the boss can update this value."
      ],
      "discriminator": [
        129,
        95,
        103,
        81,
        225,
        142,
        102,
        227
      ],
      "accounts": [
        {
          "name": "state",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "offer"
        }
      ],
      "args": []
    },
    {
      "name": "setManagedTokenBridgeSettler",
      "docs": [
        "Sets the bridge pool signer allowed to call `settle_managed_token_buffer_for_bridge`",
        "for this mint; `Pubkey::default()` disables it. Boss only."
      ],
      "discriminator": [
        174,
        88,
        84,
        242,
        69,
        4,
        3,
        103
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "bridgeSettler",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "setManagedTokenBufferSettings",
      "docs": [
        "Boss-only per-mint BUFFER policy update after settling the previous settings."
      ],
      "discriminator": [
        131,
        191,
        30,
        158,
        118,
        151,
        186,
        245
      ],
      "accounts": [
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "state",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedMint"
                  }
                ]
              }
            },
            {
              "name": "managedMint",
              "docs": [
                "Program control in the configured direct or multisig mode is checked before accrual."
              ],
              "writable": true
            },
            {
              "name": "mintAuthority",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      105,
                      110,
                      116,
                      95,
                      97,
                      117,
                      116,
                      104,
                      111,
                      114,
                      105,
                      116,
                      121
                    ]
                  }
                ]
              }
            },
            {
              "name": "mintMultisig",
              "docs": [
                "equal it; omitted for direct PDA minting. See `utils::program_minter`."
              ],
              "optional": true
            },
            {
              "name": "tokenProgram"
            },
            {
              "name": "bufferState",
              "docs": [
                "and embedded mint. Standalone operations require initialized state."
              ],
              "writable": true
            },
            {
              "name": "bufferPricer",
              "docs": [
                "Canonical USD instance-zero Pricer driving accrual and reporting valuation."
              ],
              "optional": true
            },
            {
              "name": "reserveToken",
              "writable": true
            },
            {
              "name": "managementToken",
              "writable": true
            },
            {
              "name": "performanceToken",
              "writable": true
            }
          ]
        },
        {
          "name": "boss",
          "signer": true
        },
        {
          "name": "marketStats",
          "docs": [
            "ignored otherwise."
          ],
          "writable": true
        },
        {
          "name": "legacyMarketStats",
          "docs": [
            "mint is ONyc and refreshed from the canonical Pricer once it exists (address",
            "validated in the handler); ignored for other mints."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "supplyExclusions",
          "docs": [
            "may be absent except for ONyc."
          ]
        }
      ],
      "args": [
        {
          "name": "settings",
          "type": {
            "defined": {
              "name": "bufferSettings"
            }
          }
        }
      ]
    },
    {
      "name": "setManagedTokenEnabled",
      "docs": [
        "Enables or disables a managed token for modular use; boss only."
      ],
      "discriminator": [
        116,
        72,
        114,
        88,
        89,
        207,
        213,
        223
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "enabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setManagedTokenMarketStats",
      "docs": [
        "Selects any existing program-owned MarketStats account, including the legacy",
        "`[\"market_stats\"]` singleton, for the managed token's modular reporting; boss only."
      ],
      "discriminator": [
        75,
        65,
        66,
        22,
        16,
        219,
        235,
        32
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "marketStats"
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "setManagedTokenMintLimits",
      "docs": [
        "Sets the managed token's issuance limits for program mints (zero disables a",
        "limit; a nonzero max supply must cover current supply); boss only."
      ],
      "discriminator": [
        125,
        230,
        153,
        231,
        39,
        137,
        154,
        126
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "managedMint",
          "docs": [
            "Supplies the current supply that a nonzero `max_supply` must not undercut."
          ]
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "maxSupply",
          "type": "u64"
        },
        {
          "name": "maxMintAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "setManagedTokenSupplyExclusions",
      "docs": [
        "Replaces the managed token's circulating-supply exclusions with the remaining",
        "token accounts (≤ 20, unique, of the managed mint) and caches their summed",
        "balance; for ONyc also writes the legacy cache. Boss only."
      ],
      "discriminator": [
        71,
        63,
        9,
        25,
        246,
        135,
        238,
        190
      ],
      "accounts": [
        {
          "name": "managedToken",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "managedMint"
        },
        {
          "name": "supplyExclusions",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  117,
                  115,
                  105,
                  111,
                  110,
                  115
                ]
              },
              {
                "kind": "account",
                "path": "managedMint"
              }
            ]
          }
        },
        {
          "name": "legacyExcludedBalance",
          "docs": [
            "written with the same amount; ignored for other mints. Created on first use."
          ],
          "writable": true,
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "setOfferConfigEnabled",
      "docs": [
        "Enables or disables an OfferConfig; boss only."
      ],
      "discriminator": [
        84,
        164,
        255,
        159,
        251,
        129,
        92,
        221
      ],
      "accounts": [
        {
          "name": "offerConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "account",
                "path": "offerConfig.tokenInMint",
                "account": "offerConfig"
              },
              {
                "kind": "account",
                "path": "offerConfig.tokenOutMint",
                "account": "offerConfig"
              },
              {
                "kind": "account",
                "path": "offerConfig.instanceId",
                "account": "offerConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "enabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setOfferDisabled",
      "docs": [
        "Enables or disables one offer.",
        "",
        "Boss or admins can disable an offer. Only boss can re-enable it."
      ],
      "discriminator": [
        250,
        160,
        113,
        13,
        46,
        252,
        4,
        86
      ],
      "accounts": [
        {
          "name": "offer",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "signer",
          "signer": true
        }
      ],
      "args": [
        {
          "name": "disabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setOfferPressureState",
      "docs": [
        "Boss-configured pair pressure tracking, independent of NAV/PropAmm quote selection."
      ],
      "discriminator": [
        186,
        149,
        170,
        101,
        65,
        51,
        158,
        127
      ],
      "accounts": [
        {
          "name": "offerConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "account",
                "path": "offerConfig.tokenInMint",
                "account": "offerConfig"
              },
              {
                "kind": "account",
                "path": "offerConfig.tokenOutMint",
                "account": "offerConfig"
              },
              {
                "kind": "account",
                "path": "offerConfig.instanceId",
                "account": "offerConfig"
              }
            ]
          }
        },
        {
          "name": "quoter",
          "relations": [
            "offerConfig"
          ]
        },
        {
          "name": "propAmmState",
          "optional": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "setOnycMint",
      "docs": [
        "Sets the Onyc mint in the state.",
        "",
        "Delegates to `state_operations::set_onyc_mint` to change the Onyc mint.",
        "Only the boss can call this instruction to set the Onyc mint.",
        "Emits an `ONycMintUpdatedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `SetOnycMint`."
      ],
      "discriminator": [
        177,
        83,
        119,
        179,
        44,
        141,
        201,
        24
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Program state account containing the ONyc mint configuration",
            "",
            "Must be mutable to allow ONyc mint updates and have the boss account",
            "as the authorized signer for mint configuration management."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to configure the ONyc mint"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "onycMint",
          "docs": [
            "The ONyc token mint account to be set in program state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "setPricerEnabled",
      "docs": [
        "Enables or disables a Pricer; boss only."
      ],
      "discriminator": [
        73,
        86,
        202,
        27,
        149,
        58,
        205,
        108
      ],
      "accounts": [
        {
          "name": "pricer",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "enabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setPropAmmCadenceU0Max",
      "docs": [
        "Sets a modular Prop AMM state's cadence start shift for both directions (`u0 max`,",
        "scale 10_000, at most 10_000, starting haircut below 100%; 0 disables it),",
        "keeping its config and pressure; boss only."
      ],
      "discriminator": [
        245,
        219,
        6,
        251,
        88,
        59,
        93,
        250
      ],
      "accounts": [
        {
          "name": "propAmmState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109
                ]
              },
              {
                "kind": "account",
                "path": "propAmmState.quoter",
                "account": "propAmmState"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "cadenceU0MaxScaled",
          "type": "u32"
        }
      ]
    },
    {
      "name": "setQuoterEnabled",
      "docs": [
        "Enables or disables a Quoter; boss only."
      ],
      "discriminator": [
        122,
        60,
        105,
        125,
        209,
        9,
        184,
        211
      ],
      "accounts": [
        {
          "name": "quoter",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "enabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setRedemptionOfferDisabled",
      "discriminator": [
        44,
        130,
        57,
        167,
        162,
        117,
        37,
        107
      ],
      "accounts": [
        {
          "name": "redemptionOffer",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenInMint",
                "account": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenOutMint",
                "account": "redemptionOffer"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "signer",
          "signer": true
        }
      ],
      "args": [
        {
          "name": "disabled",
          "type": "bool"
        }
      ]
    },
    {
      "name": "setWorker",
      "docs": [
        "Sets the worker authorized for redemption processing and BUFFER settlement.",
        "",
        "# Arguments",
        "- `ctx`: Context for `SetWorker`.",
        "- `new_worker`: Public key of the new worker."
      ],
      "discriminator": [
        36,
        210,
        154,
        242,
        201,
        126,
        112,
        33
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Global state containing the worker configuration."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "Boss authorized to configure the worker."
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newWorker",
          "type": "pubkey"
        }
      ]
    },
    {
      "name": "settleBuffer",
      "docs": [
        "Settles BUFFER accrual and refreshes market stats without a trade.",
        "Only the configured worker may call this instruction."
      ],
      "discriminator": [
        196,
        144,
        145,
        221,
        54,
        210,
        224,
        9
      ],
      "accounts": [
        {
          "name": "state",
          "docs": [
            "Global state containing worker, ONyc mint, and main-offer configuration."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "worker",
          "docs": [
            "Worker authorized to settle BUFFER and payer for market-stats initialization."
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "onycMint",
          "docs": [
            "ONyc mint whose supply is increased by BUFFER accrual."
          ],
          "writable": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "Token program controlling the ONyc mint and BUFFER vault accounts."
          ]
        },
        {
          "name": "systemProgram",
          "docs": [
            "System program used if market stats must be initialized."
          ],
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true
        },
        {
          "name": "circulatingSupplyExcludedBalance"
        }
      ],
      "args": []
    },
    {
      "name": "settleManagedTokenBuffer",
      "docs": [
        "Worker-only per-mint BUFFER settlement for any registered mint, ONyc included.",
        "Independent of the legacy singleton BUFFER."
      ],
      "discriminator": [
        117,
        64,
        145,
        103,
        236,
        3,
        89,
        32
      ],
      "accounts": [
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "state",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedMint"
                  }
                ]
              }
            },
            {
              "name": "managedMint",
              "docs": [
                "Program control in the configured direct or multisig mode is checked before accrual."
              ],
              "writable": true
            },
            {
              "name": "mintAuthority",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      105,
                      110,
                      116,
                      95,
                      97,
                      117,
                      116,
                      104,
                      111,
                      114,
                      105,
                      116,
                      121
                    ]
                  }
                ]
              }
            },
            {
              "name": "mintMultisig",
              "docs": [
                "equal it; omitted for direct PDA minting. See `utils::program_minter`."
              ],
              "optional": true
            },
            {
              "name": "tokenProgram"
            },
            {
              "name": "bufferState",
              "docs": [
                "and embedded mint. Standalone operations require initialized state."
              ],
              "writable": true
            },
            {
              "name": "bufferPricer",
              "docs": [
                "Canonical USD instance-zero Pricer driving accrual and reporting valuation."
              ],
              "optional": true
            },
            {
              "name": "reserveToken",
              "writable": true
            },
            {
              "name": "managementToken",
              "writable": true
            },
            {
              "name": "performanceToken",
              "writable": true
            }
          ]
        },
        {
          "name": "worker",
          "signer": true
        },
        {
          "name": "marketStats",
          "docs": [
            "ignored otherwise."
          ],
          "writable": true
        },
        {
          "name": "legacyMarketStats",
          "docs": [
            "mint is ONyc and refreshed from the canonical Pricer once it exists (address",
            "validated in the handler); ignored for other mints."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "supplyExclusions",
          "docs": [
            "may be absent except for ONyc."
          ]
        }
      ],
      "args": []
    },
    {
      "name": "settleManagedTokenBufferForBridge",
      "docs": [
        "Per-mint BUFFER settlement signed by the mint's configured bridge settler (a",
        "bridge pool's signer PDA, by CPI) before every bridge mint or burn.",
        "`supply_change` is the mint or burn the pool makes right after; the next",
        "accrual starts from the supply after it."
      ],
      "discriminator": [
        137,
        254,
        248,
        66,
        60,
        73,
        130,
        240
      ],
      "accounts": [
        {
          "name": "settler",
          "signer": true
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "state",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedMint"
                  }
                ]
              }
            },
            {
              "name": "managedMint",
              "docs": [
                "Program control in the configured direct or multisig mode is checked before accrual."
              ],
              "writable": true
            },
            {
              "name": "mintAuthority",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      105,
                      110,
                      116,
                      95,
                      97,
                      117,
                      116,
                      104,
                      111,
                      114,
                      105,
                      116,
                      121
                    ]
                  }
                ]
              }
            },
            {
              "name": "mintMultisig",
              "docs": [
                "equal it; omitted for direct PDA minting. See `utils::program_minter`."
              ],
              "optional": true
            },
            {
              "name": "tokenProgram"
            },
            {
              "name": "bufferState",
              "docs": [
                "and embedded mint. Standalone operations require initialized state."
              ],
              "writable": true
            },
            {
              "name": "bufferPricer",
              "docs": [
                "Canonical USD instance-zero Pricer driving accrual and reporting valuation."
              ],
              "optional": true
            },
            {
              "name": "reserveToken",
              "writable": true
            },
            {
              "name": "managementToken",
              "writable": true
            },
            {
              "name": "performanceToken",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true
        },
        {
          "name": "legacyMarketStats",
          "writable": true,
          "optional": true
        },
        {
          "name": "supplyExclusions"
        }
      ],
      "args": [
        {
          "name": "supplyChange",
          "type": {
            "defined": {
              "name": "bridgeSupplyChange"
            }
          }
        }
      ]
    },
    {
      "name": "switchOnycBufferToPerMint",
      "docs": [
        "Boss-only, one-way switch of ONyc's active BUFFER from the legacy singleton to",
        "its per-mint BUFFER; afterwards only the per-mint BUFFER accrues ONyc."
      ],
      "discriminator": [
        101,
        76,
        82,
        107,
        123,
        235,
        14,
        86
      ],
      "accounts": [
        {
          "name": "state",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "Pays for any per-mint BUFFER vault ATA that does not exist yet."
          ],
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "managedToken",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        },
        {
          "name": "onycMint",
          "writable": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "mintMultisig",
          "optional": true
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "bufferPricer",
          "docs": [
            "Canonical USD instance-zero ONyc Pricer valuing the final legacy accrual."
          ]
        },
        {
          "name": "legacyBufferState",
          "writable": true
        },
        {
          "name": "legacyReserveToken",
          "writable": true
        },
        {
          "name": "legacyManagementToken",
          "writable": true
        },
        {
          "name": "legacyPerformanceToken",
          "writable": true
        },
        {
          "name": "bufferState",
          "writable": true
        },
        {
          "name": "reserveVault",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        },
        {
          "name": "managementFeeVault",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  109,
                  101,
                  110,
                  116
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        },
        {
          "name": "performanceFeeVault",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  112,
                  101,
                  114,
                  102,
                  111,
                  114,
                  109,
                  97,
                  110,
                  99,
                  101
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        },
        {
          "name": "reserveToken",
          "docs": [
            "The per-mint BUFFER vaults' ONyc ATAs, created at the boss's expense when",
            "missing: every ONyc supply change after the switch accrues into them."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "reserveVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "managementToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "managementFeeVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "performanceToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "performanceFeeVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": []
    },
    {
      "name": "syncOnycPricerFromMainOffer",
      "docs": [
        "Copies the legacy main offer's vectors into ONyc's canonical Pricer, unchanged;",
        "boss only, before the one-way BUFFER switch."
      ],
      "discriminator": [
        150,
        252,
        0,
        26,
        38,
        159,
        150,
        127
      ],
      "accounts": [
        {
          "name": "pricer",
          "writable": true
        },
        {
          "name": "mainOffer"
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "takeOffer",
      "docs": [
        "Execute an offer using reusable model accounts.",
        "Supports permissioned and permissionless NAV in both directions, with shared BUFFER accounting",
        "and independent source/output and destination/input vaults.",
        "Permissionless execution routes through the canonical intermediary PDA.",
        "Permissionless Prop AMM uses symmetric curve pricing; NAV offers may link pair pressure.",
        "Buys use inventory or mint; sells retain input in a destination or burn it.",
        "Buy destinations can refill configured TVL targets. Instant offers only; Worker",
        "offers execute through fulfillment requests.",
        "V2 entrypoints and their account lists remain unchanged."
      ],
      "discriminator": [
        128,
        156,
        242,
        207,
        237,
        192,
        103,
        240
      ],
      "accounts": [
        {
          "name": "config",
          "accounts": [
            {
              "name": "offerConfig",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      111,
                      102,
                      102,
                      101,
                      114,
                      95,
                      99,
                      111,
                      110,
                      102,
                      105,
                      103
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.tokenInMint",
                    "account": "offerConfig"
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.tokenOutMint",
                    "account": "offerConfig"
                  },
                  {
                    "kind": "account",
                    "path": "offerConfig.instanceId",
                    "account": "offerConfig"
                  }
                ]
              }
            },
            {
              "name": "managedToken",
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      109,
                      97,
                      110,
                      97,
                      103,
                      101,
                      100,
                      95,
                      116,
                      111,
                      107,
                      101,
                      110
                    ]
                  },
                  {
                    "kind": "account",
                    "path": "managedToken.managedMint",
                    "account": "managedTokenConfig"
                  }
                ]
              }
            },
            {
              "name": "pricer",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "quoter",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "feeConfig",
              "docs": [
                "Re-checked against the offer's input decimals, which execution also checks",
                "against the input mint."
              ],
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "proceedsVault",
              "relations": [
                "offerConfig"
              ]
            },
            {
              "name": "feeVault",
              "relations": [
                "feeConfig"
              ]
            }
          ]
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "userTokenIn",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "userTokenOut",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "proceedsTokenIn",
          "writable": true,
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "config.proceedsVault",
                "account": "takeOfferConfigAccounts"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "feeTokenIn",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "config.feeVault",
                "account": "takeOfferConfigAccounts"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "mintAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "buffer",
          "accounts": [
            {
              "name": "bufferState",
              "docs": [
                "used whenever it is the active BUFFER. A substitute cannot bypass initialized",
                "accrual. ONyc before the one-way switch accrues the legacy accounts below."
              ],
              "writable": true
            },
            {
              "name": "bufferPricer",
              "docs": [
                "Canonical USD instance-zero Pricer, required for initialized per-mint BUFFER,",
                "and for token-wide liquidity targets or market stats when the offer selects",
                "another Pricer. The offer's selected Pricer does not control token-wide values."
              ],
              "optional": true
            },
            {
              "name": "marketStats",
              "docs": [
                "ignored otherwise."
              ],
              "writable": true
            },
            {
              "name": "legacyMarketStats",
              "docs": [
                "when the managed mint is ONyc, which always refreshes it from the canonical",
                "Pricer (address validated in the handler, created on first use with `user`",
                "paying); ignored for other mints."
              ],
              "writable": true,
              "optional": true
            },
            {
              "name": "supplyExclusions",
              "docs": [
                "(liquidity targets and market stats); may be absent except for ONyc."
              ]
            },
            {
              "name": "bufferReserveToken",
              "writable": true
            },
            {
              "name": "bufferManagementToken",
              "writable": true
            },
            {
              "name": "bufferPerformanceToken",
              "writable": true
            },
            {
              "name": "mintMultisig",
              "docs": [
                "equal it; omitted for direct PDA minting. See `utils::program_minter`."
              ],
              "optional": true
            },
            {
              "name": "legacyBufferState",
              "docs": [
                "one-way BUFFER switch, which it then accrues; ignored afterwards and for other",
                "mints. Clients can supply it alongside the per-mint BUFFER accounts at all",
                "times, so the switch needs no account changes."
              ],
              "writable": true,
              "optional": true
            },
            {
              "name": "legacyBufferReserveToken",
              "writable": true,
              "optional": true
            },
            {
              "name": "legacyBufferManagementToken",
              "writable": true,
              "optional": true
            },
            {
              "name": "legacyBufferPerformanceToken",
              "writable": true,
              "optional": true
            }
          ]
        },
        {
          "name": "instructionsSysvar",
          "address": "Sysvar1nstructions1111111111111111111111111"
        },
        {
          "name": "user",
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "custody",
          "accounts": [
            {
              "name": "propAmmState",
              "docs": [
                "Required exactly when OfferConfig.pressure_state is configured, including",
                "linked NAV offers. Validated against the stored reference and mint pair."
              ],
              "writable": true,
              "optional": true
            },
            {
              "name": "sourceVault",
              "optional": true
            },
            {
              "name": "sourceTokenOut",
              "writable": true,
              "optional": true
            },
            {
              "name": "destinationVault",
              "optional": true
            },
            {
              "name": "destinationTokenIn",
              "writable": true,
              "optional": true
            },
            {
              "name": "haircutVault",
              "optional": true
            },
            {
              "name": "haircutTokenIn",
              "writable": true,
              "optional": true
            }
          ]
        },
        {
          "name": "permissionlessAuthority",
          "docs": [
            "(required by them); its ATAs' stored authorities are checked before execution."
          ],
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  101,
                  114,
                  109,
                  105,
                  115,
                  115,
                  105,
                  111,
                  110,
                  108,
                  101,
                  115,
                  115,
                  45,
                  49
                ]
              }
            ]
          }
        },
        {
          "name": "permissionlessTokenIn",
          "writable": true,
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "permissionlessAuthority"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "permissionlessTokenOut",
          "writable": true,
          "optional": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "permissionlessAuthority"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        }
      ],
      "args": [
        {
          "name": "grossInputAmount",
          "type": "u64"
        },
        {
          "name": "minimumAmountOut",
          "type": "u64"
        },
        {
          "name": "deadline",
          "type": "u64"
        },
        {
          "name": "approvalMessage",
          "type": {
            "option": {
              "defined": {
                "name": "approvalMessage"
              }
            }
          }
        }
      ]
    },
    {
      "name": "takeOfferPermissionlessV2",
      "docs": [
        "Takes an offer through the V2 permissionless route without approval verification.",
        "",
        "This instruction has no approval-message argument or instructions-sysvar account."
      ],
      "discriminator": [
        250,
        180,
        68,
        89,
        124,
        124,
        31,
        250
      ],
      "accounts": [
        {
          "name": "offer",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "vaultAuthority"
        },
        {
          "name": "vaultTokenInAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenOutAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "permissionlessAuthority"
        },
        {
          "name": "permissionlessTokenInAccount",
          "writable": true
        },
        {
          "name": "permissionlessTokenOutAccount",
          "writable": true
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "userTokenInAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "userTokenOutAccount",
          "writable": true
        },
        {
          "name": "redemptionOffer"
        },
        {
          "name": "redemptionVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultTokenInAccount",
          "writable": true
        },
        {
          "name": "offerProceedsVault",
          "writable": true
        },
        {
          "name": "offerProceedsTokenInAccount",
          "writable": true
        },
        {
          "name": "permissionlessOfferFeeVault",
          "writable": true
        },
        {
          "name": "permissionlessOfferFeeTokenInAccount",
          "writable": true
        },
        {
          "name": "mintAuthority"
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true
        },
        {
          "name": "circulatingSupplyExcludedBalance"
        },
        {
          "name": "user",
          "writable": true,
          "signer": true
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "mainOffer"
        }
      ],
      "args": [
        {
          "name": "tokenInAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "takeOfferV2",
      "discriminator": [
        203,
        29,
        22,
        81,
        189,
        205,
        210,
        60
      ],
      "accounts": [
        {
          "name": "offer",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "vaultAuthority"
        },
        {
          "name": "vaultTokenInAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "vaultTokenOutAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenOutProgram"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "tokenInMint",
          "writable": true
        },
        {
          "name": "tokenInProgram"
        },
        {
          "name": "tokenOutMint",
          "writable": true
        },
        {
          "name": "tokenOutProgram"
        },
        {
          "name": "userTokenInAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "user"
              },
              {
                "kind": "account",
                "path": "tokenInProgram"
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "userTokenOutAccount",
          "writable": true
        },
        {
          "name": "redemptionOffer"
        },
        {
          "name": "redemptionVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "redemptionVaultTokenInAccount",
          "writable": true
        },
        {
          "name": "offerProceedsVault",
          "writable": true
        },
        {
          "name": "offerProceedsTokenInAccount",
          "writable": true
        },
        {
          "name": "offerFeeVault",
          "writable": true
        },
        {
          "name": "offerFeeTokenInAccount",
          "writable": true
        },
        {
          "name": "mintAuthority"
        },
        {
          "name": "bufferAccounts",
          "accounts": [
            {
              "name": "bufferState",
              "writable": true,
              "pda": {
                "seeds": [
                  {
                    "kind": "const",
                    "value": [
                      98,
                      117,
                      102,
                      102,
                      101,
                      114,
                      95,
                      115,
                      116,
                      97,
                      116,
                      101
                    ]
                  }
                ]
              }
            },
            {
              "name": "reserveVaultOnycAccount",
              "writable": true
            },
            {
              "name": "managementFeeVaultOnycAccount",
              "writable": true
            },
            {
              "name": "performanceFeeVaultOnycAccount",
              "writable": true
            }
          ]
        },
        {
          "name": "marketStats",
          "writable": true
        },
        {
          "name": "circulatingSupplyExcludedBalance"
        },
        {
          "name": "instructionsSysvar"
        },
        {
          "name": "user",
          "writable": true,
          "signer": true
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "mainOffer"
        }
      ],
      "args": [
        {
          "name": "tokenInAmount",
          "type": "u64"
        },
        {
          "name": "approvalMessage",
          "type": {
            "option": {
              "defined": {
                "name": "approvalMessage"
              }
            }
          }
        }
      ]
    },
    {
      "name": "transferMintAuthorityToBoss",
      "docs": [
        "Transfers mint authority from a program-derived PDA back to the boss.",
        "",
        "Delegates to `mint_authority::transfer_mint_authority_to_boss`.",
        "Only the boss can call this instruction to recover mint authority for a specific token.",
        "This serves as an emergency recovery mechanism.",
        "Emits a `MintAuthorityTransferredToBossEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `TransferMintAuthorityToBoss`."
      ],
      "discriminator": [
        197,
        61,
        42,
        52,
        70,
        93,
        30,
        125
      ],
      "accounts": [
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to recover mint authority",
            "",
            "Must be the current boss stored in program state and sign the transaction",
            "to authorize the mint authority transfer."
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss validation"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "mint",
          "docs": [
            "The token mint whose authority will be transferred to the boss",
            "",
            "Must currently have the program PDA as its mint authority. The mint",
            "will be updated to have the boss as the new mint authority."
          ],
          "writable": true
        },
        {
          "name": "mintAuthority",
          "docs": [
            "Program-derived account that currently holds mint authority",
            "",
            "This PDA must be the current mint authority for the token. The program",
            "uses this PDA's signature to authorize transferring authority to the boss."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "SPL Token program for mint authority operations"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "transferMintAuthorityToProgram",
      "docs": [
        "Transfers mint authority from the boss to a program-derived PDA.",
        "",
        "Delegates to `mint_authority::transfer_mint_authority_to_program`.",
        "Only the boss can call this instruction to transfer mint authority for a specific token.",
        "The PDA is derived from the MINT_AUTHORITY seed and can later be used to mint tokens.",
        "Emits a `MintAuthorityTransferredToProgramEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `TransferMintAuthorityToProgram`."
      ],
      "discriminator": [
        98,
        112,
        50,
        135,
        53,
        6,
        149,
        232
      ],
      "accounts": [
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to transfer mint authority",
            "",
            "Must be the current boss stored in program state and currently hold",
            "mint authority for the specified token."
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss validation"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "mint",
          "docs": [
            "The token mint whose authority will be transferred to the program",
            "",
            "Must currently have the boss as its mint authority. After the transfer,",
            "the program PDA will be able to mint tokens programmatically."
          ],
          "writable": true
        },
        {
          "name": "mintAuthority",
          "docs": [
            "Program-derived account that will become the new mint authority",
            "",
            "This PDA will receive mint authority and enable the program to mint",
            "tokens directly for controlled supply management operations."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  105,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram",
          "docs": [
            "SPL Token program for mint authority operations"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "unregisterManagedToken",
      "docs": [
        "Removes a disabled managed-token registration that has no per-mint BUFFER and",
        "no market stats selected, refunding its rent; ONyc cannot be removed. Boss only."
      ],
      "discriminator": [
        162,
        245,
        247,
        223,
        110,
        217,
        197,
        29
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "bufferState",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "unsetManagedTokenMarketStats",
      "docs": [
        "Clears the managed token's MarketStats selection; boss only."
      ],
      "discriminator": [
        237,
        213,
        128,
        106,
        83,
        250,
        132,
        94
      ],
      "accounts": [
        {
          "name": "managedToken",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  109,
                  97,
                  110,
                  97,
                  103,
                  101,
                  100,
                  95,
                  116,
                  111,
                  107,
                  101,
                  110
                ]
              },
              {
                "kind": "account",
                "path": "managedToken.managedMint",
                "account": "managedTokenConfig"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "updateCirculatingSupplyExcludedBalance",
      "docs": [
        "Refreshes the cached excluded ONyc balance from the configured owner ATAs",
        "until per-mint exclusions are configured. Afterward, use",
        "`refresh_managed_token_supply_exclusions`."
      ],
      "discriminator": [
        3,
        26,
        180,
        255,
        32,
        146,
        247,
        85
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "onycMint",
          "relations": [
            "state"
          ]
        },
        {
          "name": "excludedAccounts",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  97,
                  99,
                  99,
                  111,
                  117,
                  110,
                  116,
                  115
                ]
              }
            ]
          }
        },
        {
          "name": "circulatingSupplyExcludedBalance",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  105,
                  114,
                  99,
                  95,
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  95,
                  98,
                  97,
                  108,
                  97,
                  110,
                  99,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "signer",
          "writable": true,
          "signer": true
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        },
        {
          "name": "supplyExclusions",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  117,
                  112,
                  112,
                  108,
                  121,
                  95,
                  101,
                  120,
                  99,
                  108,
                  117,
                  115,
                  105,
                  111,
                  110,
                  115
                ]
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ]
          }
        }
      ],
      "args": []
    },
    {
      "name": "updateFeeConfig",
      "docs": [
        "Updates a FeeConfig's rate, minimum fee and Fee-kind vault; boss only."
      ],
      "discriminator": [
        104,
        184,
        103,
        242,
        88,
        151,
        107,
        20
      ],
      "accounts": [
        {
          "name": "feeConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  101,
                  101,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "account",
                "path": "feeConfig.instanceId",
                "account": "feeConfig"
              }
            ]
          }
        },
        {
          "name": "feeVault"
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "basisPoints",
          "type": "u16"
        },
        {
          "name": "minimumFeeAmount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "updateOfferConfig",
      "docs": [
        "Replaces an offer's Pricer, quoter, pressure link, fee config and vaults with",
        "the creation rules; mints, instance ID, access and execution stay immutable. Boss only."
      ],
      "discriminator": [
        122,
        202,
        139,
        235,
        177,
        37,
        50,
        11
      ],
      "accounts": [
        {
          "name": "offerConfig",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114,
                  95,
                  99,
                  111,
                  110,
                  102,
                  105,
                  103
                ]
              },
              {
                "kind": "account",
                "path": "offerConfig.tokenInMint",
                "account": "offerConfig"
              },
              {
                "kind": "account",
                "path": "offerConfig.tokenOutMint",
                "account": "offerConfig"
              },
              {
                "kind": "account",
                "path": "offerConfig.instanceId",
                "account": "offerConfig"
              }
            ]
          }
        },
        {
          "name": "pricer",
          "docs": [
            "Any enabled Pricer instance of the offer's managed mint."
          ]
        },
        {
          "name": "quoter"
        },
        {
          "name": "propAmmState",
          "optional": true
        },
        {
          "name": "feeConfig",
          "docs": [
            "Must be for the offer's input token decimals."
          ]
        },
        {
          "name": "proceedsVault"
        },
        {
          "name": "sourceVault",
          "optional": true
        },
        {
          "name": "destinationVault",
          "optional": true
        },
        {
          "name": "haircutVault",
          "docs": [
            "Haircut-kind vault; required exactly for Prop AMM sells without a destination."
          ],
          "optional": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": []
    },
    {
      "name": "updateOfferFee",
      "docs": [
        "Updates the fee basis points for an offer.",
        "",
        "Delegates to `offer::update_offer_fee`.",
        "Allows the boss to modify the fee charged when users take the offer.",
        "Emits a `OfferFeeUpdatedEvent` upon success.",
        "",
        "# Arguments",
        "- `ctx`: Context for `UpdateOfferFee`.",
        "- `new_fee_basis_points`: New fee in basis points, capped at 1000 bps (10%)."
      ],
      "discriminator": [
        254,
        162,
        70,
        248,
        117,
        70,
        197,
        118
      ],
      "accounts": [
        {
          "name": "offer",
          "docs": [
            "The offer account whose fee will be updated",
            "",
            "This account is validated as a PDA derived from token mint addresses",
            "and contains the fee configuration to be modified."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint account for offer validation"
          ]
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint account for offer validation"
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to update offer fees"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newFeeBasisPoints",
          "type": "u16"
        }
      ]
    },
    {
      "name": "updateOfferPermissionlessFee",
      "docs": [
        "Updates the fee basis points used only by permissionless offer execution.",
        "",
        "Delegates to `offer::update_offer_permissionless_fee`."
      ],
      "discriminator": [
        211,
        4,
        141,
        85,
        85,
        236,
        195,
        34
      ],
      "accounts": [
        {
          "name": "offer",
          "docs": [
            "The offer account whose permissionless fee will be updated."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "tokenInMint"
              },
              {
                "kind": "account",
                "path": "tokenOutMint"
              }
            ]
          }
        },
        {
          "name": "tokenInMint",
          "docs": [
            "The input token mint account for offer validation."
          ]
        },
        {
          "name": "tokenOutMint",
          "docs": [
            "The output token mint account for offer validation."
          ]
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization."
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to update offer fees."
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newFeeBasisPointsPermissionless",
          "type": "u16"
        }
      ]
    },
    {
      "name": "updatePropAmmConfig",
      "docs": [
        "Replaces a modular Prop AMM state's configuration, keeping its pair and",
        "accumulated pressure; boss only."
      ],
      "discriminator": [
        217,
        4,
        158,
        192,
        46,
        17,
        11,
        142
      ],
      "accounts": [
        {
          "name": "propAmmState",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  112,
                  95,
                  97,
                  109,
                  109
                ]
              },
              {
                "kind": "account",
                "path": "propAmmState.quoter",
                "account": "propAmmState"
              }
            ]
          }
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "config",
          "type": {
            "defined": {
              "name": "propAmmConfig"
            }
          }
        }
      ]
    },
    {
      "name": "updateRedemptionOfferFee",
      "docs": [
        "Updates the fee configuration for a specific redemption offer.",
        "",
        "This instruction allows the boss to modify the fee charged when fulfilling",
        "redemption requests for a specific redemption offer. Only the boss can call this instruction.",
        "",
        "# Arguments",
        "* `ctx` - The instruction context",
        "* `new_fee_basis_points` - New fee in basis points, capped at 1000 bps (10%).",
        "",
        "# Access Control",
        "- Boss only"
      ],
      "discriminator": [
        73,
        11,
        35,
        194,
        219,
        147,
        159,
        3
      ],
      "accounts": [
        {
          "name": "redemptionOffer",
          "docs": [
            "The redemption offer account whose configuration will be updated."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenInMint",
                "account": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenOutMint",
                "account": "redemptionOffer"
              }
            ]
          }
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to update redemption offer fees"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newFeeBasisPoints",
          "type": "u16"
        }
      ]
    },
    {
      "name": "updateRedemptionOfferPropAmmSellFee",
      "docs": [
        "Updates the fee basis points used only by Prop AMM sell-side redemptions."
      ],
      "discriminator": [
        160,
        118,
        162,
        32,
        102,
        148,
        239,
        5
      ],
      "accounts": [
        {
          "name": "redemptionOffer",
          "docs": [
            "The redemption offer account whose configuration will be updated."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenInMint",
                "account": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenOutMint",
                "account": "redemptionOffer"
              }
            ]
          }
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to update redemption offer fees"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newFeeBasisPointsPropAmmSell",
          "type": "u16"
        }
      ]
    },
    {
      "name": "updateRedemptionOfferVaultTarget",
      "discriminator": [
        182,
        79,
        179,
        178,
        68,
        172,
        197,
        1
      ],
      "accounts": [
        {
          "name": "redemptionOffer",
          "docs": [
            "The redemption offer account whose configuration will be updated."
          ],
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  100,
                  101,
                  109,
                  112,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  102,
                  102,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenInMint",
                "account": "redemptionOffer"
              },
              {
                "kind": "account",
                "path": "redemptionOffer.tokenOutMint",
                "account": "redemptionOffer"
              }
            ]
          }
        },
        {
          "name": "state",
          "docs": [
            "Program state account containing boss authorization"
          ],
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "docs": [
            "The boss account authorized to update redemption offer fees"
          ],
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "newVaultTargetBps",
          "type": "u16"
        }
      ]
    },
    {
      "name": "updateVaultConfig",
      "docs": [
        "Updates a VaultConfig's withdrawal destination, refill target and refill share;",
        "boss only."
      ],
      "discriminator": [
        122,
        3,
        21,
        222,
        158,
        255,
        238,
        157
      ],
      "accounts": [
        {
          "name": "vault",
          "writable": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "boss",
          "signer": true,
          "relations": [
            "state"
          ]
        }
      ],
      "args": [
        {
          "name": "withdrawalDestination",
          "type": "pubkey"
        },
        {
          "name": "refillTargetBps",
          "type": "u16"
        },
        {
          "name": "refillShareBps",
          "type": "u16"
        },
        {
          "name": "hardWallTargetBps",
          "type": "u16"
        }
      ]
    },
    {
      "name": "withdrawConfigurableVault",
      "discriminator": [
        255,
        81,
        28,
        61,
        192,
        180,
        29,
        13
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "caller",
          "writable": true,
          "signer": true
        },
        {
          "name": "configurableVault",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  99,
                  111,
                  110,
                  102,
                  105,
                  103,
                  117,
                  114,
                  97,
                  98,
                  108,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116
                ]
              },
              {
                "kind": "arg",
                "path": "kind"
              }
            ]
          }
        },
        {
          "name": "vaultTokenAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "configurableVault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "mint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "destination"
        },
        {
          "name": "destinationTokenAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "destination"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "mint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "mint"
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "kind",
          "type": {
            "defined": {
              "name": "configurableVaultKind"
            }
          }
        },
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "withdrawReserveVault",
      "docs": [
        "Withdraws ONyc from the BUFFER reserve vault.",
        "",
        "Callable by boss only."
      ],
      "discriminator": [
        224,
        37,
        127,
        12,
        213,
        154,
        179,
        98
      ],
      "accounts": [
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "bufferState",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  98,
                  117,
                  102,
                  102,
                  101,
                  114,
                  95,
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "reserveVaultAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  114,
                  101,
                  115,
                  101,
                  114,
                  118,
                  101,
                  95,
                  118,
                  97,
                  117,
                  108,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ]
          }
        },
        {
          "name": "onycMint",
          "relations": [
            "state",
            "bufferState"
          ]
        },
        {
          "name": "bossOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "boss"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "reserveVaultOnycAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "reserveVaultAuthority"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "onycMint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "boss",
          "writable": true,
          "signer": true,
          "relations": [
            "state"
          ]
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    },
    {
      "name": "withdrawVaultConfig",
      "docs": [
        "Withdraw to the configured destination; Liquidity/BufferReserve require the boss.",
        "Fee/Proceeds permit any caller. Zero amount withdraws the full balance."
      ],
      "discriminator": [
        17,
        104,
        75,
        194,
        255,
        254,
        175,
        211
      ],
      "accounts": [
        {
          "name": "vault"
        },
        {
          "name": "mint"
        },
        {
          "name": "vaultTokenAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "vault"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "mint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "destination"
        },
        {
          "name": "destinationTokenAccount",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "account",
                "path": "destination"
              },
              {
                "kind": "account",
                "path": "tokenProgram"
              },
              {
                "kind": "account",
                "path": "mint"
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                140,
                151,
                37,
                143,
                78,
                36,
                137,
                241,
                187,
                61,
                16,
                41,
                20,
                142,
                13,
                131,
                11,
                90,
                19,
                153,
                218,
                255,
                16,
                132,
                4,
                142,
                123,
                216,
                219,
                233,
                248,
                89
              ]
            }
          }
        },
        {
          "name": "caller",
          "writable": true,
          "signer": true
        },
        {
          "name": "state",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  115,
                  116,
                  97,
                  116,
                  101
                ]
              }
            ]
          }
        },
        {
          "name": "tokenProgram"
        },
        {
          "name": "associatedTokenProgram",
          "address": "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "amount",
          "type": "u64"
        }
      ]
    }
  ],
  "accounts": [
    {
      "name": "bufferState",
      "discriminator": [
        90,
        178,
        221,
        223,
        231,
        223,
        64,
        105
      ]
    },
    {
      "name": "circulatingSupplyExcludedAccounts",
      "discriminator": [
        253,
        157,
        119,
        194,
        173,
        214,
        166,
        155
      ]
    },
    {
      "name": "circulatingSupplyExcludedBalance",
      "discriminator": [
        148,
        113,
        150,
        192,
        170,
        44,
        10,
        140
      ]
    },
    {
      "name": "configurableVault",
      "discriminator": [
        208,
        230,
        235,
        106,
        163,
        86,
        250,
        199
      ]
    },
    {
      "name": "feeConfig",
      "discriminator": [
        143,
        52,
        146,
        187,
        219,
        123,
        76,
        155
      ]
    },
    {
      "name": "fulfillmentRequest",
      "discriminator": [
        135,
        168,
        111,
        197,
        190,
        176,
        114,
        158
      ]
    },
    {
      "name": "managedTokenBufferState",
      "discriminator": [
        160,
        43,
        104,
        10,
        81,
        38,
        108,
        208
      ]
    },
    {
      "name": "managedTokenConfig",
      "discriminator": [
        69,
        248,
        126,
        154,
        69,
        201,
        254,
        127
      ]
    },
    {
      "name": "managedTokenSupplyExclusions",
      "discriminator": [
        66,
        169,
        63,
        254,
        229,
        135,
        85,
        27
      ]
    },
    {
      "name": "marketStats",
      "discriminator": [
        240,
        45,
        182,
        233,
        92,
        118,
        209,
        83
      ]
    },
    {
      "name": "offer",
      "discriminator": [
        215,
        88,
        60,
        71,
        170,
        162,
        73,
        229
      ]
    },
    {
      "name": "offerConfig",
      "discriminator": [
        184,
        81,
        210,
        46,
        31,
        211,
        13,
        43
      ]
    },
    {
      "name": "permissionlessAuthority",
      "discriminator": [
        241,
        34,
        5,
        97,
        43,
        102,
        149,
        52
      ]
    },
    {
      "name": "pricer",
      "discriminator": [
        19,
        0,
        203,
        84,
        178,
        104,
        10,
        160
      ]
    },
    {
      "name": "propAmmPairState",
      "discriminator": [
        83,
        138,
        171,
        182,
        7,
        98,
        212,
        149
      ]
    },
    {
      "name": "propAmmState",
      "discriminator": [
        199,
        83,
        38,
        74,
        186,
        240,
        58,
        139
      ]
    },
    {
      "name": "quoter",
      "discriminator": [
        210,
        248,
        33,
        55,
        31,
        128,
        211,
        20
      ]
    },
    {
      "name": "redemptionOffer",
      "discriminator": [
        170,
        229,
        178,
        15,
        184,
        107,
        140,
        41
      ]
    },
    {
      "name": "redemptionRequest",
      "discriminator": [
        117,
        157,
        214,
        214,
        64,
        160,
        31,
        58
      ]
    },
    {
      "name": "state",
      "discriminator": [
        216,
        146,
        107,
        94,
        104,
        75,
        182,
        177
      ]
    },
    {
      "name": "vaultConfig",
      "discriminator": [
        99,
        86,
        43,
        216,
        184,
        102,
        119,
        77
      ]
    },
    {
      "name": "whitelistEntry",
      "discriminator": [
        51,
        70,
        173,
        81,
        219,
        192,
        234,
        62
      ]
    }
  ],
  "events": [
    {
      "name": "adminAddedEvent",
      "discriminator": [
        68,
        183,
        187,
        200,
        190,
        214,
        20,
        77
      ]
    },
    {
      "name": "adminRemovedEvent",
      "discriminator": [
        226,
        5,
        12,
        53,
        69,
        56,
        172,
        132
      ]
    },
    {
      "name": "adminsClearedEvent",
      "discriminator": [
        202,
        81,
        156,
        32,
        66,
        208,
        159,
        153
      ]
    },
    {
      "name": "allOfferVectorsDeletedEvent",
      "discriminator": [
        13,
        237,
        37,
        22,
        175,
        128,
        178,
        200
      ]
    },
    {
      "name": "allPricerVectorsDeletedEvent",
      "discriminator": [
        166,
        101,
        101,
        246,
        200,
        62,
        141,
        189
      ]
    },
    {
      "name": "approverAddedEvent",
      "discriminator": [
        130,
        197,
        173,
        181,
        53,
        38,
        162,
        134
      ]
    },
    {
      "name": "approverRemovedEvent",
      "discriminator": [
        234,
        1,
        25,
        206,
        97,
        119,
        7,
        23
      ]
    },
    {
      "name": "bossAcceptedEvent",
      "discriminator": [
        11,
        133,
        76,
        152,
        219,
        5,
        220,
        103
      ]
    },
    {
      "name": "bossProposedEvent",
      "discriminator": [
        22,
        117,
        195,
        6,
        169,
        57,
        141,
        17
      ]
    },
    {
      "name": "bufferAccruedEvent",
      "discriminator": [
        142,
        74,
        130,
        231,
        194,
        58,
        5,
        20
      ]
    },
    {
      "name": "bufferBurnedForNavEvent",
      "discriminator": [
        116,
        208,
        135,
        209,
        171,
        149,
        163,
        99
      ]
    },
    {
      "name": "bufferFeeConfigUpdatedEvent",
      "discriminator": [
        222,
        252,
        155,
        30,
        192,
        243,
        117,
        240
      ]
    },
    {
      "name": "bufferGrossYieldUpdatedEvent",
      "discriminator": [
        180,
        139,
        51,
        75,
        136,
        10,
        63,
        87
      ]
    },
    {
      "name": "bufferInitializedEvent",
      "discriminator": [
        20,
        3,
        84,
        4,
        103,
        231,
        3,
        246
      ]
    },
    {
      "name": "circulatingSupplyExcludedAccountsSetEvent",
      "discriminator": [
        120,
        218,
        239,
        105,
        26,
        15,
        181,
        28
      ]
    },
    {
      "name": "circulatingSupplyExcludedBalanceUpdatedEvent",
      "discriminator": [
        247,
        56,
        105,
        146,
        129,
        92,
        134,
        92
      ]
    },
    {
      "name": "configurableVaultDestinationUpdatedEvent",
      "discriminator": [
        175,
        21,
        184,
        75,
        241,
        98,
        227,
        202
      ]
    },
    {
      "name": "configurableVaultWithdrawnEvent",
      "discriminator": [
        248,
        90,
        16,
        109,
        90,
        155,
        34,
        132
      ]
    },
    {
      "name": "feeConfigCreatedEvent",
      "discriminator": [
        52,
        51,
        196,
        215,
        145,
        202,
        119,
        208
      ]
    },
    {
      "name": "feeConfigEnabledSetEvent",
      "discriminator": [
        45,
        141,
        49,
        8,
        90,
        102,
        64,
        159
      ]
    },
    {
      "name": "feeConfigUpdatedEvent",
      "discriminator": [
        139,
        188,
        235,
        116,
        222,
        55,
        95,
        201
      ]
    },
    {
      "name": "fulfillmentRequestCancelledEvent",
      "discriminator": [
        57,
        90,
        174,
        41,
        129,
        38,
        167,
        214
      ]
    },
    {
      "name": "fulfillmentRequestFilledEvent",
      "discriminator": [
        72,
        90,
        9,
        71,
        130,
        201,
        233,
        92
      ]
    },
    {
      "name": "fulfillmentRequestedEvent",
      "discriminator": [
        177,
        25,
        49,
        181,
        163,
        13,
        121,
        114
      ]
    },
    {
      "name": "killSwitchToggledEvent",
      "discriminator": [
        104,
        2,
        90,
        20,
        64,
        132,
        228,
        122
      ]
    },
    {
      "name": "mainOfferUpdatedEvent",
      "discriminator": [
        231,
        184,
        238,
        159,
        91,
        90,
        28,
        198
      ]
    },
    {
      "name": "managedTokenBridgeSettlerSetEvent",
      "discriminator": [
        10,
        134,
        42,
        29,
        29,
        145,
        243,
        62
      ]
    },
    {
      "name": "managedTokenBufferAccruedEvent",
      "discriminator": [
        109,
        30,
        87,
        243,
        220,
        122,
        52,
        212
      ]
    },
    {
      "name": "managedTokenBufferInitializedEvent",
      "discriminator": [
        53,
        119,
        193,
        93,
        166,
        89,
        208,
        188
      ]
    },
    {
      "name": "managedTokenBufferSettingsSetEvent",
      "discriminator": [
        32,
        33,
        245,
        178,
        111,
        96,
        204,
        111
      ]
    },
    {
      "name": "managedTokenBurnedForNavEvent",
      "discriminator": [
        235,
        222,
        153,
        173,
        27,
        34,
        62,
        35
      ]
    },
    {
      "name": "managedTokenEnabledSetEvent",
      "discriminator": [
        124,
        183,
        175,
        204,
        140,
        6,
        233,
        92
      ]
    },
    {
      "name": "managedTokenMarketStatsRefreshedEvent",
      "discriminator": [
        16,
        245,
        141,
        101,
        0,
        227,
        188,
        35
      ]
    },
    {
      "name": "managedTokenMarketStatsSetEvent",
      "discriminator": [
        46,
        117,
        142,
        109,
        143,
        217,
        117,
        183
      ]
    },
    {
      "name": "managedTokenMintLimitsSetEvent",
      "discriminator": [
        200,
        161,
        96,
        112,
        86,
        78,
        76,
        225
      ]
    },
    {
      "name": "managedTokenMintMultisigSetEvent",
      "discriminator": [
        4,
        25,
        193,
        220,
        183,
        249,
        109,
        215
      ]
    },
    {
      "name": "managedTokenRegisteredEvent",
      "discriminator": [
        27,
        121,
        253,
        185,
        11,
        193,
        71,
        240
      ]
    },
    {
      "name": "managedTokenSupplyExclusionsUpdatedEvent",
      "discriminator": [
        182,
        3,
        104,
        234,
        186,
        206,
        19,
        77
      ]
    },
    {
      "name": "managedTokenUnregisteredEvent",
      "discriminator": [
        220,
        197,
        136,
        143,
        94,
        73,
        101,
        39
      ]
    },
    {
      "name": "marketStatsRefreshedEvent",
      "discriminator": [
        125,
        246,
        174,
        224,
        0,
        163,
        111,
        76
      ]
    },
    {
      "name": "maxMintAmountConfiguredEvent",
      "discriminator": [
        148,
        177,
        167,
        17,
        6,
        243,
        15,
        12
      ]
    },
    {
      "name": "maxSupplyConfiguredEvent",
      "discriminator": [
        180,
        54,
        16,
        115,
        92,
        70,
        168,
        123
      ]
    },
    {
      "name": "mintAuthorityTransferredToBossEvent",
      "discriminator": [
        86,
        223,
        255,
        189,
        210,
        62,
        212,
        151
      ]
    },
    {
      "name": "mintAuthorityTransferredToProgramEvent",
      "discriminator": [
        237,
        15,
        101,
        27,
        85,
        70,
        173,
        232
      ]
    },
    {
      "name": "oNycMintUpdatedEvent",
      "discriminator": [
        221,
        248,
        176,
        184,
        134,
        249,
        29,
        1
      ]
    },
    {
      "name": "offerConfigCreatedEvent",
      "discriminator": [
        161,
        157,
        203,
        42,
        160,
        89,
        133,
        210
      ]
    },
    {
      "name": "offerConfigEnabledSetEvent",
      "discriminator": [
        127,
        152,
        36,
        11,
        177,
        18,
        253,
        63
      ]
    },
    {
      "name": "offerConfigUpdatedEvent",
      "discriminator": [
        159,
        116,
        77,
        115,
        241,
        176,
        142,
        255
      ]
    },
    {
      "name": "offerDisabledSetEvent",
      "discriminator": [
        241,
        236,
        239,
        13,
        242,
        26,
        158,
        158
      ]
    },
    {
      "name": "offerExecutedEvent",
      "discriminator": [
        73,
        249,
        246,
        82,
        116,
        145,
        122,
        171
      ]
    },
    {
      "name": "offerFeeUpdatedEvent",
      "discriminator": [
        65,
        77,
        241,
        6,
        23,
        133,
        45,
        180
      ]
    },
    {
      "name": "offerMadeEvent",
      "discriminator": [
        206,
        97,
        61,
        193,
        90,
        177,
        83,
        200
      ]
    },
    {
      "name": "offerPermissionlessFeeUpdatedEvent",
      "discriminator": [
        140,
        216,
        176,
        227,
        74,
        173,
        69,
        147
      ]
    },
    {
      "name": "offerPressureStateSetEvent",
      "discriminator": [
        91,
        15,
        165,
        15,
        239,
        99,
        171,
        207
      ]
    },
    {
      "name": "offerTakenEvent",
      "discriminator": [
        64,
        121,
        49,
        21,
        184,
        132,
        139,
        54
      ]
    },
    {
      "name": "offerTakenPermissionlessEvent",
      "discriminator": [
        201,
        45,
        242,
        200,
        95,
        48,
        126,
        143
      ]
    },
    {
      "name": "offerVaultDepositEvent",
      "discriminator": [
        145,
        212,
        252,
        95,
        149,
        4,
        227,
        27
      ]
    },
    {
      "name": "offerVaultWithdrawEvent",
      "discriminator": [
        29,
        35,
        115,
        218,
        32,
        155,
        211,
        94
      ]
    },
    {
      "name": "offerVectorAddedEvent",
      "discriminator": [
        104,
        34,
        244,
        250,
        33,
        201,
        53,
        103
      ]
    },
    {
      "name": "offerVectorDeletedEvent",
      "discriminator": [
        11,
        85,
        222,
        27,
        101,
        98,
        160,
        167
      ]
    },
    {
      "name": "offerVectorEvictedEvent",
      "discriminator": [
        52,
        231,
        183,
        68,
        181,
        24,
        100,
        243
      ]
    },
    {
      "name": "onycBufferSwitchedToPerMintEvent",
      "discriminator": [
        121,
        213,
        211,
        15,
        233,
        153,
        221,
        208
      ]
    },
    {
      "name": "onycPricerSyncedEvent",
      "discriminator": [
        49,
        87,
        194,
        95,
        148,
        254,
        50,
        234
      ]
    },
    {
      "name": "onycTokensMintedEvent",
      "discriminator": [
        241,
        171,
        63,
        134,
        122,
        8,
        178,
        120
      ]
    },
    {
      "name": "pricerCreatedEvent",
      "discriminator": [
        153,
        25,
        54,
        126,
        90,
        67,
        108,
        153
      ]
    },
    {
      "name": "pricerEnabledSetEvent",
      "discriminator": [
        187,
        209,
        180,
        232,
        3,
        4,
        7,
        66
      ]
    },
    {
      "name": "pricerVectorAddedEvent",
      "discriminator": [
        216,
        43,
        200,
        217,
        202,
        169,
        243,
        182
      ]
    },
    {
      "name": "pricerVectorDeletedEvent",
      "discriminator": [
        6,
        172,
        149,
        60,
        110,
        131,
        215,
        124
      ]
    },
    {
      "name": "pricerVectorEvictedEvent",
      "discriminator": [
        207,
        197,
        108,
        199,
        157,
        248,
        235,
        176
      ]
    },
    {
      "name": "propAmmCadenceU0MaxSetEvent",
      "discriminator": [
        198,
        235,
        227,
        152,
        31,
        103,
        193,
        21
      ]
    },
    {
      "name": "propAmmConfigUpdatedEvent",
      "discriminator": [
        55,
        115,
        235,
        55,
        208,
        118,
        55,
        232
      ]
    },
    {
      "name": "propAmmConfiguredEvent",
      "discriminator": [
        104,
        110,
        198,
        241,
        226,
        200,
        237,
        41
      ]
    },
    {
      "name": "propAmmStateCreatedEvent",
      "discriminator": [
        35,
        90,
        100,
        21,
        92,
        47,
        240,
        221
      ]
    },
    {
      "name": "quoterCreatedEvent",
      "discriminator": [
        191,
        180,
        94,
        153,
        108,
        201,
        73,
        79
      ]
    },
    {
      "name": "quoterEnabledSetEvent",
      "discriminator": [
        17,
        116,
        1,
        85,
        113,
        199,
        202,
        211
      ]
    },
    {
      "name": "redemptionOfferCreatedEvent",
      "discriminator": [
        171,
        25,
        200,
        106,
        108,
        123,
        70,
        65
      ]
    },
    {
      "name": "redemptionOfferDisabledSetEvent",
      "discriminator": [
        187,
        148,
        3,
        190,
        96,
        151,
        65,
        45
      ]
    },
    {
      "name": "redemptionOfferFeeUpdatedEvent",
      "discriminator": [
        221,
        254,
        77,
        118,
        205,
        154,
        166,
        156
      ]
    },
    {
      "name": "redemptionOfferPropAmmSellFeeUpdatedEvent",
      "discriminator": [
        20,
        70,
        77,
        133,
        173,
        84,
        139,
        47
      ]
    },
    {
      "name": "redemptionOfferVaultTargetUpdatedEvent",
      "discriminator": [
        199,
        56,
        132,
        45,
        20,
        230,
        171,
        98
      ]
    },
    {
      "name": "redemptionRequestCancelledEvent",
      "discriminator": [
        51,
        146,
        195,
        92,
        134,
        230,
        73,
        134
      ]
    },
    {
      "name": "redemptionRequestCreatedEvent",
      "discriminator": [
        30,
        61,
        76,
        2,
        36,
        82,
        84,
        201
      ]
    },
    {
      "name": "redemptionRequestFulfilledEvent",
      "discriminator": [
        154,
        40,
        115,
        4,
        42,
        232,
        47,
        230
      ]
    },
    {
      "name": "redemptionVaultDepositEvent",
      "discriminator": [
        229,
        187,
        130,
        152,
        236,
        139,
        239,
        108
      ]
    },
    {
      "name": "redemptionVaultWithdrawEvent",
      "discriminator": [
        255,
        92,
        199,
        233,
        33,
        6,
        21,
        78
      ]
    },
    {
      "name": "reserveVaultDepositedEvent",
      "discriminator": [
        82,
        100,
        155,
        125,
        96,
        52,
        235,
        0
      ]
    },
    {
      "name": "reserveVaultWithdrawnEvent",
      "discriminator": [
        145,
        196,
        225,
        104,
        251,
        144,
        66,
        232
      ]
    },
    {
      "name": "stateClosedEvent",
      "discriminator": [
        205,
        52,
        85,
        250,
        177,
        119,
        155,
        198
      ]
    },
    {
      "name": "vaultConfigCreatedEvent",
      "discriminator": [
        214,
        40,
        71,
        15,
        14,
        115,
        32,
        208
      ]
    },
    {
      "name": "vaultConfigDepositedEvent",
      "discriminator": [
        88,
        179,
        172,
        241,
        54,
        173,
        40,
        181
      ]
    },
    {
      "name": "vaultConfigUpdatedEvent",
      "discriminator": [
        174,
        161,
        60,
        112,
        199,
        36,
        246,
        139
      ]
    },
    {
      "name": "vaultConfigWithdrawnEvent",
      "discriminator": [
        87,
        73,
        167,
        152,
        179,
        32,
        121,
        174
      ]
    },
    {
      "name": "whitelistEntryAddedEvent",
      "discriminator": [
        228,
        71,
        76,
        220,
        241,
        217,
        239,
        176
      ]
    },
    {
      "name": "whitelistEntryRemovedEvent",
      "discriminator": [
        18,
        150,
        87,
        98,
        42,
        215,
        131,
        51
      ]
    },
    {
      "name": "workerUpdatedEvent",
      "discriminator": [
        190,
        3,
        208,
        81,
        65,
        111,
        249,
        100
      ]
    }
  ],
  "errors": [
    {
      "code": 6000,
      "name": "mathOverflow",
      "msg": "Math Overflow"
    },
    {
      "code": 6001,
      "name": "maxSupplyExceeded",
      "msg": "Max Supply Exceeded"
    },
    {
      "code": 6002,
      "name": "maxMintAmountExceeded",
      "msg": "Max Mint Amount Exceeded"
    },
    {
      "code": 6003,
      "name": "transferFeeNotSupported",
      "msg": "Transfer Fee Not Supported"
    },
    {
      "code": 6004,
      "name": "zeroPriceNotAllowed",
      "msg": "Zero Price Not Allowed"
    },
    {
      "code": 6005,
      "name": "decimalsExceedMax",
      "msg": "Decimals Exceed Max"
    },
    {
      "code": 6006,
      "name": "resultOverflow",
      "msg": "Result Overflow"
    },
    {
      "code": 6007,
      "name": "expired",
      "msg": "Expired"
    },
    {
      "code": 6008,
      "name": "wrongProgram",
      "msg": "Wrong Program"
    },
    {
      "code": 6009,
      "name": "wrongUser",
      "msg": "Wrong User"
    },
    {
      "code": 6010,
      "name": "missingEd25519Ix",
      "msg": "Missing Ed25519 Ix"
    },
    {
      "code": 6011,
      "name": "wrongIxProgram",
      "msg": "Wrong Ix Program"
    },
    {
      "code": 6012,
      "name": "badEd25519Accounts",
      "msg": "Bad Ed25519 Accounts"
    },
    {
      "code": 6013,
      "name": "malformedEd25519Ix",
      "msg": "Malformed Ed25519 Ix"
    },
    {
      "code": 6014,
      "name": "multipleSigs",
      "msg": "Multiple Sigs"
    },
    {
      "code": 6015,
      "name": "wrongAuthority",
      "msg": "Wrong Authority"
    },
    {
      "code": 6016,
      "name": "msgMismatch",
      "msg": "Msg Mismatch"
    },
    {
      "code": 6017,
      "name": "msgDeserialize",
      "msg": "Msg Deserialize"
    },
    {
      "code": 6018,
      "name": "invalidFee",
      "msg": "Invalid Fee"
    },
    {
      "code": 6019,
      "name": "invalidTokenInMint",
      "msg": "Invalid Token In Mint"
    },
    {
      "code": 6020,
      "name": "invalidTokenOutMint",
      "msg": "Invalid Token Out Mint"
    },
    {
      "code": 6021,
      "name": "vectorNotFound",
      "msg": "Vector Not Found"
    },
    {
      "code": 6022,
      "name": "startTimeInPast",
      "msg": "Start Time In Past"
    },
    {
      "code": 6023,
      "name": "invalidBoss",
      "msg": "Invalid Boss"
    },
    {
      "code": 6024,
      "name": "killSwitchActivated",
      "msg": "Kill Switch Activated"
    },
    {
      "code": 6025,
      "name": "permissionlessNotAllowed",
      "msg": "Permissionless Not Allowed"
    },
    {
      "code": 6026,
      "name": "invalidMarketStatsPda",
      "msg": "Invalid Market Stats Pda"
    },
    {
      "code": 6027,
      "name": "marketStatsNotWritable",
      "msg": "Market Stats Not Writable"
    },
    {
      "code": 6028,
      "name": "invalidInstructionsSysvar",
      "msg": "Invalid Instructions Sysvar"
    },
    {
      "code": 6029,
      "name": "invalidPermissionlessTokenOutAccount",
      "msg": "Invalid Permissionless Token Out Account"
    },
    {
      "code": 6030,
      "name": "invalidUserTokenOutAccount",
      "msg": "Invalid User Token Out Account"
    },
    {
      "code": 6031,
      "name": "invalidBossTokenInAccount",
      "msg": "Invalid Boss Token In Account"
    },
    {
      "code": 6032,
      "name": "invalidTimeRange",
      "msg": "Invalid Time Range"
    },
    {
      "code": 6033,
      "name": "zeroValue",
      "msg": "Zero Value"
    },
    {
      "code": 6034,
      "name": "duplicateStartTime",
      "msg": "Duplicate Start Time"
    },
    {
      "code": 6035,
      "name": "tooManyVectors",
      "msg": "Too Many Vectors"
    },
    {
      "code": 6036,
      "name": "invalidApr",
      "msg": "Invalid A P R"
    },
    {
      "code": 6037,
      "name": "invalidPriceFixDuration",
      "msg": "Invalid Price Fix Duration"
    },
    {
      "code": 6038,
      "name": "invalidVaultAuthority",
      "msg": "Invalid Vault Authority"
    },
    {
      "code": 6039,
      "name": "invalidMintAuthority",
      "msg": "Invalid Mint Authority"
    },
    {
      "code": 6040,
      "name": "offerNotFound",
      "msg": "Offer Not Found"
    },
    {
      "code": 6041,
      "name": "noActiveVector",
      "msg": "No Active Vector"
    },
    {
      "code": 6042,
      "name": "overflowError",
      "msg": "Overflow Error"
    },
    {
      "code": 6043,
      "name": "approvalRequired",
      "msg": "Approval Required"
    },
    {
      "code": 6044,
      "name": "accountFull",
      "msg": "Account Full"
    },
    {
      "code": 6045,
      "name": "invalidTokenProgram",
      "msg": "Invalid Token Program"
    },
    {
      "code": 6046,
      "name": "invalidOnycMint",
      "msg": "Invalid Onyc Mint"
    },
    {
      "code": 6047,
      "name": "invalidMarketStatsOwner",
      "msg": "Invalid Market Stats Owner"
    },
    {
      "code": 6048,
      "name": "invalidMarketStatsData",
      "msg": "Invalid Market Stats Data"
    },
    {
      "code": 6049,
      "name": "invalidCirculatingSupplyExcludedAccounts",
      "msg": "Invalid Circulating Supply Excluded Accounts"
    },
    {
      "code": 6050,
      "name": "invalidCirculatingSupplyExcludedAccountsOwner",
      "msg": "Invalid Circulating Supply Excluded Accounts Owner"
    },
    {
      "code": 6051,
      "name": "invalidCirculatingSupplyExcludedAccountsData",
      "msg": "Invalid Circulating Supply Excluded Accounts Data"
    },
    {
      "code": 6052,
      "name": "invalidCirculatingSupplyExcludedBalance",
      "msg": "Invalid Circulating Supply Excluded Balance"
    },
    {
      "code": 6053,
      "name": "invalidCirculatingSupplyExcludedBalanceOwner",
      "msg": "Invalid Circulating Supply Excluded Balance Owner"
    },
    {
      "code": 6054,
      "name": "invalidCirculatingSupplyExcludedBalanceData",
      "msg": "Invalid Circulating Supply Excluded Balance Data"
    },
    {
      "code": 6055,
      "name": "missingExcludedTokenAccount",
      "msg": "Missing Excluded Token Account"
    },
    {
      "code": 6056,
      "name": "tooManyExcludedTokenAccounts",
      "msg": "Too Many Excluded Token Accounts"
    },
    {
      "code": 6057,
      "name": "invalidExcludedTokenAccount",
      "msg": "Invalid Excluded Token Account"
    },
    {
      "code": 6058,
      "name": "duplicateExcludedAccountOwner",
      "msg": "Duplicate Excluded Account Owner"
    },
    {
      "code": 6059,
      "name": "overflow",
      "msg": "Overflow"
    },
    {
      "code": 6060,
      "name": "invalidMainOffer",
      "msg": "Invalid Main Offer"
    },
    {
      "code": 6061,
      "name": "divByZero",
      "msg": "Div By Zero"
    },
    {
      "code": 6062,
      "name": "invalidVaultAccount",
      "msg": "Invalid Vault Account"
    },
    {
      "code": 6063,
      "name": "bossAlreadySet",
      "msg": "Boss Already Set"
    },
    {
      "code": 6064,
      "name": "wrongBoss",
      "msg": "Wrong Boss"
    },
    {
      "code": 6065,
      "name": "wrongOwner",
      "msg": "Wrong Owner"
    },
    {
      "code": 6066,
      "name": "immutableProgram",
      "msg": "Immutable Program"
    },
    {
      "code": 6067,
      "name": "wrongProgramData",
      "msg": "Wrong Program Data"
    },
    {
      "code": 6068,
      "name": "missingProgramData",
      "msg": "Missing Program Data"
    },
    {
      "code": 6069,
      "name": "deserializeProgramDataFailed",
      "msg": "Deserialize Program Data Failed"
    },
    {
      "code": 6070,
      "name": "notProgramData",
      "msg": "Not Program Data"
    },
    {
      "code": 6071,
      "name": "invalidPermissionlessAccountName",
      "msg": "Invalid Permissionless Account Name"
    },
    {
      "code": 6072,
      "name": "bothApproversFilled",
      "msg": "Both Approvers Filled"
    },
    {
      "code": 6073,
      "name": "invalidApprover",
      "msg": "Invalid Approver"
    },
    {
      "code": 6074,
      "name": "approverAlreadyExists",
      "msg": "Approver Already Exists"
    },
    {
      "code": 6075,
      "name": "onlyBossCanDisable",
      "msg": "Only Boss Can Disable"
    },
    {
      "code": 6076,
      "name": "unauthorizedToEnable",
      "msg": "Unauthorized To Enable"
    },
    {
      "code": 6077,
      "name": "notAnApprover",
      "msg": "Not An Approver"
    },
    {
      "code": 6078,
      "name": "invalidStateOwner",
      "msg": "Invalid State Owner"
    },
    {
      "code": 6079,
      "name": "invalidStatePda",
      "msg": "Invalid State Pda"
    },
    {
      "code": 6080,
      "name": "invalidStateData",
      "msg": "Invalid State Data"
    },
    {
      "code": 6081,
      "name": "unauthorizedSigner",
      "msg": "Unauthorized Signer"
    },
    {
      "code": 6082,
      "name": "lamportOverflow",
      "msg": "Lamport Overflow"
    },
    {
      "code": 6083,
      "name": "noBossProposal",
      "msg": "No Boss Proposal"
    },
    {
      "code": 6084,
      "name": "notProposedBoss",
      "msg": "Not Proposed Boss"
    },
    {
      "code": 6085,
      "name": "invalidBossAddress",
      "msg": "Invalid Boss Address"
    },
    {
      "code": 6086,
      "name": "noChange",
      "msg": "No Change"
    },
    {
      "code": 6087,
      "name": "adminAlreadyExists",
      "msg": "Admin Already Exists"
    },
    {
      "code": 6088,
      "name": "maxAdminsReached",
      "msg": "Max Admins Reached"
    },
    {
      "code": 6089,
      "name": "adminNotFound",
      "msg": "Admin Not Found"
    },
    {
      "code": 6090,
      "name": "programNotMintAuthority",
      "msg": "Program Not Mint Authority"
    },
    {
      "code": 6091,
      "name": "noMintAuthority",
      "msg": "No Mint Authority"
    },
    {
      "code": 6092,
      "name": "bossNotMintAuthority",
      "msg": "Boss Not Mint Authority"
    },
    {
      "code": 6093,
      "name": "unauthorized",
      "msg": "Unauthorized"
    },
    {
      "code": 6094,
      "name": "zeroBalance",
      "msg": "Zero Balance"
    },
    {
      "code": 6095,
      "name": "insufficientBalance",
      "msg": "Insufficient Balance"
    },
    {
      "code": 6096,
      "name": "arithmeticOverflow",
      "msg": "Arithmetic Overflow"
    },
    {
      "code": 6097,
      "name": "invalidMint",
      "msg": "Invalid Mint"
    },
    {
      "code": 6098,
      "name": "invalidRedemptionOffer",
      "msg": "Invalid Redemption Offer"
    },
    {
      "code": 6099,
      "name": "arithmeticUnderflow",
      "msg": "Arithmetic Underflow"
    },
    {
      "code": 6100,
      "name": "invalidRedeemer",
      "msg": "Invalid Redeemer"
    },
    {
      "code": 6101,
      "name": "invalidWorker",
      "msg": "Invalid Worker"
    },
    {
      "code": 6102,
      "name": "invalidRedeemerTokenAccount",
      "msg": "Invalid Redeemer Token Account"
    },
    {
      "code": 6103,
      "name": "offerMismatch",
      "msg": "Offer Mismatch"
    },
    {
      "code": 6104,
      "name": "offerMintMismatch",
      "msg": "Offer Mint Mismatch"
    },
    {
      "code": 6105,
      "name": "invalidRedemptionOfferOwner",
      "msg": "Invalid Redemption Offer Owner"
    },
    {
      "code": 6106,
      "name": "invalidRedemptionOfferData",
      "msg": "Invalid Redemption Offer Data"
    },
    {
      "code": 6107,
      "name": "invalidFeeDestinationTokenInAccount",
      "msg": "Invalid Fee Destination Token In Account"
    },
    {
      "code": 6108,
      "name": "invalidOfferVaultOnycAccount",
      "msg": "Invalid Offer Vault Onyc Account"
    },
    {
      "code": 6109,
      "name": "invalidVaultTokenInAccount",
      "msg": "Invalid Vault Token In Account"
    },
    {
      "code": 6110,
      "name": "invalidVaultTokenOutAccount",
      "msg": "Invalid Vault Token Out Account"
    },
    {
      "code": 6111,
      "name": "invalidAmount",
      "msg": "Invalid Amount"
    },
    {
      "code": 6112,
      "name": "offerDisabled",
      "msg": "Offer Disabled"
    },
    {
      "code": 6113,
      "name": "redemptionOfferDisabled",
      "msg": "Redemption Offer Disabled"
    },
    {
      "code": 6114,
      "name": "unauthorizedToDisableOffer",
      "msg": "Unauthorized To Disable Offer"
    },
    {
      "code": 6115,
      "name": "onlyBossCanEnableOffer",
      "msg": "Only Boss Can Enable Offer"
    },
    {
      "code": 6116,
      "name": "amountExceedsRemaining",
      "msg": "Amount Exceeds Remaining"
    },
    {
      "code": 6117,
      "name": "invalidFeeDestination",
      "msg": "Invalid Fee Destination"
    },
    {
      "code": 6118,
      "name": "invalidConfigurableVault",
      "msg": "Invalid Configurable Vault"
    },
    {
      "code": 6119,
      "name": "invalidConfigurableVaultOwner",
      "msg": "Invalid Configurable Vault Owner"
    },
    {
      "code": 6120,
      "name": "invalidConfigurableVaultData",
      "msg": "Invalid Configurable Vault Data"
    },
    {
      "code": 6121,
      "name": "invalidConfigurableVaultKind",
      "msg": "Invalid Configurable Vault Kind"
    },
    {
      "code": 6122,
      "name": "missingConfigurableVaultDestination",
      "msg": "Missing Configurable Vault Destination"
    },
    {
      "code": 6123,
      "name": "invalidConfigurableVaultTokenAccount",
      "msg": "Invalid Configurable Vault Token Account"
    },
    {
      "code": 6124,
      "name": "invalidBufferStateAccount",
      "msg": "Invalid Buffer State Account"
    },
    {
      "code": 6125,
      "name": "invalidTimestamp",
      "msg": "Invalid Timestamp"
    },
    {
      "code": 6126,
      "name": "minimumOutNotMet",
      "msg": "Minimum Out Not Met"
    },
    {
      "code": 6127,
      "name": "invalidSwapPair",
      "msg": "Invalid Swap Pair"
    },
    {
      "code": 6128,
      "name": "invalidPropAmmPairState",
      "msg": "Invalid Prop AMM Pair State"
    },
    {
      "code": 6129,
      "name": "propAmmPairDisabled",
      "msg": "Prop AMM Pair Disabled"
    },
    {
      "code": 6130,
      "name": "invalidTargetNav",
      "msg": "Invalid Target Nav"
    },
    {
      "code": 6131,
      "name": "invalidAssetAdjustmentAmount",
      "msg": "Invalid Asset Adjustment Amount"
    },
    {
      "code": 6132,
      "name": "noBurnNeeded",
      "msg": "No Burn Needed"
    },
    {
      "code": 6133,
      "name": "insufficientCacheBalance",
      "msg": "Insufficient Cache Balance"
    },
    {
      "code": 6134,
      "name": "insufficientFeeBalance",
      "msg": "Insufficient Fee Balance"
    },
    {
      "code": 6135,
      "name": "invalidFeeRecipient",
      "msg": "Invalid Fee Recipient"
    },
    {
      "code": 6136,
      "name": "invalidBurnTarget",
      "msg": "Invalid Burn Target"
    },
    {
      "code": 6137,
      "name": "invalidRedemptionRequestId",
      "msg": "Invalid Redemption Request ID"
    },
    {
      "code": 6138,
      "name": "configurationDisabled",
      "msg": "Configuration is disabled"
    },
    {
      "code": 6139,
      "name": "tokenRoleConflict",
      "msg": "The offer's asset mint is registered as a managed token"
    },
    {
      "code": 6140,
      "name": "incompatiblePricer",
      "msg": "Pricer does not match the managed mint or pricing denomination"
    },
    {
      "code": 6141,
      "name": "incompatibleQuoter",
      "msg": "Quoter is incompatible with the offer pair or pressure state"
    },
    {
      "code": 6142,
      "name": "invalidOfferDirection",
      "msg": "Offer direction is invalid for the registered mints or flow"
    },
    {
      "code": 6143,
      "name": "liquidityVaultRequired",
      "msg": "A liquidity vault is required for managed-to-asset offers"
    },
    {
      "code": 6144,
      "name": "unsupportedOfferExecution",
      "msg": "The offer's access or execution mode does not support this instruction"
    },
    {
      "code": 6145,
      "name": "unexpectedApproval",
      "msg": "Permissionless execution requires approval_message to be absent"
    },
    {
      "code": 6146,
      "name": "legacyMarketStatsRequired",
      "msg": "ONyc execution requires the legacy market stats singleton"
    },
    {
      "code": 6147,
      "name": "mintMultisigRequired",
      "msg": "Multisig minting is enabled: the configured mint multisig is required"
    },
    {
      "code": 6148,
      "name": "unexpectedMintMultisig",
      "msg": "Direct minting is enabled: no mint multisig account may be supplied"
    },
    {
      "code": 6149,
      "name": "invalidMintMultisig",
      "msg": "Mint multisig must be the configured initialized 1-of-N multisig containing the program mint authority"
    },
    {
      "code": 6150,
      "name": "maxSupplyBelowCurrentSupply",
      "msg": "A nonzero max supply must be at least the current supply"
    },
    {
      "code": 6151,
      "name": "marketStatsNotSelected",
      "msg": "The managed token has no MarketStats selected to refresh"
    },
    {
      "code": 6152,
      "name": "legacyBufferRetired",
      "msg": "ONyc uses the per-mint BUFFER; the legacy BUFFER is retired"
    },
    {
      "code": 6153,
      "name": "perMintBufferInactive",
      "msg": "ONyc uses the legacy BUFFER until the one-way switch to per-mint"
    },
    {
      "code": 6154,
      "name": "legacyBufferAccountsRequired",
      "msg": "ONyc before the one-way BUFFER switch requires the legacy BUFFER accounts"
    },
    {
      "code": 6155,
      "name": "haircutVaultRequired",
      "msg": "Prop AMM sells without a destination require a Haircut-kind vault"
    },
    {
      "code": 6156,
      "name": "unexpectedHaircutVault",
      "msg": "A haircut vault is only allowed on Prop AMM sells without a destination"
    },
    {
      "code": 6157,
      "name": "fulfillmentAmountExceedsRemaining",
      "msg": "Fill amount exceeds the fulfillment request's unfilled input"
    },
    {
      "code": 6158,
      "name": "fulfillmentRequestMismatch",
      "msg": "Account does not match the fulfillment request"
    },
    {
      "code": 6159,
      "name": "feeConfigDecimalsMismatch",
      "msg": "Fee config decimals must match the offer's input token decimals"
    },
    {
      "code": 6160,
      "name": "duplicateExcludedTokenAccount",
      "msg": "Duplicate excluded token account"
    },
    {
      "code": 6161,
      "name": "supplyExclusionsRequired",
      "msg": "ONyc supply exclusions must be set before modular use"
    },
    {
      "code": 6162,
      "name": "perMintBufferAccountsRequired",
      "msg": "ONyc after the one-way BUFFER switch requires the per-mint BUFFER accounts"
    },
    {
      "code": 6163,
      "name": "mintMultisigBeforeBufferSwitch",
      "msg": "ONyc multisig minting requires the one-way BUFFER switch first"
    },
    {
      "code": 6164,
      "name": "marketStatsNotForToken",
      "msg": "Market stats account does not belong to this managed token"
    },
    {
      "code": 6165,
      "name": "pricerAprTooHigh",
      "msg": "Pricer vector APR exceeds the maximum (100%)"
    },
    {
      "code": 6166,
      "name": "bufferReserveExcludedFromSupply",
      "msg": "The BUFFER reserve is excluded from circulating supply; burning it would not raise NAV"
    },
    {
      "code": 6167,
      "name": "cannotUnregisterOnyc",
      "msg": "ONyc cannot be unregistered"
    },
    {
      "code": 6168,
      "name": "managedTokenStillInUse",
      "msg": "Managed token must be disabled, with no per-mint BUFFER and no market stats selected"
    },
    {
      "code": 6169,
      "name": "onycPricerFollowsMainOffer",
      "msg": "Before the BUFFER switch, ONyc's canonical Pricer is set only by sync_onyc_pricer_from_main_offer"
    },
    {
      "code": 6170,
      "name": "notWhitelisted",
      "msg": "Whitelisted offers require the user's whitelist entry"
    },
    {
      "code": 6171,
      "name": "offerNotWhitelisted",
      "msg": "Only Whitelisted offers have a whitelist"
    },
    {
      "code": 6172,
      "name": "legacySupplyExclusionsRetired",
      "msg": "ONyc per-mint supply exclusions are configured; use refresh_managed_token_supply_exclusions"
    },
    {
      "code": 6173,
      "name": "invalidBridgeSettler",
      "msg": "Signer is not the managed token's configured bridge settler"
    }
  ],
  "types": [
    {
      "name": "adminAddedEvent",
      "docs": [
        "Event emitted when a new admin is successfully added",
        "",
        "Provides transparency for tracking admin privilege changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "admin",
            "docs": [
              "The public key of the newly added admin"
            ],
            "type": "pubkey"
          },
          {
            "name": "boss",
            "docs": [
              "The boss who added the admin"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "adminRemovedEvent",
      "docs": [
        "Event emitted when an admin is successfully removed",
        "",
        "Provides transparency for tracking admin privilege changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "admin",
            "docs": [
              "The public key of the removed admin"
            ],
            "type": "pubkey"
          },
          {
            "name": "boss",
            "docs": [
              "The boss who removed the admin"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "adminsClearedEvent",
      "docs": [
        "Event emitted when all admins are successfully cleared",
        "",
        "Provides transparency for tracking admin privilege changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "docs": [
              "The boss who cleared all admins"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "allOfferVectorsDeletedEvent",
      "docs": [
        "Event emitted when all pricing vectors are deleted from an offer",
        "",
        "Provides transparency for tracking bulk pricing vector removals."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer from which vectors were deleted"
            ],
            "type": "pubkey"
          },
          {
            "name": "vectorsDeletedCount",
            "docs": [
              "Number of vectors that were deleted (non-empty vectors)"
            ],
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "allPricerVectorsDeletedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "vectorsDeletedCount",
            "type": "u8"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "approvalMessage",
      "docs": [
        "Message structure for approval verification",
        "",
        "This structure contains the data required to verify that a user has received",
        "approval from a trusted authority to perform a specific action within the program.",
        "The message is signed by the trusted authority using Ed25519 signature.",
        "",
        "# Fields",
        "- `program_id`: The ID of the program for which this approval is valid",
        "- `user_pubkey`: The public key of the user who is approved to perform the action",
        "- `expiry_unix`: Unix timestamp when this approval expires"
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "programId",
            "docs": [
              "The program ID this approval is valid for"
            ],
            "type": "pubkey"
          },
          {
            "name": "userPubkey",
            "docs": [
              "The user public key that is approved"
            ],
            "type": "pubkey"
          },
          {
            "name": "expiryUnix",
            "docs": [
              "Unix timestamp when this approval expires"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "approverAddedEvent",
      "docs": [
        "Event emitted when an approver is successfully added",
        "",
        "Provides transparency for tracking approver changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "approver",
            "docs": [
              "The public key of the newly added approver"
            ],
            "type": "pubkey"
          },
          {
            "name": "boss",
            "docs": [
              "The boss who added the approver"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "approverRemovedEvent",
      "docs": [
        "Event emitted when an approver is successfully removed",
        "",
        "Provides transparency for tracking approver changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "approver",
            "docs": [
              "The public key of the removed approver"
            ],
            "type": "pubkey"
          },
          {
            "name": "boss",
            "docs": [
              "The boss who removed the approver"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "bossAcceptedEvent",
      "docs": [
        "Event emitted when the boss authority is successfully transferred",
        "",
        "Provides transparency for tracking ownership transfers and authority changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldBoss",
            "docs": [
              "The previous boss's public key before the update"
            ],
            "type": "pubkey"
          },
          {
            "name": "newBoss",
            "docs": [
              "The new boss's public key after the update"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "bossProposedEvent",
      "docs": [
        "Event emitted when a new boss is proposed",
        "",
        "Provides transparency for tracking ownership transfer proposals."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "currentBoss",
            "docs": [
              "The current boss's public key"
            ],
            "type": "pubkey"
          },
          {
            "name": "proposedBoss",
            "docs": [
              "The proposed new boss's public key"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "bridgeSupplyChange",
      "docs": [
        "The supply change a bridge pool makes right after it settles the BUFFER."
      ],
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "mint",
            "fields": [
              "u64"
            ]
          },
          {
            "name": "burn",
            "fields": [
              "u64"
            ]
          }
        ]
      }
    },
    {
      "name": "bufferAccruedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "tokenInMint",
            "docs": [
              "Input mint of the legacy offer that valued the accrual; when a modular path",
              "accrues the legacy singleton before the switch, the canonical Pricer instead."
            ],
            "type": "pubkey"
          },
          {
            "name": "onycMint",
            "type": "pubkey"
          },
          {
            "name": "secondsElapsed",
            "type": "u64"
          },
          {
            "name": "aprDelta",
            "type": "u64"
          },
          {
            "name": "bufferMintAmount",
            "type": "u64"
          },
          {
            "name": "reserveMintAmount",
            "type": "u64"
          },
          {
            "name": "managementFeeMintAmount",
            "type": "u64"
          },
          {
            "name": "performanceFeeMintAmount",
            "type": "u64"
          },
          {
            "name": "oldPreviousSupply",
            "type": "u64"
          },
          {
            "name": "newPreviousSupply",
            "type": "u64"
          },
          {
            "name": "oldPreviousPerformanceFeeHighWatermark",
            "type": "u64"
          },
          {
            "name": "newPerformanceFeeHighWatermark",
            "type": "u64"
          },
          {
            "name": "currentNav",
            "type": "u64"
          },
          {
            "name": "postAccrualSupply",
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "bufferBurnedForNavEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "burnAmount",
            "type": "u64"
          },
          {
            "name": "assetAdjustmentAmount",
            "type": "u64"
          },
          {
            "name": "totalAssets",
            "type": "u64"
          },
          {
            "name": "targetNav",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "bufferFeeConfigUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldManagementFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "newManagementFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "oldPerformanceFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "newPerformanceFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "oldPerformanceFeeHighWatermarkEnabled",
            "type": "bool"
          },
          {
            "name": "newPerformanceFeeHighWatermarkEnabled",
            "type": "bool"
          }
        ]
      }
    },
    {
      "name": "bufferGrossYieldUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "grossYield",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "bufferInitializedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "bufferState",
            "type": "pubkey"
          },
          {
            "name": "onycMint",
            "type": "pubkey"
          },
          {
            "name": "mainOffer",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "bufferSettings",
      "docs": [
        "BUFFER policy shared by legacy ONyc and native per-mint modular operations."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "grossApr",
            "docs": [
              "Annual gross rate, scale 6; maximum 1_000_000."
            ],
            "type": "u64"
          },
          {
            "name": "managementFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeHighWatermarkEnabled",
            "type": "bool"
          }
        ]
      }
    },
    {
      "name": "bufferState",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "onycMint",
            "type": "pubkey"
          },
          {
            "name": "grossApr",
            "type": "u64"
          },
          {
            "name": "previousSupply",
            "type": "u64"
          },
          {
            "name": "managementFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeHighWatermark",
            "type": "u64"
          },
          {
            "name": "performanceFeeHighWatermarkEnabled",
            "type": "bool"
          },
          {
            "name": "lastAccrualTimestamp",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "type": {
              "array": [
                "u8",
                135
              ]
            }
          }
        ]
      }
    },
    {
      "name": "circulatingSupplyExcludedAccounts",
      "docs": [
        "Boss-managed owner list whose ONyc ATAs are excluded from circulating supply."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owners",
            "docs": [
              "Owners whose ONyc ATAs must be included in excluded-balance updates."
            ],
            "type": {
              "array": [
                "pubkey",
                20
              ]
            }
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed."
            ],
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved bytes for forward-compatible layout expansion."
            ],
            "type": {
              "array": [
                "u8",
                31
              ]
            }
          }
        ]
      }
    },
    {
      "name": "circulatingSupplyExcludedAccountsSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owners",
            "type": {
              "array": [
                "pubkey",
                20
              ]
            }
          },
          {
            "name": "boss",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "circulatingSupplyExcludedBalance",
      "docs": [
        "Cached ONyc balance excluded from circulating supply."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "amount",
            "docs": [
              "Sum of all configured excluded-owner ONyc ATA balances."
            ],
            "type": "u64"
          },
          {
            "name": "lastUpdatedAt",
            "docs": [
              "Unix timestamp of the most recent successful update."
            ],
            "type": "i64"
          },
          {
            "name": "lastUpdatedSlot",
            "docs": [
              "Slot of the most recent successful update."
            ],
            "type": "u64"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed."
            ],
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved bytes for forward-compatible layout expansion."
            ],
            "type": {
              "array": [
                "u8",
                31
              ]
            }
          }
        ]
      }
    },
    {
      "name": "circulatingSupplyExcludedBalanceUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "amount",
            "type": "u64"
          },
          {
            "name": "updater",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          },
          {
            "name": "slot",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "configurableVault",
      "docs": [
        "Program-owned configurable accounting vault authority."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "kind",
            "docs": [
              "Vault kind as `ConfigurableVaultKind::as_u8()`."
            ],
            "type": "u8"
          },
          {
            "name": "withdrawalDestination",
            "docs": [
              "Boss-configured withdrawal destination. Default means unset."
            ],
            "type": "pubkey"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed."
            ],
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved space for future fields."
            ],
            "type": {
              "array": [
                "u8",
                31
              ]
            }
          }
        ]
      }
    },
    {
      "name": "configurableVaultDestinationUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "oldDestination",
            "type": "pubkey"
          },
          {
            "name": "newDestination",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "configurableVaultKind",
      "docs": [
        "Configurable accounting vault selector used for deriving shared vault PDAs."
      ],
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "offerFee"
          },
          {
            "name": "managementFee"
          },
          {
            "name": "performanceFee"
          },
          {
            "name": "propAmmBuyFee"
          },
          {
            "name": "offerProceeds"
          },
          {
            "name": "propAmmProceeds"
          },
          {
            "name": "permissionlessOfferFee"
          },
          {
            "name": "redemptionFee"
          },
          {
            "name": "propAmmSellFee"
          }
        ]
      }
    },
    {
      "name": "configurableVaultWithdrawnEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "mint",
            "type": "pubkey"
          },
          {
            "name": "destination",
            "type": "pubkey"
          },
          {
            "name": "amount",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "feeConfig",
      "docs": [
        "Reusable input-token fee policy, with a reference to a Fee-kind VaultConfig.",
        "",
        "Bound to input-token decimals rather than a mint: any offer whose input token",
        "has `token_decimals` decimals may use it, so e.g. USDC and USDG offers (both 6",
        "decimals) can share one fee policy with the same absolute minimum."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "instanceId",
            "type": "u64"
          },
          {
            "name": "feeVault",
            "type": "pubkey"
          },
          {
            "name": "tokenDecimals",
            "docs": [
              "Decimals of every consuming offer's input token; immutable."
            ],
            "type": "u8"
          },
          {
            "name": "basisPoints",
            "type": "u16"
          },
          {
            "name": "minimumFeeAmount",
            "docs": [
              "Absolute fee floor in base units of a `token_decimals`-decimal input token."
            ],
            "type": "u64"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                64
              ]
            }
          }
        ]
      }
    },
    {
      "name": "feeConfigCreatedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "feeConfig",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "feeConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "feeConfigEnabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "feeConfig",
            "type": "pubkey"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "feeConfigUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "feeConfig",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": {
              "defined": {
                "name": "feeConfig"
              }
            }
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "feeConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "fulfillmentRequest",
      "docs": [
        "Escrowed input of a Worker-execution offer, filled by the worker at the current",
        "price. PDA `[\"fulfillment_request\", offer_config, user,",
        "request_id_le]`; the escrow is the request's canonical ATA of the input mint.",
        "Closed, with its escrow, once fully filled or cancelled; rent returns to `user`."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "requestId",
            "docs": [
              "User-chosen identifier, unique per offer and user among open requests."
            ],
            "type": "u64"
          },
          {
            "name": "inputAmount",
            "docs": [
              "Input escrowed at creation, net of the upfront fee, in mint base units."
            ],
            "type": "u64"
          },
          {
            "name": "fulfilledInputAmount",
            "docs": [
              "Escrowed input already filled; the remainder stays escrowed."
            ],
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          }
        ]
      }
    },
    {
      "name": "fulfillmentRequestCancelledEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "fulfillmentRequest",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "returnedAmount",
            "docs": [
              "Escrow balance returned to the user: the unfilled remainder, plus any",
              "unsolicited surplus."
            ],
            "type": "u64"
          },
          {
            "name": "cancelledBy",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "fulfillmentRequestFilledEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "fulfillmentRequest",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "inputAmount",
            "docs": [
              "Escrowed input filled by this fill."
            ],
            "type": "u64"
          },
          {
            "name": "fulfilledInputAmount",
            "docs": [
              "Escrowed input filled so far, this fill included."
            ],
            "type": "u64"
          },
          {
            "name": "feeAmount",
            "docs": [
              "Always zero because the fee was paid at creation."
            ],
            "type": "u64"
          },
          {
            "name": "amountOut",
            "type": "u64"
          },
          {
            "name": "price",
            "docs": [
              "Offer Pricer's USD price applied to this fill, scale 9."
            ],
            "type": "u64"
          },
          {
            "name": "fullyFulfilled",
            "docs": [
              "The request and its escrow were closed."
            ],
            "type": "bool"
          },
          {
            "name": "surplusAmount",
            "docs": [
              "Unsolicited input found in the escrow at the final fill and swept to the fee",
              "vault; zero otherwise."
            ],
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "fulfillmentRequestedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "fulfillmentRequest",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "requestId",
            "type": "u64"
          },
          {
            "name": "inputAmount",
            "docs": [
              "Gross input debited from the user."
            ],
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          },
          {
            "name": "feeAmount",
            "docs": [
              "Input transferred to the fee vault at creation."
            ],
            "type": "u64"
          },
          {
            "name": "netInputAmount",
            "docs": [
              "Input available to fill or return on cancellation."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "killSwitchToggledEvent",
      "docs": [
        "Event emitted when the kill switch state is changed",
        "",
        "Provides transparency for tracking emergency control changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "enabled",
            "docs": [
              "Whether the kill switch was enabled (true) or disabled (false)"
            ],
            "type": "bool"
          },
          {
            "name": "signer",
            "docs": [
              "The account that toggled the kill switch"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "mainOfferUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldMainOffer",
            "type": "pubkey"
          },
          {
            "name": "newMainOffer",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "managedTokenBridgeSettlerSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": "pubkey"
          },
          {
            "name": "bridgeSettler",
            "docs": [
              "Default when bridge settlement was disabled."
            ],
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenBufferAccruedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "bufferState",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "canonicalPricer",
            "type": "pubkey"
          },
          {
            "name": "bufferMintAmount",
            "type": "u64"
          },
          {
            "name": "reserveMintAmount",
            "type": "u64"
          },
          {
            "name": "managementFeeMintAmount",
            "type": "u64"
          },
          {
            "name": "performanceFeeMintAmount",
            "type": "u64"
          },
          {
            "name": "previousSupply",
            "type": "u64"
          },
          {
            "name": "postAccrualSupply",
            "type": "u64"
          },
          {
            "name": "performanceFeeHighWatermark",
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenBufferInitializedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "bufferState",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "managedTokenBufferState"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenBufferSettingsSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "bufferState",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": {
              "defined": {
                "name": "bufferSettings"
              }
            }
          },
          {
            "name": "settings",
            "type": {
              "defined": {
                "name": "bufferSettings"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenBufferState",
      "docs": [
        "EVM BufferState equivalent; distinct name preserves the legacy discriminator."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "reserveVault",
            "type": "pubkey"
          },
          {
            "name": "managementFeeVault",
            "type": "pubkey"
          },
          {
            "name": "performanceFeeVault",
            "type": "pubkey"
          },
          {
            "name": "previousSupply",
            "type": "u64"
          },
          {
            "name": "performanceFeeHighWatermark",
            "type": "u64"
          },
          {
            "name": "lastAccrualTimestamp",
            "type": "i64"
          },
          {
            "name": "grossApr",
            "docs": [
              "Annual gross rate, scale 6."
            ],
            "type": "u64"
          },
          {
            "name": "managementFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeHighWatermarkEnabled",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                128
              ]
            }
          }
        ]
      }
    },
    {
      "name": "managedTokenBurnedForNavEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "burnAmount",
            "type": "u64"
          },
          {
            "name": "assetAdjustmentAmount",
            "docs": [
              "USD value removed from the asset base, in managed-mint base units (scale of TVL)."
            ],
            "type": "u64"
          },
          {
            "name": "totalAssets",
            "docs": [
              "Circulating supply × NAV before the burn."
            ],
            "type": "u64"
          },
          {
            "name": "nav",
            "docs": [
              "NAV preserved by the burn, scale 9."
            ],
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenConfig",
      "docs": [
        "One registration per managed SPL mint, replacing ONyc-specific global configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "decimals",
            "type": "u8"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "maxSupply",
            "docs": [
              "Program-controlled issuance limits in mint base units; zero disables a limit.",
              "Modular instructions read only these, for every mint including ONyc; the",
              "global `State` limits bind only the legacy ONyc instructions. SPL mints",
              "cannot enforce these limits on other mint authorities."
            ],
            "type": "u64"
          },
          {
            "name": "maxMintAmount",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "marketStats",
            "docs": [
              "Program-owned MarketStats account refreshed by modular operations on this mint.",
              "Any MarketStats address is allowed (e.g. the legacy `[\"market_stats\"]` singleton",
              "for ONyc); default means modular reporting is disabled."
            ],
            "type": "pubkey"
          },
          {
            "name": "mintMultisig",
            "docs": [
              "1-of-N SPL multisig used as mint authority for modular minting, with the program",
              "mint-authority PDA as one signer. Default means the PDA mints directly. Legacy",
              "instructions always mint directly. See `utils::program_minter`."
            ],
            "type": "pubkey"
          },
          {
            "name": "bridgeSettler",
            "docs": [
              "Bridge pool signer allowed to settle this mint's BUFFER before every bridge mint",
              "or burn, e.g. a CCIP pool's `[\"ccip_tokenpool_signer\", mint]` PDA. Default means",
              "no bridge may settle."
            ],
            "type": "pubkey"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                96
              ]
            }
          }
        ]
      }
    },
    {
      "name": "managedTokenEnabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedToken",
            "type": "pubkey"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenMarketStatsRefreshedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "marketStats",
            "docs": [
              "Selected MarketStats account; default when only the ONyc singleton was refreshed."
            ],
            "type": "pubkey"
          },
          {
            "name": "legacyMarketStats",
            "docs": [
              "Legacy `[\"market_stats\"]` singleton refreshed for ONyc; default otherwise."
            ],
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          },
          {
            "name": "slot",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "managedTokenMarketStatsSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": "pubkey"
          },
          {
            "name": "marketStats",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenMintLimitsSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "previousMaxSupply",
            "type": "u64"
          },
          {
            "name": "previousMaxMintAmount",
            "type": "u64"
          },
          {
            "name": "maxSupply",
            "type": "u64"
          },
          {
            "name": "maxMintAmount",
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenMintMultisigSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": "pubkey"
          },
          {
            "name": "mintMultisig",
            "docs": [
              "Default when direct PDA minting was restored."
            ],
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenRegisteredEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedToken",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "managedTokenConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "managedTokenSupplyExclusions",
      "docs": [
        "Per-managed-mint supply exclusions at `[\"supply_exclusions\", managed_mint]`.",
        "",
        "Solana cannot read the excluded balances when circulating supply is needed",
        "(every account would have to be supplied), so their summed balance is cached",
        "here: computed when the boss sets the list and on each permissionless refresh.",
        "Readers use only `excluded_amount`."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "tokenAccounts",
            "docs": [
              "Token accounts of `managed_mint`; only the first `count` entries are active",
              "and they are unique. Refreshes must supply exactly these, in order."
            ],
            "type": {
              "array": [
                "pubkey",
                20
              ]
            }
          },
          {
            "name": "count",
            "type": "u8"
          },
          {
            "name": "excludedAmount",
            "docs": [
              "Summed balance of the active token accounts at the last set or refresh."
            ],
            "type": "u64"
          },
          {
            "name": "lastUpdatedAt",
            "type": "i64"
          },
          {
            "name": "lastUpdatedSlot",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                64
              ]
            }
          }
        ]
      }
    },
    {
      "name": "managedTokenSupplyExclusionsUpdatedEvent",
      "docs": [
        "Emitted whenever the cached excluded amount is recomputed (set or refresh)."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "tokenAccounts",
            "type": {
              "vec": "pubkey"
            }
          },
          {
            "name": "excludedAmount",
            "type": "u64"
          },
          {
            "name": "legacyExcludedBalance",
            "docs": [
              "Legacy ONyc cache written with the same amount; default for other mints."
            ],
            "type": "pubkey"
          },
          {
            "name": "updater",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          },
          {
            "name": "slot",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "managedTokenUnregisteredEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "managedToken",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "marketStats",
      "docs": [
        "Global market statistics PDA holding the canonical protocol-wide metrics.",
        "",
        "Derived from `[\"market_stats\"]` and recomputed from `State::main_offer` by",
        "legacy purchase and refresh instructions, and from the canonical ONyc Pricer by",
        "modular ONyc `take_offer`. The same layout backs per-mint modular reports. RPC reads return the stored snapshot without",
        "recalculation; clients must check the timestamp and slot for freshness. Supply",
        "uses the separately cached excluded balance, which may need its own refresh."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "apy",
            "docs": [
              "Latest APY, scale 6 (1_000_000 = 100%)."
            ],
            "type": "u64"
          },
          {
            "name": "circulatingSupply",
            "docs": [
              "Total circulating ONyc supply at the most recent refresh."
            ],
            "type": "u64"
          },
          {
            "name": "nav",
            "docs": [
              "Latest main-offer NAV, scale 9 (1_000_000_000 = 1)."
            ],
            "type": "u64"
          },
          {
            "name": "navAdjustment",
            "docs": [
              "Latest signed NAV adjustment, scale 9."
            ],
            "type": "i64"
          },
          {
            "name": "tvl",
            "docs": [
              "Latest TVL computed as circulating ONyc supply multiplied by NAV, divided by the price scale."
            ],
            "type": "u64"
          },
          {
            "name": "lastUpdatedAt",
            "docs": [
              "Unix timestamp of the most recent successful recomputation."
            ],
            "type": "i64"
          },
          {
            "name": "lastUpdatedSlot",
            "docs": [
              "Slot of the most recent successful recomputation."
            ],
            "type": "u64"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed for account derivation."
            ],
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved bytes for forward-compatible layout expansion."
            ],
            "type": {
              "array": [
                "u8",
                95
              ]
            }
          }
        ]
      }
    },
    {
      "name": "marketStatsRefreshedEvent",
      "docs": [
        "Event emitted when the canonical market-stats PDA is refreshed."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "marketStatsPda",
            "docs": [
              "Canonical market-stats PDA."
            ],
            "type": "pubkey"
          },
          {
            "name": "offerPda",
            "docs": [
              "Offer PDA used for recomputation."
            ],
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "docs": [
              "Unix timestamp of the successful refresh."
            ],
            "type": "i64"
          },
          {
            "name": "slot",
            "docs": [
              "Slot of the successful refresh."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "maxMintAmountConfiguredEvent",
      "docs": [
        "Event emitted when the per-mint amount cap is configured."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldMaxMintAmount",
            "docs": [
              "The previous per-mint cap (0 = no cap)"
            ],
            "type": "u64"
          },
          {
            "name": "newMaxMintAmount",
            "docs": [
              "The new per-mint cap (0 = no cap)"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "maxSupplyConfiguredEvent",
      "docs": [
        "Event emitted when the maximum supply cap is successfully configured",
        "",
        "Provides transparency for tracking max supply configuration changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldMaxSupply",
            "docs": [
              "The previous maximum supply cap (0 = no cap)"
            ],
            "type": "u64"
          },
          {
            "name": "newMaxSupply",
            "docs": [
              "The new maximum supply cap (0 = no cap)"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "mintAuthorityTransferredToBossEvent",
      "docs": [
        "Event emitted when mint authority is successfully transferred from program PDA to boss",
        "",
        "Provides transparency for tracking mint authority changes and emergency recovery operations."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mint",
            "docs": [
              "The mint whose authority was transferred"
            ],
            "type": "pubkey"
          },
          {
            "name": "oldAuthority",
            "docs": [
              "The previous authority (program PDA)"
            ],
            "type": "pubkey"
          },
          {
            "name": "newAuthority",
            "docs": [
              "The new authority (boss account)"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "mintAuthorityTransferredToProgramEvent",
      "docs": [
        "Event emitted when mint authority is successfully transferred from boss to program PDA",
        "",
        "Provides transparency for tracking mint authority changes and enabling programmatic control."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mint",
            "docs": [
              "The mint whose authority was transferred"
            ],
            "type": "pubkey"
          },
          {
            "name": "oldAuthority",
            "docs": [
              "The previous authority (boss account)"
            ],
            "type": "pubkey"
          },
          {
            "name": "newAuthority",
            "docs": [
              "The new authority (program PDA)"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "oNycMintUpdatedEvent",
      "docs": [
        "Event emitted when the ONyc token mint is successfully updated",
        "",
        "Provides transparency for tracking ONyc mint configuration changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldOnycMint",
            "docs": [
              "The previous ONyc mint public key before the update"
            ],
            "type": "pubkey"
          },
          {
            "name": "newOnycMint",
            "docs": [
              "The new ONyc mint public key after the update"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offer",
      "docs": [
        "Token exchange offer with dynamic APR-based pricing",
        "",
        "Stores configuration for token pair exchanges with time-based pricing vectors",
        "that implement compound interest growth using Annual Percentage Rate (APR).",
        "Each offer is unique per token pair and supports up to 10 pricing vectors."
      ],
      "serialization": "bytemuck",
      "repr": {
        "kind": "c"
      },
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "tokenInMint",
            "docs": [
              "Input token mint for the exchange"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenOutMint",
            "docs": [
              "Output token mint for the exchange"
            ],
            "type": "pubkey"
          },
          {
            "name": "vectors",
            "docs": [
              "Array of pricing vectors defining price evolution over time"
            ],
            "type": {
              "array": [
                {
                  "defined": {
                    "name": "offerVector"
                  }
                },
                10
              ]
            }
          },
          {
            "name": "feeBasisPoints",
            "docs": [
              "Fee in basis points, capped at 1000 bps (10%), charged when taking the offer."
            ],
            "type": "u16"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed for account derivation"
            ],
            "type": "u8"
          },
          {
            "name": "needsApproval",
            "docs": [
              "Whether taking the offer requires a signature from state.approver1 or state.approver2."
            ],
            "type": "u8"
          },
          {
            "name": "allowPermissionless",
            "docs": [
              "Whether the offer allows permissionless operations (0 = false, 1 = true)"
            ],
            "type": "u8"
          },
          {
            "name": "disabled",
            "docs": [
              "Whether the offer is disabled by emergency controls (0 = false, 1 = true)"
            ],
            "type": "u8"
          },
          {
            "name": "feeBasisPointsPermissionless",
            "docs": [
              "Fee in basis points charged by permissionless offer execution."
            ],
            "type": "u16"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved space for future fields"
            ],
            "type": {
              "array": [
                "u8",
                128
              ]
            }
          }
        ]
      }
    },
    {
      "name": "offerAccess",
      "docs": [
        "Who may trade: approver-signed users only, or anyone."
      ],
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "permissioned"
          },
          {
            "name": "permissionless"
          },
          {
            "name": "whitelisted"
          }
        ]
      }
    },
    {
      "name": "offerConfig",
      "docs": [
        "One immutable directed mint pair, access and execution mode, with replaceable",
        "component references.",
        "",
        "The boss selects the external asset. A Pricer, at creation or replacement, must",
        "be enabled and price the offer's managed mint. Its denomination is not checked:",
        "`PricingDenomination::Usd` is the only one; adding another needs that check."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "tokenInMint",
            "type": "pubkey"
          },
          {
            "name": "tokenOutMint",
            "type": "pubkey"
          },
          {
            "name": "instanceId",
            "docs": [
              "Boss-chosen identity within the directed pair: the PDA is",
              "`[\"offer_config\", token_in_mint, token_out_mint, instance_id_le]`, so any number",
              "of offers, with any access and execution modes, can exist per pair."
            ],
            "type": "u64"
          },
          {
            "name": "access",
            "type": {
              "defined": {
                "name": "offerAccess"
              }
            }
          },
          {
            "name": "execution",
            "type": {
              "defined": {
                "name": "offerExecution"
              }
            }
          },
          {
            "name": "direction",
            "type": {
              "defined": {
                "name": "offerDirection"
              }
            }
          },
          {
            "name": "pricer",
            "docs": [
              "Explicit price source, validated against this offer's mint pair on assignment."
            ],
            "type": "pubkey"
          },
          {
            "name": "quoter",
            "type": "pubkey"
          },
          {
            "name": "pressureState",
            "docs": [
              "Explicit pair pressure-accounting link, independent of quote selection.",
              "Default means untracked NAV; PropAmm requires its own canonical state."
            ],
            "type": "pubkey"
          },
          {
            "name": "feeConfig",
            "type": "pubkey"
          },
          {
            "name": "proceedsVault",
            "type": "pubkey"
          },
          {
            "name": "sourceVault",
            "docs": [
              "Output-mint custody: pay from inventory when set, otherwise mint managed output.",
              "Mandatory for ManagedToAsset. Supports modular Liquidity, legacy configurable,",
              "or redemption custody; default means absent."
            ],
            "type": "pubkey"
          },
          {
            "name": "destinationVault",
            "docs": [
              "Input-mint custody: buy assets refill its target; managed sell input is",
              "transferred here instead of burned. Default means absent. PropAmm buys",
              "require it as their funded asset-side curve liquidity."
            ],
            "type": "pubkey"
          },
          {
            "name": "haircutVault",
            "docs": [
              "Haircut custody for Prop AMM sells without a destination: the haircut share of",
              "the net managed input is transferred here and only the paid share is burned.",
              "Required for those offers and default (absent) for every other offer."
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInDecimals",
            "type": "u8"
          },
          {
            "name": "tokenOutDecimals",
            "type": "u8"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                128
              ]
            }
          }
        ]
      }
    },
    {
      "name": "offerConfigCreatedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "offerConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "offerConfigEnabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "offerConfigUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": {
              "defined": {
                "name": "offerConfig"
              }
            }
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "offerConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "offerDirection",
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "assetToManaged"
          },
          {
            "name": "managedToAsset"
          }
        ]
      }
    },
    {
      "name": "offerDisabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "type": "pubkey"
          },
          {
            "name": "disabled",
            "type": "bool"
          },
          {
            "name": "signer",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerExecutedEvent",
      "docs": [
        "Accounting for one completed offer execution, in mint base units."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "access",
            "type": {
              "defined": {
                "name": "offerAccess"
              }
            }
          },
          {
            "name": "execution",
            "type": {
              "defined": {
                "name": "offerExecution"
              }
            }
          },
          {
            "name": "direction",
            "type": {
              "defined": {
                "name": "offerDirection"
              }
            }
          },
          {
            "name": "grossInputAmount",
            "type": "u64"
          },
          {
            "name": "feeAmount",
            "type": "u64"
          },
          {
            "name": "netInputAmount",
            "type": "u64"
          },
          {
            "name": "amountOut",
            "type": "u64"
          },
          {
            "name": "price",
            "docs": [
              "Selected offer Pricer's USD price, scale 9."
            ],
            "type": "u64"
          },
          {
            "name": "liquidityRefillAmount",
            "docs": [
              "Net asset input refilled into destination custody before output settlement."
            ],
            "type": "u64"
          },
          {
            "name": "proceedsAmount",
            "type": "u64"
          },
          {
            "name": "sourceAmount",
            "docs": [
              "Output paid from source inventory, in the output mint's base units."
            ],
            "type": "u64"
          },
          {
            "name": "destinationAmount",
            "docs": [
              "Net input deposited into destination custody, in input mint base units."
            ],
            "type": "u64"
          },
          {
            "name": "haircutAmount",
            "docs": [
              "Managed input retained in the Haircut vault instead of burned (Prop AMM sells)."
            ],
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "offerExecution",
      "docs": [
        "How a trade settles: atomically in `take_offer`, or as an escrowed request that",
        "the worker fills, possibly partially. Each fill uses the offer's quoter, fee and",
        "custody exactly as `take_offer` would, at the price current at that fill."
      ],
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "instant"
          },
          {
            "name": "worker"
          }
        ]
      }
    },
    {
      "name": "offerFeeUpdatedEvent",
      "docs": [
        "Event emitted when an offer's fee is successfully updated",
        "",
        "Provides transparency for tracking fee changes and offer configuration modifications."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer whose fee was updated"
            ],
            "type": "pubkey"
          },
          {
            "name": "oldFeeBasisPoints",
            "docs": [
              "Previous fee in basis points (1000 = 10%)"
            ],
            "type": "u16"
          },
          {
            "name": "newFeeBasisPoints",
            "docs": [
              "New fee in basis points (1000 = 10%)"
            ],
            "type": "u16"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that authorized the fee update"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerMadeEvent",
      "docs": [
        "Event emitted when an offer is successfully created",
        "",
        "Provides transparency for tracking offer creation and configuration parameters."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the newly created offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInMint",
            "docs": [
              "The input token mint for the offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenOutMint",
            "docs": [
              "The output token mint for the offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "feeBasisPoints",
            "docs": [
              "Fee in basis points, capped at 1000 bps (10%), charged when taking the offer."
            ],
            "type": "u16"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that created and owns the offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "needsApproval",
            "docs": [
              "Whether taking the offer requires a signature from state.approver1 or state.approver2"
            ],
            "type": "bool"
          },
          {
            "name": "allowPermissionless",
            "docs": [
              "Whether the offer allows permissionless operations"
            ],
            "type": "bool"
          }
        ]
      }
    },
    {
      "name": "offerPermissionlessFeeUpdatedEvent",
      "docs": [
        "Event emitted when an offer's permissionless fee is updated."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer whose permissionless fee was updated."
            ],
            "type": "pubkey"
          },
          {
            "name": "oldFeeBasisPointsPermissionless",
            "docs": [
              "Previous permissionless fee in basis points (1000 = 10%)."
            ],
            "type": "u16"
          },
          {
            "name": "newFeeBasisPointsPermissionless",
            "docs": [
              "New permissionless fee in basis points (1000 = 10%)."
            ],
            "type": "u16"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that authorized the fee update."
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerPressureStateSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "previousState",
            "type": "pubkey"
          },
          {
            "name": "pressureState",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "offerTakenEvent",
      "docs": [
        "Event emitted when an offer is successfully taken",
        "",
        "Provides transparency for tracking offer execution and token exchange details."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer that was executed"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInAmount",
            "docs": [
              "Amount of token_in paid by the user after fee deduction"
            ],
            "type": "u64"
          },
          {
            "name": "tokenOutAmount",
            "docs": [
              "Amount of token_out received by the user"
            ],
            "type": "u64"
          },
          {
            "name": "feeAmount",
            "docs": [
              "Fee amount deducted from the original token_in payment"
            ],
            "type": "u64"
          },
          {
            "name": "user",
            "docs": [
              "Public key of the user who executed the offer"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerTakenPermissionlessEvent",
      "docs": [
        "Event emitted when an offer is successfully executed via permissionless flow",
        "",
        "Provides transparency for tracking permissionless offer execution with intermediary routing."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer that was executed"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInAmount",
            "docs": [
              "Amount of token_in paid by the user after fee deduction"
            ],
            "type": "u64"
          },
          {
            "name": "tokenOutAmount",
            "docs": [
              "Amount of token_out received by the user"
            ],
            "type": "u64"
          },
          {
            "name": "feeAmount",
            "docs": [
              "Fee amount deducted from the original token_in payment"
            ],
            "type": "u64"
          },
          {
            "name": "user",
            "docs": [
              "Public key of the user who executed the offer"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerVaultDepositEvent",
      "docs": [
        "Event emitted when tokens are successfully deposited to the offer vault",
        "",
        "Provides transparency for tracking vault funding and token availability."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mint",
            "docs": [
              "The token mint that was deposited"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "Amount of tokens deposited to the vault"
            ],
            "type": "u64"
          },
          {
            "name": "depositor",
            "docs": [
              "The depositor account that made the deposit"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerVaultWithdrawEvent",
      "docs": [
        "Event emitted when tokens are successfully withdrawn from the offer vault",
        "",
        "Provides transparency for tracking vault withdrawals and fund management."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mint",
            "docs": [
              "The token mint that was withdrawn"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "Amount of tokens withdrawn from the vault"
            ],
            "type": "u64"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that performed the withdrawal"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "offerVector",
      "docs": [
        "Time-based pricing vector with APR-driven compound growth",
        "",
        "Defines price evolution over time using Annual Percentage Rate (APR) with",
        "discrete pricing steps. Each vector becomes active at start_time and",
        "implements compound interest pricing until the next vector activates."
      ],
      "serialization": "bytemuck",
      "repr": {
        "kind": "c"
      },
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "startTime",
            "docs": [
              "Activation time. If omitted during insertion, defaults to max(base_time, current_time)."
            ],
            "type": "u64"
          },
          {
            "name": "baseTime",
            "docs": [
              "Base timestamp used for elapsed-time price growth."
            ],
            "type": "u64"
          },
          {
            "name": "basePrice",
            "docs": [
              "Initial price with scale=9 (1_000_000_000 = 1.0) at vector start"
            ],
            "type": "u64"
          },
          {
            "name": "apr",
            "docs": [
              "Annual Percentage Rate scaled by 1_000_000 (1_000_000 = 100% APR; 10_000 = 1%)",
              "",
              "Determines compound interest rate for price growth over time.",
              "Scale=6 where 10_000 = 1% annual rate and 1_000_000 = 100%."
            ],
            "type": "u64"
          },
          {
            "name": "priceFixDuration",
            "docs": [
              "Duration in seconds for each discrete pricing step"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "offerVectorAddedEvent",
      "docs": [
        "Event emitted when a pricing vector is successfully added to an offer",
        "",
        "Provides transparency for tracking pricing vector additions and configurations."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer to which the vector was added"
            ],
            "type": "pubkey"
          },
          {
            "name": "startTime",
            "docs": [
              "Start time when the vector becomes active."
            ],
            "type": "u64"
          },
          {
            "name": "baseTime",
            "docs": [
              "Base timestamp used for elapsed-time price growth."
            ],
            "type": "u64"
          },
          {
            "name": "basePrice",
            "docs": [
              "Base price with 9 decimal precision at the vector start"
            ],
            "type": "u64"
          },
          {
            "name": "apr",
            "docs": [
              "Annual Percentage Rate with scale=6 (10_000 = 1%, 1_000_000 = 100%)"
            ],
            "type": "u64"
          },
          {
            "name": "priceFixDuration",
            "docs": [
              "Duration in seconds for each discrete pricing step"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "offerVectorDeletedEvent",
      "docs": [
        "Event emitted when a pricing vector is successfully deleted from an offer",
        "",
        "Provides transparency for tracking pricing vector removals and offer configuration changes."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerPda",
            "docs": [
              "The PDA address of the offer from which the vector was deleted"
            ],
            "type": "pubkey"
          },
          {
            "name": "vectorStartTime",
            "docs": [
              "Start time of the deleted pricing vector"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "offerVectorEvictedEvent",
      "docs": [
        "Event emitted when old pricing vectors are retired from an offer"
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerTokenInMint",
            "docs": [
              "The token in mint of the offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "offerTokenOutMint",
            "docs": [
              "The token out mint of the offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "vectorStartTime",
            "docs": [
              "Start time of the retired pricing vector"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "onycBufferSwitchedToPerMintEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "legacyBufferState",
            "type": "pubkey"
          },
          {
            "name": "bufferState",
            "type": "pubkey"
          },
          {
            "name": "supply",
            "docs": [
              "Supply both engines agree on at the switch; the per-mint BUFFER starts here."
            ],
            "type": "u64"
          },
          {
            "name": "grossApr",
            "type": "u64"
          },
          {
            "name": "managementFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeBasisPoints",
            "type": "u16"
          },
          {
            "name": "performanceFeeHighWatermark",
            "type": "u64"
          },
          {
            "name": "performanceFeeHighWatermarkEnabled",
            "type": "bool"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "onycPricerSyncedEvent",
      "docs": [
        "Records the Pricer's complete vector set after the copy."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "mainOffer",
            "type": "pubkey"
          },
          {
            "name": "vectors",
            "type": {
              "array": [
                {
                  "defined": {
                    "name": "pricingVector"
                  }
                },
                10
              ]
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "onycTokensMintedEvent",
      "docs": [
        "Event emitted when ONyc tokens are successfully minted to the boss account",
        "",
        "Provides transparency for tracking token minting operations performed by the boss."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "onycMint",
            "docs": [
              "The ONyc mint from which tokens were minted"
            ],
            "type": "pubkey"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that received the newly minted tokens"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "The amount of tokens minted in base units"
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "permissionlessAuthority",
      "docs": [
        "Program-derived authority for permissionless token routing operations",
        "",
        "This PDA manages intermediary accounts used for permissionless offer execution,",
        "enabling secure token routing without direct user-boss relationships."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "name",
            "docs": [
              "Optional name identifier for the authority (max 50 characters)"
            ],
            "type": "string"
          }
        ]
      }
    },
    {
      "name": "pricer",
      "docs": [
        "Independent price source for an immutable managed mint and denomination.",
        "",
        "Multiple instances may price the same mint in the same denomination.",
        "Instance zero is the canonical USD source for token-wide BUFFER and reporting."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "instanceId",
            "type": "u64"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "denomination",
            "type": {
              "defined": {
                "name": "pricingDenomination"
              }
            }
          },
          {
            "name": "vectors",
            "docs": [
              "Fixed slots; `start_time == 0` denotes an empty slot, as in legacy Offer."
            ],
            "type": {
              "array": [
                {
                  "defined": {
                    "name": "pricingVector"
                  }
                },
                10
              ]
            }
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                64
              ]
            }
          }
        ]
      }
    },
    {
      "name": "pricerCreatedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "pricer"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "pricerEnabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "pricerVectorAddedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "vector",
            "type": {
              "defined": {
                "name": "pricingVector"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "pricerVectorDeletedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "vectorStartTime",
            "type": "u64"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "pricerVectorEvictedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "pricer",
            "type": "pubkey"
          },
          {
            "name": "vectorStartTime",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "pricingDenomination",
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "usd"
          }
        ]
      }
    },
    {
      "name": "pricingVector",
      "docs": [
        "Price evolution only; vectors belong to a Pricer, never to an offer."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "startTime",
            "type": "u64"
          },
          {
            "name": "baseTime",
            "type": "u64"
          },
          {
            "name": "basePrice",
            "docs": [
              "USD price per managed token, scale 9."
            ],
            "type": "u64"
          },
          {
            "name": "apr",
            "docs": [
              "Annual rate, scale 6 (1_000_000 = 100%)."
            ],
            "type": "u64"
          },
          {
            "name": "priceFixDuration",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "propAmmCadenceU0MaxSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "propAmmState",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": "u32"
          },
          {
            "name": "cadenceU0MaxScaled",
            "type": "u32"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "propAmmConfig",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "epochDurationSeconds",
            "type": "u64"
          },
          {
            "name": "curveExponentScaled",
            "type": "u32"
          },
          {
            "name": "cadenceThreshold",
            "type": "u32"
          },
          {
            "name": "cadenceWaveScaled",
            "type": "u32"
          },
          {
            "name": "wallSensitivityScaled",
            "type": "u32"
          },
          {
            "name": "curvePegHaircutBps",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "propAmmConfigUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "propAmmState",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": {
              "defined": {
                "name": "propAmmConfig"
              }
            }
          },
          {
            "name": "config",
            "type": {
              "defined": {
                "name": "propAmmConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "propAmmConfiguredEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offer",
            "type": "pubkey"
          },
          {
            "name": "assetMint",
            "type": "pubkey"
          },
          {
            "name": "onycMint",
            "type": "pubkey"
          },
          {
            "name": "oldEnabled",
            "type": "bool"
          },
          {
            "name": "newEnabled",
            "type": "bool"
          },
          {
            "name": "oldCurvePegHaircutBps",
            "type": "u16"
          },
          {
            "name": "newCurvePegHaircutBps",
            "type": "u16"
          },
          {
            "name": "oldCurveExponentScaled",
            "type": "u32"
          },
          {
            "name": "newCurveExponentScaled",
            "type": "u32"
          },
          {
            "name": "oldCadenceThreshold",
            "type": "u32"
          },
          {
            "name": "newCadenceThreshold",
            "type": "u32"
          },
          {
            "name": "oldCadenceWaveScaled",
            "type": "u32"
          },
          {
            "name": "newCadenceWaveScaled",
            "type": "u32"
          },
          {
            "name": "oldEpochDurationSeconds",
            "type": "i64"
          },
          {
            "name": "newEpochDurationSeconds",
            "type": "i64"
          },
          {
            "name": "oldWallSensitivityScaled",
            "type": "u32"
          },
          {
            "name": "newWallSensitivityScaled",
            "type": "u32"
          },
          {
            "name": "oldMinimumSellHaircutOnyc",
            "type": "u64"
          },
          {
            "name": "newMinimumSellHaircutOnyc",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "propAmmPairState",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offer",
            "type": "pubkey"
          },
          {
            "name": "assetMint",
            "type": "pubkey"
          },
          {
            "name": "onycMint",
            "type": "pubkey"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "curvePegHaircutBps",
            "type": "u16"
          },
          {
            "name": "curveExponentScaled",
            "type": "u32"
          },
          {
            "name": "cadenceThreshold",
            "type": "u32"
          },
          {
            "name": "cadenceWaveScaled",
            "docs": [
              "Maximum cadence-wave `y`, scaled by [`CADENCE_WAVE_SCALE`]."
            ],
            "type": "u32"
          },
          {
            "name": "epochDurationSeconds",
            "type": "i64"
          },
          {
            "name": "wallSensitivityScaled",
            "type": "u32"
          },
          {
            "name": "minimumSellHaircutOnyc",
            "type": "u64"
          },
          {
            "name": "currSellValueStable",
            "type": "u64"
          },
          {
            "name": "currBuyValueStable",
            "type": "u64"
          },
          {
            "name": "prevNetSellValueStable",
            "type": "u64"
          },
          {
            "name": "currSellTradeCount",
            "type": "u32"
          },
          {
            "name": "epochStart",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "type": {
              "array": [
                "u8",
                284
              ]
            }
          }
        ]
      }
    },
    {
      "name": "propAmmState",
      "docs": [
        "One immutable pair per Prop AMM quoter; both directed offers may share its pressure."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "quoter",
            "type": "pubkey"
          },
          {
            "name": "assetMint",
            "type": "pubkey"
          },
          {
            "name": "managedMint",
            "type": "pubkey"
          },
          {
            "name": "config",
            "type": {
              "defined": {
                "name": "propAmmConfig"
              }
            }
          },
          {
            "name": "currentSellValueStable",
            "docs": [
              "Aggregate values in asset base units; widened beyond individual SPL transfers."
            ],
            "type": "u128"
          },
          {
            "name": "currentBuyValueStable",
            "type": "u128"
          },
          {
            "name": "previousNetSellValueStable",
            "type": "u128"
          },
          {
            "name": "previousNetBuyValueStable",
            "type": "u128"
          },
          {
            "name": "epochStart",
            "docs": [
              "Scheduled epoch boundary. Rollover preserves alignment, even after idle time."
            ],
            "type": "i64"
          },
          {
            "name": "currentSellTradeCount",
            "type": "u32"
          },
          {
            "name": "currentBuyTradeCount",
            "type": "u32"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "cadenceU0MaxScaled",
            "docs": [
              "Utilization the cadence wave of each direction starts from once that",
              "direction's trade count has reached `cadence_threshold` (ramped below it).",
              "Scale 10_000 (10_000 = utilization 1.0, at most 10_000); a utilization, not",
              "basis points of haircut. 0 disables the shift. Taken from the front of",
              "`reserved`, so earlier accounts read 0 and no other field moves."
            ],
            "type": "u32"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                124
              ]
            }
          }
        ]
      }
    },
    {
      "name": "propAmmStateCreatedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "propAmmState",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "propAmmState"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "quoter",
      "docs": [
        "Reusable quote dispatch. Prop AMM configuration lives in a companion PropAmmState."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "kind",
            "type": {
              "defined": {
                "name": "quoterKind"
              }
            }
          },
          {
            "name": "instanceId",
            "type": "u64"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                64
              ]
            }
          }
        ]
      }
    },
    {
      "name": "quoterCreatedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "quoter",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "quoter"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "quoterEnabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "quoter",
            "type": "pubkey"
          },
          {
            "name": "enabled",
            "type": "bool"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "quoterKind",
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "nav"
          },
          {
            "name": "propAmm"
          }
        ]
      }
    },
    {
      "name": "redemptionOffer",
      "docs": [
        "Redemption offer for converting ONyc tokens back to a paired output asset.",
        "",
        "Manages the redemption process where users can exchange ONyc (in-token)",
        "for the original offer's input asset (out-token) at the current NAV price.",
        "This is the inverse of the standard Offer which exchanges that asset for ONyc."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offer",
            "docs": [
              "Reference to the original Offer PDA that this redemption offer is associated with"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInMint",
            "docs": [
              "Input token mint for redemptions (e.g., ONyc)"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenOutMint",
            "docs": [
              "Output token mint for redemptions (e.g., USDC)"
            ],
            "type": "pubkey"
          },
          {
            "name": "executedRedemptions",
            "docs": [
              "Cumulative total of all executed redemptions over the contract's lifetime",
              "",
              "This tracks the cumulative gross token_in amount fulfilled across redemption",
              "requests, before fee deduction. Net token_in may be burned or transferred",
              "to proceeds depending on mint authority.",
              "Uses u128 for aggregate accounting across requests."
            ],
            "type": "u128"
          },
          {
            "name": "requestedRedemptions",
            "docs": [
              "Total amount of pending redemption requests",
              "",
              "This tracks ONyc tokens that are locked in pending redemption requests.",
              "Uses u128 for aggregate accounting across requests."
            ],
            "type": "u128"
          },
          {
            "name": "feeBasisPoints",
            "docs": [
              "Fee in basis points (1000 = 10%) charged when the worker fulfills requests"
            ],
            "type": "u16"
          },
          {
            "name": "gap",
            "docs": [
              "Reserved gap retained in this position so existing redemption offers keep their layout."
            ],
            "type": "u64"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed for account derivation"
            ],
            "type": "u8"
          },
          {
            "name": "vaultTargetBps",
            "docs": [
              "Target token-out balance for the redemption vault as basis points of TVL.",
              "",
              "A value of 0 disables automatic inflow into the redemption vault; net inflow",
              "goes to the configured proceeds vault instead."
            ],
            "type": "u16"
          },
          {
            "name": "disabled",
            "docs": [
              "Whether the redemption offer is disabled by targeted emergency controls (0 = false, 1 = true)"
            ],
            "type": "u8"
          },
          {
            "name": "feeBasisPointsPropAmmSell",
            "docs": [
              "Fee in basis points (1000 = 10%) charged when Prop AMM sell fulfills redemptions"
            ],
            "type": "u16"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved space for future fields"
            ],
            "type": {
              "array": [
                "u8",
                104
              ]
            }
          }
        ]
      }
    },
    {
      "name": "redemptionOfferCreatedEvent",
      "docs": [
        "Event emitted when a redemption offer is successfully created",
        "",
        "Provides transparency for tracking redemption offer creation and configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionOfferPda",
            "docs": [
              "The PDA address of the newly created redemption offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "offer",
            "docs": [
              "Reference to the original offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInMint",
            "docs": [
              "The input token mint for redemptions (ONyc)"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenOutMint",
            "docs": [
              "The output token mint for redemptions (e.g., USDC)"
            ],
            "type": "pubkey"
          },
          {
            "name": "feeBasisPoints",
            "docs": [
              "Fee in basis points, capped at 1000 bps (10%), charged when fulfilling redemption requests."
            ],
            "type": "u16"
          },
          {
            "name": "feeBasisPointsPropAmmSell",
            "docs": [
              "Fee in basis points, capped at 1000 bps (10%), charged when Prop AMM sell fulfills redemptions."
            ],
            "type": "u16"
          },
          {
            "name": "vaultTargetBps",
            "docs": [
              "Target token-out vault balance as basis points of TVL."
            ],
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "redemptionOfferDisabledSetEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionOfferPda",
            "type": "pubkey"
          },
          {
            "name": "disabled",
            "type": "bool"
          },
          {
            "name": "signer",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "redemptionOfferFeeUpdatedEvent",
      "docs": [
        "Event emitted when a redemption offer's fee is successfully updated",
        "",
        "Provides transparency for tracking fee changes and redemption offer configuration modifications."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionOfferPda",
            "docs": [
              "The PDA address of the redemption offer whose fee was updated"
            ],
            "type": "pubkey"
          },
          {
            "name": "oldFeeBasisPoints",
            "docs": [
              "Previous fee in basis points."
            ],
            "type": "u16"
          },
          {
            "name": "newFeeBasisPoints",
            "docs": [
              "New fee in basis points, capped at 1000 bps (10%)."
            ],
            "type": "u16"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that authorized the fee update"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "redemptionOfferPropAmmSellFeeUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionOfferPda",
            "type": "pubkey"
          },
          {
            "name": "oldFeeBasisPointsPropAmmSell",
            "type": "u16"
          },
          {
            "name": "newFeeBasisPointsPropAmmSell",
            "type": "u16"
          },
          {
            "name": "boss",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "redemptionOfferVaultTargetUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionOfferPda",
            "type": "pubkey"
          },
          {
            "name": "oldVaultTargetBps",
            "type": "u16"
          },
          {
            "name": "newVaultTargetBps",
            "type": "u16"
          },
          {
            "name": "boss",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "redemptionRequest",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offer",
            "docs": [
              "Reference to the RedemptionOffer PDA"
            ],
            "type": "pubkey"
          },
          {
            "name": "requestId",
            "docs": [
              "Frontend-generated identifier for this request.",
              "",
              "Its UTF-8 bytes are used with the offer and redeemer keys to derive this account's PDA."
            ],
            "type": "string"
          },
          {
            "name": "redeemer",
            "docs": [
              "User requesting the redemption"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "Amount of token_in tokens requested for redemption"
            ],
            "type": "u64"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed for account derivation"
            ],
            "type": "u8"
          },
          {
            "name": "fulfilledAmount",
            "docs": [
              "Amount of token_in tokens that have already been fulfilled (partial fulfillment tracking)",
              "",
              "Starts at 0. Incremented by each partial or full fulfillment call.",
              "When fulfilled_amount == amount the request is fully settled and the account is closed.",
              "remaining = amount - fulfilled_amount is still locked in the redemption vault."
            ],
            "type": "u64"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved space preserves the 216-byte account allocation with a 32-byte request ID."
            ],
            "type": {
              "array": [
                "u8",
                91
              ]
            }
          }
        ]
      }
    },
    {
      "name": "redemptionRequestCancelledEvent",
      "docs": [
        "Event emitted when a redemption request is successfully cancelled",
        "",
        "Provides transparency for tracking cancelled redemption requests."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionRequestPda",
            "docs": [
              "The PDA address of the cancelled redemption request"
            ],
            "type": "pubkey"
          },
          {
            "name": "redemptionOffer",
            "docs": [
              "Reference to the redemption offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "redeemer",
            "docs": [
              "User who requested the redemption"
            ],
            "type": "pubkey"
          },
          {
            "name": "originalAmount",
            "docs": [
              "Original total amount of token_in tokens in the request"
            ],
            "type": "u64"
          },
          {
            "name": "returnedAmount",
            "docs": [
              "Amount of token_in tokens returned to the redeemer",
              "(original_amount - fulfilled_amount; may be less than original_amount for partially fulfilled requests)"
            ],
            "type": "u64"
          },
          {
            "name": "cancelledBy",
            "docs": [
              "The signer who cancelled the request"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "redemptionRequestCreatedEvent",
      "docs": [
        "Event emitted when a redemption request is successfully created",
        "",
        "Provides transparency for tracking redemption requests and their configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionRequestPda",
            "docs": [
              "The PDA address of the newly created redemption request"
            ],
            "type": "pubkey"
          },
          {
            "name": "redemptionOfferPda",
            "docs": [
              "Reference to the redemption offer"
            ],
            "type": "pubkey"
          },
          {
            "name": "redeemer",
            "docs": [
              "User requesting the redemption"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "Amount of token_in tokens requested for redemption"
            ],
            "type": "u64"
          },
          {
            "name": "requestId",
            "docs": [
              "Frontend-generated identifier for this request"
            ],
            "type": "string"
          }
        ]
      }
    },
    {
      "name": "redemptionRequestFulfilledEvent",
      "docs": [
        "Event emitted when a redemption request is fulfilled (fully or partially)",
        "",
        "Provides transparency for tracking redemption fulfillment and token exchange details."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "redemptionRequestPda",
            "docs": [
              "The PDA address of the fulfilled redemption request"
            ],
            "type": "pubkey"
          },
          {
            "name": "redemptionOfferPda",
            "docs": [
              "Reference to the redemption offer pda"
            ],
            "type": "pubkey"
          },
          {
            "name": "redeemer",
            "docs": [
              "User who created the redemption request"
            ],
            "type": "pubkey"
          },
          {
            "name": "tokenInNetAmount",
            "docs": [
              "Net amount of token_in tokens burned/transferred in this fulfillment call (after fees)"
            ],
            "type": "u64"
          },
          {
            "name": "tokenInFeeAmount",
            "docs": [
              "Fee amount deducted from token_in in this fulfillment call"
            ],
            "type": "u64"
          },
          {
            "name": "tokenOutAmount",
            "docs": [
              "Amount of token_out tokens received by the user in this fulfillment call"
            ],
            "type": "u64"
          },
          {
            "name": "currentPrice",
            "docs": [
              "Current price used for the redemption"
            ],
            "type": "u64"
          },
          {
            "name": "fulfilledAmount",
            "docs": [
              "Amount of token_in fulfilled in this call (before fee deduction)"
            ],
            "type": "u64"
          },
          {
            "name": "totalFulfilledAmount",
            "docs": [
              "Cumulative token_in amount fulfilled across all calls for this request"
            ],
            "type": "u64"
          },
          {
            "name": "isFullyFulfilled",
            "docs": [
              "Whether the request is now fully settled (account closed)"
            ],
            "type": "bool"
          }
        ]
      }
    },
    {
      "name": "redemptionVaultDepositEvent",
      "docs": [
        "Event emitted when tokens are successfully deposited to the redemption vault",
        "",
        "Provides transparency for tracking redemption vault funding and token availability."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mint",
            "docs": [
              "The token mint that was deposited"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "Amount of tokens deposited to the vault"
            ],
            "type": "u64"
          },
          {
            "name": "depositor",
            "docs": [
              "The depositor account that made the deposit"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "redemptionVaultWithdrawEvent",
      "docs": [
        "Event emitted when tokens are successfully withdrawn from the redemption vault",
        "",
        "Provides transparency for tracking redemption vault withdrawals and fund management."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mint",
            "docs": [
              "The token mint that was withdrawn"
            ],
            "type": "pubkey"
          },
          {
            "name": "amount",
            "docs": [
              "Amount of tokens withdrawn from the vault"
            ],
            "type": "u64"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that performed the withdrawal"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "reserveVaultDepositedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "amount",
            "type": "u64"
          },
          {
            "name": "mint",
            "type": "pubkey"
          },
          {
            "name": "depositor",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "reserveVaultWithdrawnEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "amount",
            "type": "u64"
          },
          {
            "name": "mint",
            "type": "pubkey"
          },
          {
            "name": "boss",
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "state",
      "docs": [
        "Global program state containing governance and configuration settings",
        "",
        "Stores the core program authority structure, emergency controls, and trusted entities",
        "used for authorization and approval verification across all program operations."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "docs": [
              "Primary program authority with full control over all operations"
            ],
            "type": "pubkey"
          },
          {
            "name": "proposedBoss",
            "docs": [
              "Proposed new boss for two-step ownership transfer"
            ],
            "type": "pubkey"
          },
          {
            "name": "isKilled",
            "docs": [
              "Emergency kill switch to halt guarded value-moving operations when activated"
            ],
            "type": "bool"
          },
          {
            "name": "onycMint",
            "docs": [
              "ONyc token mint used for market calculations and operations"
            ],
            "type": "pubkey"
          },
          {
            "name": "admins",
            "docs": [
              "Array of admin accounts authorized to enable the kill switch"
            ],
            "type": {
              "array": [
                "pubkey",
                20
              ]
            }
          },
          {
            "name": "approver1",
            "docs": [
              "First trusted authority for cryptographic approval verification"
            ],
            "type": "pubkey"
          },
          {
            "name": "approver2",
            "docs": [
              "Second trusted authority for cryptographic approval verification"
            ],
            "type": "pubkey"
          },
          {
            "name": "bump",
            "docs": [
              "PDA bump seed for account derivation"
            ],
            "type": "u8"
          },
          {
            "name": "maxSupply",
            "docs": [
              "Optional supply cap for program-controlled minting paths (0 = no cap)"
            ],
            "type": "u64"
          },
          {
            "name": "worker",
            "docs": [
              "Worker authorized to fulfill or cancel redemptions and settle BUFFER"
            ],
            "type": "pubkey"
          },
          {
            "name": "maxMintAmount",
            "docs": [
              "Optional maximum amount allowed in one logical program mint operation (0 = no cap).",
              "BUFFER accrual applies this to the total gross accrual before fee splitting."
            ],
            "type": "u64"
          },
          {
            "name": "mainOffer",
            "docs": [
              "Main offer account used for market operations and price discovery"
            ],
            "type": "pubkey"
          },
          {
            "name": "onycPerMintBufferActive",
            "docs": [
              "One-way ONyc BUFFER switch: false keeps the legacy singleton BUFFER active (also",
              "accrued by modular ONyc execution); true makes the per-mint BUFFER the only",
              "active one. Set by `switch_onyc_buffer_to_per_mint`; occupies the first",
              "formerly reserved byte, zero on every deployment."
            ],
            "type": "bool"
          },
          {
            "name": "reserved",
            "docs": [
              "Reserved space for future program state extensions"
            ],
            "type": {
              "array": [
                "u8",
                55
              ]
            }
          }
        ]
      }
    },
    {
      "name": "stateClosedEvent",
      "docs": [
        "Event emitted when the state account is successfully closed",
        "",
        "Provides transparency for tracking the closure of the program's main state account."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "statePda",
            "docs": [
              "The PDA address of the state account that was closed"
            ],
            "type": "pubkey"
          },
          {
            "name": "boss",
            "docs": [
              "The boss account that initiated the closure and received the rent"
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "vaultConfig",
      "docs": [
        "EVM ConfigurableVault equivalent; distinct name preserves the legacy discriminator.",
        "",
        "The target SPL custody representation is one ATA per (vault PDA, mint).",
        "Existing physical vaults are not moved or rebound by this model definition."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "kind",
            "type": {
              "defined": {
                "name": "vaultKind"
              }
            }
          },
          {
            "name": "instanceId",
            "type": "u64"
          },
          {
            "name": "withdrawalDestination",
            "docs": [
              "Fixed destination owner; withdrawals pay its ATA for the selected mint.",
              "Fee/Proceeds allow any caller; Liquidity/BufferReserve require State::boss."
            ],
            "type": "pubkey"
          },
          {
            "name": "refillTargetBps",
            "docs": [
              "Liquidity target as a fraction of managed-token TVL; zero disables refill."
            ],
            "type": "u16"
          },
          {
            "name": "refillShareBps",
            "docs": [
              "Share of a buy's net input routed to this vault as its destination, capped",
              "by the remaining refill deficit; the rest goes to proceeds. Zero disables",
              "buy refills, 10,000 fills the whole deficit first."
            ],
            "type": "u16"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "hardWallTargetBps",
            "docs": [
              "Prop AMM hard-wall target as a fraction of managed-token TVL, separate from",
              "the refill target so a vault can be refilled to more than the curve prices",
              "against. Zero means no separate target. See [`VaultConfig::curve_target_bps`]."
            ],
            "type": "u16"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                62
              ]
            }
          }
        ]
      }
    },
    {
      "name": "vaultConfigCreatedEvent",
      "docs": [
        "Records the created account and its complete initial configuration."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "vault",
            "type": "pubkey"
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "vaultConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "vaultConfigDepositedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "vault",
            "type": "pubkey"
          },
          {
            "name": "mint",
            "type": "pubkey"
          },
          {
            "name": "depositor",
            "type": "pubkey"
          },
          {
            "name": "amount",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "vaultConfigUpdatedEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "vault",
            "type": "pubkey"
          },
          {
            "name": "previous",
            "type": {
              "defined": {
                "name": "vaultConfig"
              }
            }
          },
          {
            "name": "configuration",
            "type": {
              "defined": {
                "name": "vaultConfig"
              }
            }
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "vaultConfigWithdrawnEvent",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "vault",
            "type": "pubkey"
          },
          {
            "name": "mint",
            "type": "pubkey"
          },
          {
            "name": "caller",
            "type": "pubkey"
          },
          {
            "name": "destination",
            "type": "pubkey"
          },
          {
            "name": "amount",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "vaultKind",
      "docs": [
        "Reusable business purpose; instance identity is independent of its consumers."
      ],
      "type": {
        "kind": "enum",
        "variants": [
          {
            "name": "fee"
          },
          {
            "name": "proceeds"
          },
          {
            "name": "liquidity"
          },
          {
            "name": "bufferReserve"
          },
          {
            "name": "haircut"
          }
        ]
      }
    },
    {
      "name": "whitelistEntry",
      "docs": [
        "One user's standing access to one Whitelisted offer. PDA",
        "`[\"whitelist\", offer_config, user]`: the boss creates it to add the user",
        "and closes it to remove them. `user` is whoever signs `take_offer`, wallet or PDA."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "reserved",
            "docs": [
              "Zeroed space for fields added by later versions, so existing accounts need",
              "no reallocation."
            ],
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          }
        ]
      }
    },
    {
      "name": "whitelistEntryAddedEvent",
      "docs": [
        "`user` can now take `offer_config`."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "whitelistEntry",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "whitelistEntryRemovedEvent",
      "docs": [
        "`user` can no longer take `offer_config`; the entry's rent went back to the boss."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "boss",
            "type": "pubkey"
          },
          {
            "name": "offerConfig",
            "type": "pubkey"
          },
          {
            "name": "user",
            "type": "pubkey"
          },
          {
            "name": "whitelistEntry",
            "type": "pubkey"
          },
          {
            "name": "timestamp",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "workerUpdatedEvent",
      "docs": [
        "Event emitted when the protocol worker is updated."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oldWorker",
            "docs": [
              "Previous worker public key."
            ],
            "type": "pubkey"
          },
          {
            "name": "newWorker",
            "docs": [
              "New worker public key."
            ],
            "type": "pubkey"
          }
        ]
      }
    }
  ]
};

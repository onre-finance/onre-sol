// Captures the mainnet accounts and program binary that the Rust fork tests load
// into LiteSVM (programs/onreapp/tests/fixtures/mainnet). Run it to refresh them:
//
//   SOL_MAINNET_RPC_URL=<rpc> pnpm tsx scripts/mainnet-fork/snapshot.ts
//
// snapshot.bin layout, little endian: u64 slot, i64 unix time, u32 account count,
// then per account: 32-byte address, 32-byte owner, u64 lamports, u8 executable,
// u32 data length, data.
import { Connection, PublicKey } from "@solana/web3.js";
import { getAssociatedTokenAddressSync, TOKEN_2022_PROGRAM_ID, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import * as fs from "node:fs";
import * as path from "node:path";

const PROGRAM_ID = new PublicKey("onreuGhHHgVzMWSkj2oQDLDtvvGvoepBPkqyaubFcwe");
const LOADER = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");
const MINTS: Record<string, PublicKey> = {
    ONyc: new PublicKey("5Y8NV33Vv7WbnLfq3zBcKSdYPrk7g2KoiQoe7M2tcxp5"),
    USDC: new PublicKey("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"),
    USDG: new PublicKey("2u1tszSeqZ3qBWF3uNGPFc8TzMk2tdiwknnRMWGWjGWH"),
    USDT: new PublicKey("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB"),
};
const OUT = path.resolve("programs/onreapp/tests/fixtures/mainnet");
const conn = new Connection(process.env.SOL_MAINNET_RPC_URL ?? "https://api.mainnet-beta.solana.com", "confirmed");
const pda = (...seeds: (string | Buffer)[]) => PublicKey.findProgramAddressSync(seeds.map((s) => (typeof s === "string" ? Buffer.from(s) : s)), PROGRAM_ID)[0];

const labels = new Map<string, string>();
const wanted = new Map<string, PublicKey>();
const want = (key: PublicKey, label: string) => {
    if (!labels.has(key.toBase58())) labels.set(key.toBase58(), label);
    wanted.set(key.toBase58(), key);
};

// 1. Every account the program owns.
const owned = await conn.getProgramAccounts(PROGRAM_ID);
const discriminators: Record<string, string> = {};
for (const account of JSON.parse(fs.readFileSync("target/idl/onreapp.json", "utf8")).accounts) {
    discriminators[Buffer.from(account.discriminator).toString("hex")] = account.name;
}
for (const { pubkey, account } of owned) {
    const type = discriminators[account.data.subarray(0, 8).toString("hex")];
    want(pubkey, type ?? "program account");
    // Retiring a legacy ONyc offer requires both mints, even for pairs outside MINTS.
    if (type === "Offer") {
        const input = new PublicKey(account.data.subarray(8, 40));
        const output = new PublicKey(account.data.subarray(40, 72));
        if (input.equals(MINTS.ONyc) || output.equals(MINTS.ONyc)) {
            for (const mint of [input, output]) {
                if (!Object.values(MINTS).some((known) => known.equals(mint))) want(mint, "ONyc offer mint");
            }
        }
    }
}

// 2. Mints, and the token accounts of every authority the program uses.
const state = owned.find(({ pubkey }) => pubkey.equals(pda("state")))!;
const boss = new PublicKey(state.account.data.subarray(8, 40));
const owners: [PublicKey, string][] = [
    [pda("offer_vault_authority"), "offer vault authority"],
    [pda("redemption_offer_vault_authority"), "redemption vault authority"],
    [pda("permissionless-1"), "permissionless authority"],
    [pda("reserve_vault_authority"), "BUFFER reserve authority"],
    [pda("mint_authority"), "mint authority"],
    [boss, "boss"],
];
for (const kind of ["offer_fee", "redemption_fee", "permissionless_offer_fee", "management_fee", "performance_fee", "prop_amm_buy_fee", "prop_amm_sell_fee", "offer_proceeds", "prop_amm_proceeds"]) {
    const vault = pda("configurable_vault", kind);
    owners.push([vault, `${kind} vault`]);
    const stored = owned.find(({ pubkey }) => pubkey.equals(vault));
    // ConfigurableVault: discriminator, kind (u8), destination.
    if (stored) owners.push([new PublicKey(stored.account.data.subarray(9, 41)), `${kind} destination`]);
}
// Owners whose ONyc is excluded from circulating supply: discriminator, then 20 keys.
const excluded = owned.find(({ pubkey }) => pubkey.equals(pda("circ_supply_excl_accounts")));
if (excluded) {
    for (let i = 0; i < 20; i++) owners.push([new PublicKey(excluded.account.data.subarray(8 + 32 * i, 40 + 32 * i)), "excluded owner"]);
}
const mintInfos = await conn.getMultipleAccountsInfo(Object.values(MINTS));
Object.entries(MINTS).forEach(([name, mint], i) => {
    want(mint, `${name} mint`);
    const program = mintInfos[i]!.owner;
    if (!program.equals(TOKEN_PROGRAM_ID) && !program.equals(TOKEN_2022_PROGRAM_ID)) throw new Error(`${name} is not a token mint`);
    for (const [owner, label] of owners) {
        if (owner.equals(PublicKey.default)) continue;
        want(getAssociatedTokenAddressSync(mint, owner, true, program), `${name} account of ${label}`);
    }
});

// 3. Fetch everything at one context, and the program binary.
const keys = [...wanted.values()];
const accounts: { key: PublicKey; owner: PublicKey; lamports: number; executable: boolean; data: Buffer }[] = [];
let slot = 0;
for (let i = 0; i < keys.length; i += 100) {
    const chunk = keys.slice(i, i + 100);
    const res = await conn.getMultipleAccountsInfoAndContext(chunk);
    slot = Math.max(slot, res.context.slot);
    res.value.forEach((info, j) => {
        if (info) accounts.push({ key: chunk[j], owner: info.owner, lamports: info.lamports, executable: info.executable, data: info.data });
    });
}
const unixTime = (await conn.getBlockTime(slot))!;
const programData = PublicKey.findProgramAddressSync([PROGRAM_ID.toBuffer()], LOADER)[0];
const elf = (await conn.getAccountInfo(programData))!.data.subarray(45);

// 4. Write the fixture.
accounts.sort((a, b) => a.key.toBase58().localeCompare(b.key.toBase58()));
const header = Buffer.alloc(20);
header.writeBigUInt64LE(BigInt(slot), 0);
header.writeBigInt64LE(BigInt(unixTime), 8);
header.writeUInt32LE(accounts.length, 16);
const parts: Buffer[] = [header];
for (const a of accounts) {
    const meta = Buffer.alloc(13);
    meta.writeBigUInt64LE(BigInt(a.lamports), 0);
    meta.writeUInt8(a.executable ? 1 : 0, 8);
    meta.writeUInt32LE(a.data.length, 9);
    parts.push(a.key.toBuffer(), a.owner.toBuffer(), meta, a.data);
}
fs.mkdirSync(OUT, { recursive: true });
fs.writeFileSync(path.join(OUT, "snapshot.bin"), Buffer.concat(parts));
fs.writeFileSync(path.join(OUT, "onreapp_mainnet.so"), elf);
const lines = [
    "# Mainnet snapshot",
    "",
    "Generated by `scripts/mainnet-fork/snapshot.ts`; do not edit by hand.",
    "",
    `- Slot: ${slot}`,
    `- Unix time: ${unixTime} (${new Date(unixTime * 1000).toISOString()})`,
    `- Accounts: ${accounts.length}`,
    `- Program binary: \`onreapp_mainnet.so\`, ${elf.length} bytes`,
    "",
    "| Address | What | Bytes |",
    "| --- | --- | ---: |",
    ...accounts.map((a) => `| \`${a.key.toBase58()}\` | ${labels.get(a.key.toBase58())} | ${a.data.length} |`),
    "",
];
fs.writeFileSync(path.join(OUT, "README.md"), lines.join("\n"));
console.log(`slot ${slot}, time ${unixTime}, ${accounts.length} accounts (${owned.length} program-owned), binary ${elf.length} bytes`);

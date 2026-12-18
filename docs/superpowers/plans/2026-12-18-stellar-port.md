# Port jagomoko ke Stellar: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menjalankan jagomoko (guild streamer, tip yang terbagi otomatis, quest, battle, jury, treasury, clip bounty, community pool) di Stellar testnet dengan kontrak Soroban, indexer dari Stellar RPC, dan wallet passkey yang biayanya disponsori relayer. Semuanya bisa dijalankan juri dengan satu perintah.

**Architecture:** Kontrak EVM ditulis ulang di `contracts-stellar/` sebagai workspace Rust (satu crate per kontrak plus crate `common`). Kontrak saling memanggil lewat trait `#[contractclient]` di `common`. Indexer baru `indexer-stellar/` mem-polling `getEvents` ke Postgres lewat shim yang meniru API Envio, sehingga handler lama dan tabel Hasura tetap sama. Web mengganti viem/Privy/Kernel/Pimlico dengan `@stellar/stellar-sdk` dan smart-account-kit, dengan transaksi dikirim lewat route `/api/relay` ke OpenZeppelin Channels.

**Tech Stack:** Rust + soroban-sdk 30.1.0, proptest 1.12, Stellar CLI 30.0.1, Reflector oracle, TypeScript (Bun), Postgres 16, Hasura v2, Next.js 16, `@stellar/stellar-sdk` 17.5.0, `smart-account-kit` 0.11.1, `@openzeppelin/relayer-plugin-channels` 0.21.1, Docker Compose.

**Spec:** permintaan user di percakapan 2026-12-18 (Langkah 1–4) dan `docs/superpowers/research/2026-12-18-stellar-port-research.md`. Baca keduanya sebelum mulai. Kontrak sumber: `contracts/src/*.sol`.

## Global Constraints

- Semua kerja di branch `stellar`. Jangan pernah `git rebase`, `git commit --amend` pada commit yang sudah ada, `git push --force`, atau menghapus history.
- Jangan hapus atau ubah `contracts/` (EVM) maupun `indexer/` (Envio). Kode baru ada di `contracts-stellar/` dan `indexer-stellar/`. `web/` boleh diubah.
- Deadline: 2026-12-29 20:00 UTC (30 Des 03:00 WIB). Semua commit harus bertanggal setelah 2026-12-14, dan hanya kerja itu yang dinilai.
- `soroban-sdk = "=30.1.0"` (testutils di dev-dependencies). Jangan pakai crate OpenZeppelin `stellar-*` 0.8.0 karena mensyaratkan soroban-sdk ^28. Target `wasm32v1-none`, build dengan `stellar contract build`.
- `proptest = "1.12"` di dev-dependencies, `ProptestConfig { cases: 256, .. }`.
- Tipe: id = `u64`, jumlah uang = `i128` (tolak `<= 0` dengan error `ZeroAmount`), bps = `u32`, waktu = `u64` (detik, `env.ledger().timestamp()`), XP = `u64`.
- Token utama: kontrak `mock_usdc`, nama "Mock USDC", simbol "mUSDC", **6 desimal** (sama dengan MockUSD, jadi angka di web tidak berubah). XLM memakai Stellar Asset Contract native (`stellar contract id asset --asset native --network testnet`).
- Auth: setiap fungsi yang dulu memakai `msg.sender` sekarang menerima parameter `Address` eksplisit (`from`, `caller`, `backer`, …) di posisi pertama, lalu memanggil `require_auth()`. Pemanggil yang berupa kontrak dicek dengan `stored_address.require_auth()`.
- Soroban melarang re-entrancy (A→B→A). Tidak ada alur yang boleh memanggil balik kontrak yang sedang berjalan.
- Saat kontrak menarik token dari kontrak lain (misalnya quest → vault, vault → strategy), pakai `common::auth::authorize_transfer` (`env.authorize_as_current_contract`). Jangan ada pola approve.
- Event: `#[contractevent]` dengan nama struct sama persis seperti event Solidity (topik pertama otomatis versi snake_case-nya). Field yang dulu `indexed` diberi `#[topic]`. Nama field = snake_case dari nama parameter Solidity. Field yang ditambahkan untuk Stellar dicantumkan per task.
- TTL: setiap tulis ke storage persistent memanggil `common::ttl::bump_persistent` (perpanjang ke 518_400 ledger, sekitar 30 hari, kalau sisa < 120_960). Setiap fungsi publik memanggil `common::ttl::bump_instance`.
- Konstanta (bps, XP, batas waktu, batas panjang string) disalin persis dari kontrak Solidity yang bersangkutan. Timing demo mengikuti `contracts/script/StreamQuestDeployer.sol` dengan `DEMO_MODE=true` (challenge 120 detik, vote jury 300 detik, vote treasury 86400 detik).
- Tip XLM: harga dari Reflector, batas USD min 1_000_000 dan maks 100_000_000 (6 desimal, sama dengan TipSender), umur harga maksimal 900 detik.
- Network: testnet, passphrase `Test SDF Network ; September 2015`, RPC `https://soroban-testnet.stellar.org`, explorer `https://stellar.expert/explorer/testnet`.
- Relayer: OpenZeppelin Channels `https://channels.openzeppelin.com/testnet`. API key hanya di server (`CHANNELS_API_KEY`) dan tidak pernah di-commit.
- README dan `.env.example` tidak boleh berisi secret. Contract ID dan URL publik boleh.
- Web: selain auth (email diganti passkey), pilihan aset tip USDC/XLM, saldo/withdraw XLM di studio, dan penghapusan tip lintas chain, **UI tidak diubah**.

## Review Focus

1. **Retensi event RPC sekitar 7 hari.** Juri yang meng-clone lebih dari 7 hari setelah deploy tetap harus melihat data. Worker memuat snapshot, lalu mendeteksi dan mencatat gap kalau cursor lebih tua dari `oldestLedger`. Test di Task 13.
2. **Relayer disalahgunakan.** `/api/relay` hanya meneruskan invocation ke kontrak jagomoko dengan method yang di-allowlist, plus deploy wallet dari smart-account-kit. Selain itu ditolak dengan 403. Test di Task 16.
3. **Harga Reflector basi, kosong, atau tidak wajar.** Tip XLM harus gagal dengan error jelas (`PriceStale`, `PriceUnavailable`, `BadPrice`), tidak boleh mengkredit nilai USD yang salah. Test di Task 4b.
4. **Entry storage kedaluwarsa (archived).** Data yang dibaca berminggu-minggu kemudian tidak boleh gagal karena TTL. Test di Task 1 (helper) dan Task 11 (extend saat deploy).
5. **Passkey dibatalkan atau browser tidak mendukung WebAuthn.** Status wallet kembali ke state yang bisa dicoba ulang dengan pesan error, tidak macet di "starting". Test di Task 16.

---

## Struktur file

```
contracts-stellar/
  Cargo.toml                    # workspace, soroban-sdk =30.1.0, profile release dari template stellar
  contracts/common/             # lib (bukan kontrak): types, clients, auth, ttl, roles, resolver, math
  contracts/mock_usdc/          # token SEP-41 6 desimal dengan minter
  contracts/practice_faucet/
  contracts/creator_registry/
  contracts/character/
  contracts/split_vault/
  contracts/jury/
  contracts/quest_escrow/
  contracts/prediction_battle/
  contracts/community_treasury/
  contracts/clip_board/
  contracts/mock_yield_vault/
  contracts/mock_lst_leg/       # gabungan LstStrategy+MokoSwap+MockLST+MockMON (mock)
  contracts/pool_vault/         # pengganti CommunityPoolVault
  contracts/mock_reflector/     # oracle palsu untuk test dan localnet
  tests/integration/            # crate test lintas kontrak
  scripts/deploy.sh  scripts/seed.sh  scripts/extend-ttl.sh
  deployments/testnet.json
indexer-stellar/
  src/shim/envio.ts  src/store/pg.ts  src/store/ddl.ts  src/hasura.ts
  src/rpc/poller.ts  src/rpc/decode.ts  src/snapshot.ts  src/main.ts
  src/handlers/*.ts  src/lib/*.ts   # disalin dari indexer/src lalu disesuaikan
  schema.graphql  test/*.test.ts  Dockerfile
web/ (diubah)
  src/lib/chain/{config,calls,reads,errors,explorer,spec}.ts
  src/lib/wallet/use-smart-account.ts
  src/lib/server/{relay-policy,relay-proxy,runtime,profiles}.ts
  src/app/api/relay/route.ts
docker-compose.yml  .env.example  README.md
```

---

## Fase A: Kontrak Soroban

### Task 1: Workspace, `common`, `mock_usdc`, `practice_faucet`

**Files:**
- Create: `contracts-stellar/Cargo.toml`, `contracts-stellar/rust-toolchain.toml`, `contracts-stellar/contracts/common/src/{lib,types,clients,auth,ttl,roles,math}.rs`, `contracts-stellar/contracts/mock_usdc/src/{lib,test}.rs`, `contracts-stellar/contracts/practice_faucet/src/{lib,test}.rs`

**Interfaces:**
- Produces (`common`):
  - `types`: `enum Verdict { None=0, Yes=1, No=2, Invalid=3 }`, `enum XpKind { Back=0, Predict=1, Jury=2, Clip=3, Tip=4, Governance=5 }`, `enum Role { Knight=0, Seer=1, Judge=2, Bard=3 }`, `struct Split { creator_bps: u32, treasury_bps: u32, community_bps: u32 }`, `const BPS: u32 = 10_000`. Semuanya `#[contracttype]`.
  - `ttl`: `bump_instance(e: &Env)`, `bump_persistent<K: IntoVal<Env, Val>>(e: &Env, key: &K)`.
  - `roles`: `set_admin(e, admin)`, `admin(e) -> Address`, `grant(e, admin: &Address, role: Symbol, who: &Address)`, `revoke(...)`, `has(e, role: Symbol, who: &Address) -> bool`, `require_role(e, role: Symbol, who: &Address)` (memanggil `who.require_auth()` lalu panic `NotAuthorized` kalau tidak punya role).
  - `auth`: `authorize_transfer(e: &Env, token: &Address, to: &Address, amount: i128)` (from = kontrak saat ini).
  - `math`: `isqrt_u64(x: u64) -> u64`, `mul_div_floor(a: i128, b: i128, d: i128) -> i128` (checked, panic `Overflow`).
  - `clients`: trait `#[contractclient]` untuk setiap kontrak, diisi oleh task yang memiliki kontrak tersebut (`RegistryClient`, `CharacterClient`, `VaultClient`, `JuryClient`, `ClientCallbackClient` (callback jury ke quest/battle), `TreasuryClient`, `Vault4626Client`, `LstLegClient`, `ReflectorClient`). Reflector: `lastprice(asset: OracleAsset) -> Option<PriceData>`, `decimals() -> u32`, dengan `enum OracleAsset { Stellar(Address), Other(Symbol) }` dan `struct PriceData { price: i128, timestamp: u64 }`.
- Produces (`mock_usdc`): `__constructor(admin)`, SEP-41 lengkap (`balance`, `transfer`, `transfer_from`, `approve`, `allowance`, `decimals` → 6, `name`, `symbol`, `burn`, `burn_from`), `mint(minter: Address, to: Address, amount: i128)`, `set_minter(admin, minter, allowed: bool)`. Implementasikan `soroban_sdk::token::TokenInterface`.
- Produces (`practice_faucet`): `__constructor(token: Address)`, `claim(to: Address) -> i128` (100_000_000, cooldown 3600 detik, error `Cooldown`), view `next_claim_at(to) -> u64` (karena error Soroban tidak bisa membawa data), event `Claimed { #[topic] to, amount }`.

- [ ] **Step 1:** Buat workspace (`cargo new --lib` per crate, `crate-type = ["cdylib", "rlib"]` untuk kontrak, `rlib` untuk common) dan pastikan `stellar contract build` menghasilkan wasm kosong yang valid.
- [ ] **Step 2: Test yang gagal**: `mock_usdc::test::{mint_by_minter_only, transfer_moves_balance, decimals_is_6, transfer_rejects_non_positive}`, `practice_faucet::test::{claim_mints_100, second_claim_within_hour_fails, claim_after_hour_ok}`, `common::ttl` test `persistent_entry_survives_after_bump` (set entry, `bump_persistent`, majukan `ledger().sequence` sebanyak 500_000, entry masih bisa dibaca).
- [ ] **Step 3:** Jalankan `cargo test -p mock_usdc -p practice_faucet -p common`. Harus FAIL.
- [ ] **Step 4:** Implementasi.
- [ ] **Step 5:** Jalankan lagi. Harus PASS, dan `stellar contract build` sukses.
- [ ] **Step 6:** Commit `feat(stellar): workspace, common lib, mock USDC and practice faucet`.

### Task 2: `creator_registry`

**Files:** Create `contracts-stellar/contracts/creator_registry/src/{lib,test}.rs`; Modify `common/src/clients.rs` (RegistryClient)

**Interfaces:**
- Produces: `register(owner: Address, handle: String, split: Split) -> u64`, `queue_split(owner, creator_id, split)`, `apply_split(creator_id)`, `set_moderator(owner, creator_id, moderator, enabled: bool)`, view `owner_of(creator_id) -> Address` (panic `UnknownCreator`), `split_of(creator_id) -> Split`, `handle_of(creator_id) -> String`, `pending_split_of(creator_id) -> (Split, u64)`, `id_of_handle(handle: String) -> u64`, `id_of_owner(owner) -> u64`, `is_operator(creator_id, account) -> bool`, `is_moderator(creator_id, account) -> bool`, `creator_count() -> u64`.
- Keunikan handle: key = `sha256` dari byte handle **apa adanya** (sama dengan keccak di EVM, case-sensitive).
- Event: `CreatorRegistered`, `SplitChangeQueued { …, effective_at }`, `SplitChanged`, `ModeratorSet`.

- [ ] **Step 1: Test yang gagal**: `register_assigns_sequential_ids`, `handle_len_1_or_33_rejected`, `duplicate_handle_rejected`, `owner_can_register_once`, `split_must_sum_10000`, `community_plus_treasury_below_200_rejected`, `queue_then_apply_before_delay_fails`, `apply_after_86400_updates_split`, `non_owner_cannot_queue`, `moderator_is_operator`.
- [ ] **Step 2:** `cargo test -p creator_registry`. Harus FAIL.
- [ ] **Step 3:** Implementasi.
- [ ] **Step 4:** Harus PASS.
- [ ] **Step 5:** Commit `feat(stellar): creator registry`.

### Task 3: `character`

**Files:** Create `contracts-stellar/contracts/character/src/{lib,test}.rs`; Modify `common/src/clients.rs` (CharacterClient)

**Interfaces:**
- Produces: `__constructor(admin)`, `mint(player: Address, role: Role, name: String) -> u64` (nama 1–24 byte), `grant_xp(caller: Address, player: Address, amount: u64, kind: XpKind) -> u64` (role `XP_GRANTER`; tidak melakukan apa-apa dan mengembalikan 0 kalau player belum punya karakter atau amount 0; bonus spesialisasi ×15000/10000), `slash_xp(caller, player, amount, kind)`, `grant_role(admin, role: Symbol, who)`, view `profile_of(player) -> Profile { role, name, xp }`, `xp_of`, `role_of`, `has_character`, `level_of`, `level_for_xp(xp) -> u64` (= isqrt(xp/100)+1), `voting_weight(player) -> u64` (= isqrt(xp)), `character_of(player) -> u64`.
- Soulbound: tidak ada fungsi transfer sama sekali, karakter cukup disimpan sebagai profil per alamat. Tidak perlu SEP NFT.
- Event: `CharacterMinted { #[topic] player, #[topic] token_id, role: u32, name }`, `XPChanged { #[topic] player, #[topic] token_id, new_xp: u64, delta: i64, kind: u32 }`.

- [ ] **Step 1: Test yang gagal**: `mint_once_per_address`, `name_empty_or_25_bytes_rejected`, `grant_without_role_fails`, `specialty_bonus_knight_back_150`, `grant_to_player_without_character_returns_0`, `slash_never_below_zero`, `level_for_xp_table` (0→1, 99→1, 100→2, 400→3, 900→4), `voting_weight_is_isqrt`.
- [ ] **Step 2:** Harus FAIL. **Step 3:** Implementasi. **Step 4:** Harus PASS.
- [ ] **Step 5:** Commit `feat(stellar): soulbound character with XP`.

### Task 4a: `split_vault` untuk USDC (deposit, split, payout)

**Files:** Create `contracts-stellar/contracts/split_vault/src/{lib,storage,usdc,test,prop}.rs`; Modify `common/src/clients.rs` (VaultClient)

**Interfaces:**
- Consumes: `RegistryClient::{split_of, owner_of}`, `CharacterClient::grant_xp`.
- Produces: `__constructor(admin, usdc, xlm, registry, character, oracle: Address, oracle_asset: OracleAsset)`, `deposit(from: Address, creator_id: u64, amount: i128, memo: String)` (menarik USDC dari `from`; pemanggil kontrak memakai `authorize_transfer` lebih dulu; XP = amount×10/1_000_000 ke `from`), `fund_treasury(from, creator_id, amount, reason: String)`, `withdraw_creator(owner, creator_id, asset: Address, to) -> i128`, `spend_treasury(caller, creator_id, asset, to, amount)` (role `TSPEND`), `spend_community(caller, creator_id, to, amount) -> i128` (role `CSPEND`, USDC saja, bayar sebanyak saldo yang ada), `grant_role(admin, role, who)`, view `buckets(creator_id, asset) -> Buckets { creator: i128, treasury: i128, community: i128 }`, `min_usd() -> i128`, `max_usd() -> i128`.
- Pembagian: `treasury = floor(amount×t/BPS)`, `community = floor(amount×c/BPS)`, `creator = amount − treasury − community` (sisa pembulatan ke creator).
- Event: `Deposited { #[topic] creator_id, #[topic] from, asset: Address, amount, usd_value: i128, creator_cut, treasury_cut, community_cut, memo }` (untuk USDC, `usd_value = amount`), `TreasuryFunded`, `CreatorWithdrawn { …, asset }`, `TreasurySpent { …, asset }`, `CommunitySpent`.

- [ ] **Step 1: Test yang gagal**: `deposit_splits_98_1_1`, `deposit_zero_rejected`, `deposit_unknown_creator_panics`, `deposit_grants_10xp_per_usd`, `withdraw_only_owner_and_zeroes_balance`, `spend_treasury_requires_role`, `spend_community_caps_at_balance`, plus proptest `prop_split_conserves_amount` (amount 1..=10^15, split valid acak: jumlah ketiga ember == amount, treasury == floor, semuanya >= 0).
- [ ] **Step 2:** Harus FAIL. **Step 3:** Implementasi. **Step 4:** Harus PASS.
- [ ] **Step 5:** Commit `feat(stellar): split vault USDC flows`.

### Task 4b: Tip XLM dengan Reflector

**Files:** Create `contracts-stellar/contracts/split_vault/src/xlm.rs`, `contracts-stellar/contracts/mock_reflector/src/lib.rs`; Modify `split_vault/src/{lib,test,prop}.rs`

**Interfaces:**
- Consumes: `ReflectorClient::{lastprice, decimals}`.
- Produces: `tip_xlm(from, creator_id, amount: i128 /* stroop, 7 desimal */, memo)` dan view `quote_xlm(amount) -> i128` (USD, 6 desimal). `usd = mul_div_floor(amount, price, 10^(decimals+1))`. Error `PriceUnavailable` (None), `PriceStale` (`now − timestamp > 900` atau timestamp di masa depan), `BadPrice` (`price <= 0`), `TipTooSmall`, `TipTooLarge`. XLM dibagi ke ember per aset `xlm`; XP dihitung dari `usd`. Event `Deposited` dengan `asset = xlm`, `usd_value = usd`.
- `mock_reflector`: `set_price(price: i128, timestamp: u64)`, `set_decimals(d: u32)`, `lastprice(asset) -> Option<PriceData>`, `decimals()`.

- [ ] **Step 1: Test yang gagal**: `xlm_tip_priced_and_split` (harga 0,12 USD dengan 14 desimal, 100 XLM → usd 12_000_000), `stale_price_rejected`, `future_timestamp_rejected`, `missing_price_rejected`, `negative_price_rejected`, `below_1_usd_rejected`, `above_100_usd_rejected`, `xlm_buckets_separate_from_usdc`, `withdraw_creator_xlm`, proptest `prop_quote_monotonic_no_overflow` (amount <= 10^15, price <= 10^18, decimals 7..=18: quote tidak panic dan monoton terhadap amount).
- [ ] **Step 2:** Harus FAIL. **Step 3:** Implementasi. **Step 4:** Harus PASS.
- [ ] **Step 5:** Commit `feat(stellar): XLM tips priced by Reflector`.

### Task 4c: Strategi treasury, `mock_yield_vault`, `mock_lst_leg`, `pool_vault`

**Files:** Create `contracts-stellar/contracts/{mock_yield_vault,mock_lst_leg,pool_vault}/src/{lib,test}.rs`, `split_vault/src/strategy.rs`; Modify `split_vault/src/{lib,test,prop}.rs`, `common/src/clients.rs` (Vault4626Client, LstLegClient)

**Interfaces:**
- `Vault4626` (diimplementasikan `mock_yield_vault` dan `pool_vault`): `asset() -> Address`, `deposit(from, assets: i128) -> i128` (shares), `redeem(owner, shares, to) -> i128`, `withdraw(owner, assets, to) -> i128` (shares terbakar), `preview_redeem(shares) -> i128`, `preview_withdraw(assets) -> i128` (dibulatkan ke atas), `preview_deposit(assets) -> i128`, `balance(owner) -> i128`, `total_assets() -> i128`, `total_supply() -> i128`. Offset desimal 3 (shares = assets×1000 saat vault kosong), sama dengan versi EVM.
- `mock_yield_vault`: `__constructor(admin, usdc, apr_bps)`, `accrue() -> i128` (mint mUSDC; vault ini harus jadi minter), `set_apr(admin, bps)` (maks 1_000_000), view `apr_bps()`, `pending_yield()`.
- `mock_lst_leg` (mock, pengganti LstStrategy+MokoSwap+MockLST): `__constructor(admin, usdc, apr_bps, instant_fee_bps)`, `bind(admin, pool)`, `deposit(pool, usd_in)`, `withdraw(pool, usd_out, to)` (potong `instant_fee_bps` saat keluar), view `total_value()`, `preview_value_added(usd_in)`, `apr_bps()`, `instant_fee_bps()` (maks 100), `unbonding_period()` (selalu 0).
- `pool_vault`: `__constructor(admin, usdc, stable: Address, lst_leg: Address, depositor: Address, lst_bps: u32)`, Vault4626 (`deposit` hanya untuk `depositor`), `set_mix(curator, bps)` (maks 5000), `rebalance_mix() -> bool`, `emergency_exit(admin)`, `resume(admin)`, view `idle_assets()`, `stable_value()`, `lst_value()`, `lst_bps()`, `parked()`, `has_role(role, who)`. Event `MixSet`, `LegsRebalanced`, `Parked`.
- `split_vault`: `set_strategy(admin, strategy: Option<Address>)` (error `StrategyInUse`, `WrongAsset`), `set_treasury_target(caller, creator_id, bps)` (role `TSPEND`, maks 5000, error `NoStrategy`), `rebalance(creator_id) -> bool` (min move 100 bps, target 0 berarti keluar penuh), `exit_strategy(admin, creator_id)`, view `invested_value(creator_id)`, `treasury_total(creator_id, asset)`, `treasury_target_bps(creator_id)`, `strategy() -> Option<Address>`. `spend_treasury` USDC menarik kekurangan dari strategi lebih dulu (sama dengan EVM). Pergerakan diukur dari selisih saldo nyata. Event `StrategySet`, `TreasuryTargetSet`, `TreasuryInvested`, `TreasuryDivested`.

- [ ] **Step 1: Test yang gagal**: `yield_vault_accrues_apr_over_year`, `lst_leg_withdraw_charges_fee`, `pool_deposit_only_depositor`, `pool_mix_above_5000_rejected`, `pool_rebalance_moves_to_target`, `pool_emergency_exit_parks_and_frees_all`, `vault_rebalance_invests_to_target`, `vault_small_drift_skipped`, `vault_target_zero_exits_fully`, `spend_treasury_pulls_shortfall_from_strategy`, `set_strategy_blocked_while_invested`; proptest `prop_pool_round_trip_no_profit` (deposit lalu redeem semua tanpa APR mengembalikan <= deposit dan >= deposit − 2) dan `prop_rebalance_conserves_total` (APR 0: `treasury_total` setelah rebalance >= sebelum − 2).
- [ ] **Step 2:** Harus FAIL. **Step 3:** Implementasi. **Step 4:** Harus PASS.
- [ ] **Step 5:** Commit `feat(stellar): treasury strategy and mock community pool`.

### Task 5: `common::resolver` dan `jury`

**Files:** Create `contracts-stellar/contracts/common/src/resolver.rs`, `contracts-stellar/contracts/jury/src/{lib,test}.rs`; Modify `common/src/clients.rs`

**Interfaces:**
- `resolver` (helper storage yang dipakai quest dan battle): `enum Stage { Open, Proposed, Disputed, Resolved }`, `struct Resolution { stage, proposed: Verdict, verdict: Verdict, proposed_at: u64, proposer: Address, case_id: u64, proof_uri: String }`, `get(e, market_id) -> Option<Resolution>`, `stage(e, market_id) -> Stage`, `propose(e, market_id, proposer, verdict, proof_uri, window: u64)` (emit `OutcomeProposed { #[topic] market_id, verdict: u32, #[topic] proposer, proof_uri, challenge_deadline }`), `begin_dispute(e, market_id, window) ` (cek stage dan jendela waktu), `set_case(e, market_id, disputer, case_id)` (emit `OutcomeDisputed`), `finalize_check(e, market_id, window) -> Verdict`, `resolve(e, market_id, verdict)` (emit `MarketResolved`).
- `jury`, **pemilihan juri dua langkah (wajib, karena ada larangan re-entry):**
  - `open_case(client: Address, market_id: u64, creator_id: u64) -> (u64, Vec<Address>)`: role `CLIENT`, mengambil sampai `jurors_per_case × 3` kandidat yang eligible (Judge, level >= min_level) mulai dari indeks `env.prng()`, memindai paling banyak 64 entri pool, lalu menyimpan kandidat. Tidak ada event.
  - `seat(client, case_id, jurors: Vec<Address>)`: hanya client pemilik kasus, setiap juri harus ada di kandidat, tanpa duplikat, `len <= jurors_per_case`. Set `opened_at`, emit `CaseOpened { #[topic] case_id, #[topic] client, #[topic] market_id, creator_id, jurors, deadline }`.
  - `enlist(juror)`, `leave(juror)`, `vote(juror, case_id, verdict: Verdict)`, `resolve(case_id)` (siapa pun; setelah vote window habis atau semua juri sudah vote; reward dan slash sama dengan EVM; terakhir memanggil `ClientCallbackClient::on_jury_verdict(market_id, verdict)`), `set_params(admin, min_level, jurors_per_case, vote_window, juror_fee)`, `grant_role`, view `is_eligible`, `is_enlisted`, `pool_size`, `get_case(case_id) -> Case`, `vote_of(case_id, juror) -> Verdict`.
  - Callback client: trait `ClientCallback { fn is_participant(market_id, account) -> bool; fn on_jury_verdict(market_id, verdict) }`. Pemanggilnya dicek dengan `jury.require_auth()`.

- [ ] **Step 1: Test yang gagal** (dengan kontrak client palsu di `test.rs`): `enlist_requires_judge_level`, `open_case_requires_client_role`, `seat_rejects_non_candidate`, `seat_rejects_duplicates_and_overflow`, `vote_twice_rejected`, `resolve_before_window_and_not_all_voted_fails`, `majority_rewarded_minority_slashed_absent_slashed`, `tie_is_invalid_no_rewards`, `resolve_calls_back_client_with_verdict`, `open_case_scans_at_most_64`.
- [ ] **Step 2:** Harus FAIL. **Step 3:** Implementasi. **Step 4:** Harus PASS.
- [ ] **Step 5:** Commit `feat(stellar): optimistic resolver and two-step jury`.

### Task 6: `quest_escrow`

**Files:** Create `contracts-stellar/contracts/quest_escrow/src/{lib,test,prop}.rs`

**Interfaces:**
- Consumes: `resolver`, `JuryClient::{open_case, seat, get_case}`, `VaultClient::{deposit, fund_treasury}`, `RegistryClient::is_operator`, `CharacterClient::grant_xp`, `authorize_transfer`.
- Produces: `__constructor(token, registry, character, vault, jury, challenge_window: u64)`, `create_quest(caller, creator_id, title, goal_deadline) -> u64`, `back(backer, quest_id, amount)`, `propose_outcome(caller, quest_id, success: bool, proof_uri)` (non-operator hanya boleh mengusulkan gagal, setelah `goal_deadline + 3600`), `dispute(disputer, quest_id)` (participant; panggil `open_case`, saring kandidat dengan `!is_participant` secara lokal, ambil sebanyak `jurors_per_case`, lalu `seat`), `finalize(quest_id)`, `on_jury_verdict(market_id, verdict)`, `claim(backer, quest_id) -> i128`, `is_participant(market_id, account) -> bool`, view `get_quest(quest_id) -> Quest`, `resolution_of(quest_id) -> Resolution`, `backed_of(quest_id, account) -> i128`.
- Penyelesaian: Yes → `authorize_transfer` lalu `vault.deposit(self, …, "Quest complete: <title>")`. No → 10% via `fund_treasury(self, …, "Quest failed")`, `refundable = pool − cut`. Invalid → `refundable = pool`. Event `QuestCreated`, `QuestBacked`, `QuestSettled`, `QuestClaimed` dan event resolver.

- [ ] **Step 1: Test yang gagal**: `only_operator_creates`, `back_after_deadline_rejected`, `back_counts_unique_backers`, `success_pool_goes_through_vault_split`, `fail_refunds_90_percent_pro_rata`, `invalid_refunds_all`, `stranger_can_propose_fail_after_grace_only`, `claim_twice_rejected`, `success_claim_grants_25xp_no_refund`. Di `tests/integration`: `dispute_seats_non_participants_and_jury_settles_quest` (kontrak asli; user diotorisasi dengan `MockAuth` eksplisit, **bukan** `mock_all_auths`, supaya `authorize_transfer` benar-benar teruji).
- [ ] **Step 2: Proptest** `prop_refunds_never_exceed_refundable`: 1..20 backer dengan jumlah acak, verdict No/Invalid. Jumlah semua klaim <= refundable dan `refundable − sum < jumlah backer`.
- [ ] **Step 3:** Harus FAIL. **Step 4:** Implementasi. **Step 5:** Harus PASS (`cargo test -p quest_escrow -p integration`).
- [ ] **Step 6:** Commit `feat(stellar): quest escrow`.

### Task 7: `prediction_battle`

**Files:** Create `contracts-stellar/contracts/prediction_battle/src/{lib,test,prop}.rs`

**Interfaces:**
- Produces: `__constructor(token, registry, character, vault, jury, challenge_window)`, `create_battle(caller, creator_id, question, side_a, side_b, close_time, points_mode) -> u64`, `join(player, battle_id, side: u32, amount: i128)` (amount harus 0 di mode poin), `propose_outcome(caller, battle_id, side_a_won: bool, proof_uri)`, `dispute`, `finalize`, `on_jury_verdict`, `claim(player, battle_id) -> (i128, u64)`, `is_participant`, view `get_battle(battle_id) -> Battle`, `position_of(battle_id, player) -> Position`, `resolution_of`. Alur dispute sama dengan Task 6. Event `BattleCreated`, `BattleJoined { …, pool_a, pool_b }`, `BattleSettled`, `BattleClaimed`.

- [ ] **Step 1: Test yang gagal**: `operator_cannot_join`, `side_locked_after_first_join`, `points_mode_rejects_stake`, `winner_gets_stake_plus_share`, `one_sided_pool_refunds_all`, `invalid_refunds_all`, `loser_claim_rejected`, `two_percent_of_losing_pool_to_treasury`, `points_mode_win_grants_xp_only`.
- [ ] **Step 2: Proptest** `prop_payouts_bounded`: 1..20 pemain acak di dua sisi. Total payout <= total pool − bagian treasury, dan setiap pemenang menerima >= stake-nya.
- [ ] **Step 3–5:** FAIL, implementasi, PASS. **Step 6:** Commit `feat(stellar): prediction battles`.

### Task 8: `community_treasury`

**Files:** Create `contracts-stellar/contracts/community_treasury/src/{lib,test}.rs`

**Interfaces:**
- Produces: `__constructor(registry, character, vault, voting_period: u64, quorum: u64)`, `propose(proposer, creator_id, asset: Address, recipient: Address, amount, description) -> u64`, `propose_allocation(proposer, creator_id, bps: u32, description) -> u64`, `vote(voter, id, support: bool)`, `execute(id)` (Allocate: `set_treasury_target` lalu `rebalance` dengan `try_rebalance` yang error-nya diabaikan), `veto(owner, id)`, view `get_proposal(id) -> Proposal { creator_id, proposer, asset, recipient: Option<Address>, amount, description, ends_at, for_weight, against_weight, status, kind }`, `has_voted(id, voter)`.
- Event `ProposalCreated { …, asset }`, `ProposalVoted`, `ProposalFinalized`.

- [ ] **Step 1: Test yang gagal**: `propose_requires_character`, `vote_weight_is_sqrt_xp`, `double_vote_rejected`, `execute_before_end_rejected`, `passes_needs_majority_and_quorum`, `spend_pays_recipient_in_asset`, `spend_more_than_treasury_defeated`, `allocation_sets_target_and_rebalances`, `veto_only_owner_while_active`.
- [ ] **Step 2–4:** FAIL, implementasi, PASS. **Step 5:** Commit `feat(stellar): community treasury governance`.

### Task 9: `clip_board`

**Files:** Create `contracts-stellar/contracts/clip_board/src/{lib,test}.rs`

**Interfaces:**
- Produces: `__constructor(token, registry, character, vault, treasury)`, `create_bounty(caller, creator_id, title, reward, submit_end, vote_end) -> u64`, `fund_from_proposal(caller, bounty_id, proposal_id)` (proposal harus Spend, Executed, `recipient == self`, `asset == token`), `return_proposal_funds(caller, proposal_id)`, `submit_clip(author, bounty_id, url) -> u64`, `vote(voter, clip_id)`, `hide(caller, clip_id, hidden)`, `finalize(bounty_id)`, view `get_bounty`, `get_clip`, `clips_of(bounty_id) -> Vec<u64>`, `has_submitted`, `voted_clip`. Konstanta disalin dari ClipBoard.sol (maks 50 klip, judul 80 byte, URL 256 byte dan harus diawali `https://`).
- Event sesuai ClipBoard.sol.

- [ ] **Step 1: Test yang gagal**: `only_bard_submits`, `non_https_rejected`, `51st_clip_rejected`, `own_clip_vote_rejected`, `vote_outside_window_rejected`, `hidden_clip_cannot_win`, `winner_gets_escrow_plus_community`, `no_winner_refunds_funder_and_treasury`, `proposal_reuse_rejected`.
- [ ] **Step 2–4:** FAIL, implementasi, PASS. **Step 5:** Commit `feat(stellar): clip bounties`.

### Task 10: Integration test end-to-end

**Files:** Create `contracts-stellar/tests/integration/src/{lib,setup,e2e}.rs`

**Interfaces:**
- Produces: `setup::deploy_all(e: &Env) -> Deployed` (semua kontrak terpasang dengan role seperti di Task 11) yang dipakai ulang oleh `deploy.sh` sebagai referensi urutan wiring.

- [ ] **Step 1: Test**: `e2e_tip_quest_battle_jury_treasury_clip`: register creator, mint karakter, faucet, tip USDC, tip XLM (mock_reflector), quest sukses, battle dengan dispute sampai jury, proposal Spend ke clip_board, bounty dimenangkan, allocate 30% ke pool. Setiap langkah mengecek saldo dan event. Pakai `MockAuth` eksplisit untuk user.
- [ ] **Step 2:** `cargo test --workspace`. Semua harus PASS.
- [ ] **Step 3:** Commit `test(stellar): end-to-end integration`.

### Task 11: Deploy ke testnet

**Files:** Create `contracts-stellar/scripts/{deploy.sh,seed.sh,extend-ttl.sh}`, `contracts-stellar/deployments/testnet.json`, `contracts-stellar/README.md`

**Interfaces:**
- Produces: `deployments/testnet.json` = `{ "network": "testnet", "startLedger": <u32>, "contracts": { "CreatorRegistry", "Character", "SplitVault", "Jury", "QuestEscrow", "PredictionBattle", "CommunityTreasury", "ClipBoard", "MockUSDC", "PracticeFaucet", "MockYieldVault", "MockLstLeg", "PoolVault", "XLM": "C…", "Reflector": "C…" }, "reflectorAsset": {"Other":"XLM"} | {"Stellar":"C…"} }`. Kunci-kunci ini dipakai indexer dan web.

- [ ] **Step 1:** Verifikasi Reflector testnet: cari contract ID feed yang memuat XLM/USD (dokumentasi Reflector atau stellar.expert), lalu jalankan `stellar contract invoke --id <ID> --network testnet -- decimals` dan `-- lastprice --asset '{"Other":"XLM"}'` (kalau kosong, coba `{"Stellar":"<XLM SAC>"}`). Harga harus ada dan timestamp-nya kurang dari 15 menit. Catat ID dan bentuk asetnya.
- [ ] **Step 2:** `deploy.sh testnet`: `stellar keys generate jago-deployer --network testnet --fund` (kalau belum ada), `stellar contract build`, deploy berurutan sesuai `setup::deploy_all` dengan argumen constructor, beri role (XP_GRANTER ke vault/quest/battle/jury/treasury/clips, CLIENT ke quest/battle, TSPEND ke treasury, CSPEND ke jury, minter mUSDC ke faucet/yield vault/lst leg, `set_strategy(pool_vault)`), tulis `deployments/testnet.json` termasuk `startLedger` (ledger terbaru sebelum deploy pertama).
- [ ] **Step 3:** `extend-ttl.sh`: `stellar contract extend --durability persistent --ledgers-to-extend 3110400` (sekitar 180 hari) untuk setiap instance dan wasm. Panggil di akhir `deploy.sh`.
- [ ] **Step 4:** `seed.sh`: dua creator demo, quest, battle, bounty, dan beberapa tip dari akun yang didanai friendbot, semuanya lewat `stellar contract invoke`.
- [ ] **Step 5:** Jalankan deploy dan seed. Verifikasi: `stellar contract invoke --id <SplitVault> -- buckets --creator_id 1 --asset <MockUSDC>` mengembalikan saldo bukan nol, dan event terlihat di stellar.expert.
- [ ] **Step 6:** Commit `chore(stellar): deploy to testnet` (berisi `testnet.json` dan tabel contract ID di `contracts-stellar/README.md`).

---

## Fase B: Indexer

### Task 12: Shim Envio, store Postgres, DDL, Hasura

**Files:** Create `indexer-stellar/{package.json,tsconfig.json,vitest.config.ts}`, `indexer-stellar/src/shim/envio.ts`, `indexer-stellar/src/store/{pg,ddl}.ts`, `indexer-stellar/src/hasura.ts`, `indexer-stellar/test/{ddl,store}.test.ts`; Copy `indexer/schema.graphql` → `indexer-stellar/schema.graphql`

**Interfaces:**
- Produces:
  - `shim/envio.ts`: `export const indexer = { onEvent(spec: { contract: string; event: string; fields?: unknown }, handler: Handler): void }`, `registry(): Map<string, Handler>` (key `Contract.Event`). Objek `context` per event menyediakan `context.<Entity>.get(id)`, `getOrThrow(id)`, `set(entity)`, `deleteUnsafe(id)` untuk setiap entity di schema, plus `context.log`. Bentuk `event`: `{ params, chainId: 0, srcAddress, logIndex, block: { number, timestamp, hash }, transaction: { hash } }`, cocokkan dengan `FIELDS`/`EventMeta` di `indexer/src/lib/domain.ts`.
  - Alias modul: `"envio"` → `src/shim/envio.ts` (tsconfig `paths` dan alias vitest).
  - `store/ddl.ts`: `ddlFromSchema(sdl: string): string[]`. Pemetaan tipe: `ID!` → `text primary key`, `String` → `text`, `Int` → `integer`, `BigInt` → `numeric`, `Boolean` → `boolean`, `[String!]!` → `jsonb`, relasi `foo: Entity` → kolom `foo_id text`, `@derivedFrom` dilewati, `@index` → `create index`. Nama tabel dan kolom sama persis dengan nama di GraphQL (diberi tanda kutip), sesuai cara Envio.
  - `store/pg.ts`: `class PgStore { begin(): Promise<Tx>; }`, dengan `Tx` menyediakan `get(entity, id)`, `set(entity, row)`, `delete(entity, id)`, `commit()`, dan `rollback()`. Ada cache tulis per batch. Tabel `_cursor(id int primary key, ledger int, paging_token text)`.
  - `hasura.ts`: `trackAll(sdl, { url, adminSecret })` men-track semua tabel, relasi objek (`foo_id`), dan relasi array (`@derivedFrom`) lewat metadata API, dengan nama field yang sama seperti Envio.

- [ ] **Step 1: Test yang gagal**: `ddl.test.ts::{creator_table_has_bigint_numeric_columns, relation_becomes_id_column, derived_fields_skipped, indexes_created}`, `store.test.ts::{set_then_get_within_tx, rollback_discards, getOrThrow_missing_throws}` (Postgres dari `docker compose` atau `pg-mem`).
- [ ] **Step 2–4:** FAIL, implementasi, PASS (`bun run test`).
- [ ] **Step 5:** Commit `feat(indexer-stellar): envio-compatible shim and postgres store`.

### Task 13: Poller RPC, decoder, snapshot

**Files:** Create `indexer-stellar/src/rpc/{poller,decode}.ts`, `indexer-stellar/src/snapshot.ts`, `indexer-stellar/src/main.ts`, `indexer-stellar/scripts/sync-deployment.mjs`, `indexer-stellar/test/{decode,poller,snapshot}.test.ts`

**Interfaces:**
- Consumes: `registry()`, `PgStore`, `contracts-stellar/deployments/testnet.json`.
- Produces:
  - `decode.ts`: `decodeEvent(raw: rpc.Api.EventResponse, contracts: Record<string /*C…*/, string /*nama kontrak*/>): { contract: string; event: string; params: Record<string, unknown> } | null`. Topik[0] snake_case → PascalCase. Field data (map) dan field topik digabung, nama snake_case → camelCase. Semua integer → `bigint`, Address → string, enum Verdict/Role/XpKind → `bigint`, Vec → array. Kontrak yang tidak dikenal → `null` (keamanan: tidak ada wildcard).
  - `poller.ts`: `runOnce(opts): Promise<{ processed: number; cursor: string }>`. `getEvents` dengan filter contract ID (maks 5 per filter dan 5 filter per request, jadi dipecah) dan `limit` 1000. Event diproses berurutan sesuai `id`, satu transaksi PG per halaman (cursor ikut di-commit). Mulai dari `startLedger`, atau dari cursor yang tersimpan.
  - Gap: kalau cursor atau `startLedger` lebih kecil dari `getHealth().oldestLedger`, catat warning `INDEXER GAP: ledgers X..Y are outside RPC retention`, tulis `_meta.gap = {from, to}`, lalu lanjut dari `oldestLedger`.
  - `snapshot.ts`: `exportSnapshot(path)` (dump semua tabel entity dan `_cursor` sebagai SQL `COPY` ke `indexer-stellar/snapshot/snapshot.sql.gz`), `loadSnapshotIfEmpty(path)`.
  - `main.ts`: urutannya DDL, Hasura track, load snapshot kalau DB kosong, lalu loop `runOnce` setiap 2 detik.

- [ ] **Step 1: Test yang gagal**: `decode.test.ts::{deposited_fields_camelcased_and_bigint, unknown_contract_ignored, verdict_enum_to_bigint}` (fixture XDR dibuat dengan `nativeToScVal`), `poller.test.ts::{processes_in_id_order, cursor_committed_with_page, handler_error_rolls_back_page, gap_logged_when_cursor_older_than_oldestLedger}` (RPC palsu), `snapshot.test.ts::{load_only_when_empty, export_then_load_roundtrip}`.
- [ ] **Step 2–4:** FAIL, implementasi, PASS.
- [ ] **Step 5:** Commit `feat(indexer-stellar): rpc poller with cursor, gap detection and snapshots`.

### Task 14: Adaptasi handler dan schema

**Files:** Copy `indexer/src/handlers/*.ts` (kecuali `TipReceiver.ts`) dan `indexer/src/lib/*.ts` (kecuali `crosschain.ts`) ke `indexer-stellar/src/`; Copy `indexer/test/*.test.ts` ke `indexer-stellar/test/`; Modify `indexer-stellar/schema.graphql`, `indexer-stellar/src/handlers/{SplitVault,CommunityTreasury,Jury}.ts`, `indexer-stellar/src/lib/tip-memo.ts`; Create `indexer-stellar/src/handlers/PoolVault.ts` (kalau handler pool lama ada di `SplitVault.ts`, ikuti pola yang sama)

**Interfaces:**
- Schema tambahan: `Deposit.asset: String!`, `Deposit.usdValue: BigInt!`, `Creator.creatorBalanceXlm/treasuryBalanceXlm/communityBalanceXlm: BigInt!`, `Proposal.asset: String`. `Deposit.via`/`lzGuid` dibiarkan nullable (selalu null).
- `ZERO_ADDRESS` diganti dengan sentinel Stellar untuk tip anonim: `"GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF"` (akun nol yang valid). Web memakai konstanta yang sama.
- `Deposited`: `totalReceived`, volume protokol, dan XP guild memakai `usdValue`. Ember USDC atau XLM dipilih berdasarkan `asset == contracts.XLM`.
- `CaseOpened` sekarang datang dari `seat` (field sama).

- [ ] **Step 1:** Port test lama. Fixture alamat `0x…` diganti alamat G…/C…, dan test cross-chain dihapus. Tambah `handlers.test.ts::{xlm_tip_updates_xlm_buckets_and_usd_totals, anonymous_tip_actor_is_stellar_zero}`.
- [ ] **Step 2:** `bun run test`. Test baru harus FAIL.
- [ ] **Step 3:** Sesuaikan handler dan `tip-memo.ts`. Cari dan hapus asumsi EVM: `0x`, `checksum`, `getAddress`, `srcEid`, `takeSource`.
- [ ] **Step 4:** `bun run test && bun run typecheck`. Harus PASS.
- [ ] **Step 5:** Jalankan worker terhadap testnet (`docker compose up postgres hasura` lalu `bun run start`), lalu query `{ Creator { id handle totalReceived } }` di Hasura. Data seed dari Task 11 harus muncul.
- [ ] **Step 6:** Commit `feat(indexer-stellar): port handlers to soroban events`.

---

## Fase C: Web

### Task 15: Lapisan chain dengan `@stellar/stellar-sdk`

**Files:** Modify `web/package.json` (hapus `viem`, `permissionless`, `@privy-io/*`; tambah `@stellar/stellar-sdk@17.5.0`), `web/src/lib/chain/{config,calls,reads,errors,explorer}.ts` dan test-testnya; Create `web/src/lib/chain/spec.ts`; Delete `web/src/lib/chain/abis.ts`, `web/src/lib/crosschain/*`; Create `web/scripts/sync-deployment.mjs` (membaca `contracts-stellar/deployments/testnet.json` → `src/lib/chain/deployment.json`)

**Interfaces:**
- `config.ts`: `interface Contracts { registry, character, vault, jury, quests, battles, treasury, clips, usd, xlm, practiceFaucet, yieldVault, lstLeg, pool, reflector: string }` (C-address, string kosong = tidak ter-deploy), `NETWORK_PASSPHRASE`, `RPC_URL`, flag `DEPLOYED`/`CLIPS_LIVE`/`POOL_LIVE`/`FAUCET_LIVE` dengan nama yang sama, `CROSSCHAIN_LIVE = false`, `explorerTx(hash)`, `explorerAddress(addr)` (stellar.expert).
- `calls.ts`: `interface Call { contract: string; method: string; args: xdr.ScVal[] }`. `createCalls(c: Contracts, viewer: string)` mempertahankan **nama builder yang sama** dan tetap mengembalikan `Call[]` berisi tepat satu elemen (tidak ada approve). Argumen pertama = `viewer` (`Address`). Builder baru: `tipXlm(creatorId, stroops, memo)`, `withdrawCreator(creatorId, asset, to)`. `toId` tetap.
- `reads.ts`: `readContract<T>(contract, method, args): Promise<T>` (simulate dengan akun sumber dummy, `scValToNative`). Bentuk `readViewer(address)` dan `isHandleTaken(handle)` tetap. Tambah `quoteXlm(stroops): Promise<bigint>`.
- `errors.ts`: `friendlyError(e: unknown): string` memetakan `Error(Contract, #n)` per kontrak lewat tabel kode di `spec.ts` (urutan `#[contracterror]` setiap kontrak), plus error passkey dibatalkan dan error relayer.

- [ ] **Step 1: Test yang gagal**: port `calls.test.ts`, dengan dekode ScVal pengganti `decodeFunctionData`. Test baru: `tip_is_single_invocation_with_viewer_first`, `tipXlm_targets_vault_tip_xlm`, `joinBattle_points_mode_amount_zero`, `parseContracts_missing_pool_disables_pool`. Lalu `errors.test.ts::maps_split_vault_price_stale`, `explorer.test.ts::stellar_expert_urls`.
- [ ] **Step 2:** `bun run test`. Harus FAIL.
- [ ] **Step 3:** Implementasi. Perbaiki semua import viem (daftar file di bagian riset: `grep -rlE 'from "(viem|permissionless|@privy-io)'`), termasuk `domain/pool.ts`, `profile/*`, `data/indexer.ts`, dan `server/*`. Ganti tipe `Address`/`Hex` dengan `string`, dan formatter dengan util lokal.
- [ ] **Step 4:** `bun run test && bun run typecheck`. Harus PASS, dan `grep -rE 'viem|permissionless|privy' web/src` harus kosong.
- [ ] **Step 5:** Commit `feat(web): stellar chain layer`.

### Task 16: Wallet passkey dan relay

**Files:** Create `web/src/lib/wallet/use-smart-account.ts`, `web/src/lib/server/{relay-policy,relay-proxy}.ts` dan test-testnya, `web/src/app/api/relay/route.ts`; Delete `web/src/lib/aa/*`, `web/src/app/api/aa/route.ts`, `web/src/lib/server/aa-proxy.ts`; Modify `web/src/components/session-chain.tsx`, `web/src/components/app/{auth-dialog,auth-forms,auth-flow}.tsx` (hanya isi form: email/OTP diganti tombol "Create with passkey" dan "Sign in with passkey"), `web/src/lib/server/{profiles,profile-routes}.ts`, `web/.env.example`

**Interfaces:**
- `use-smart-account.ts`: export `useSmartAccount()` yang mengembalikan `{ state: AccountStatus, whenReady }` dengan union status dan `ViewerAccount` yang **sama** dengan `lib/aa/use-smart-account.ts` lama. Bedanya: `address` berupa C-address, `send(calls: Call[])` melempar error kalau `calls.length !== 1` lalu memanggil `kit.signAndSubmit` dan resolve `{ hash, ledger }`, dan `signMessage(message)` mengembalikan JSON assertion WebAuthn (base64url) atas `sha256(message)`. Konfigurasi `SmartAccountKit`: `rpcUrl`, `networkPassphrase`, `accountWasmHash` `c514d35ea67eaea9bfc1fb3327854c0c06111bc1ddebd4fe217c504c1004b9e1`, `webauthnVerifierAddress` (verifikasi dulu di `docs/deployments-stellar-accounts-0.8-2026-10-25.md` milik repo smart-account-kit), `relayerUrl: "/api/relay"`, `indexerUrl` (default testnet dari README smart-account-kit; verifikasi). Method `create(name)` dan `connect()` dipakai form auth.
- `relay-policy.ts`: `checkRelayRequest(funcXdr: string, authXdr: string[], c: Contracts): { ok: true } | { ok: false; reason: string }`. Diizinkan: `InvokeContract` ke salah satu kontrak jagomoko dengan method dari `ALLOWED_METHODS` (builder di `calls.ts`), atau `CreateContract` dengan wasm hash akun smart-account-kit. Ditolak: semua yang lain, termasuk pemanggilan langsung ke `mock_usdc.transfer` atau XLM SAC.
- `relay-proxy.ts`: `relay(body, env): Promise<Response>` = policy, rate limit (pakai `server/ratelimit.ts` yang ada), lalu `ChannelsClient({ baseUrl: CHANNELS_BASE_URL, apiKey: CHANNELS_API_KEY }).submitSorobanTransaction({ func, auth })`. Hasilnya dipetakan ke format yang diharapkan `relayerUrl` smart-account-kit.
- Profil: `verifyProfileSignature(address, message, signature): Promise<boolean>`. Verifikasi WebAuthn dengan `@simplewebauthn/server` memakai public key yang didaftarkan klien saat `create` (disimpan di KV `passkey:<C-address>`, trust-on-first-use). Catat sebagai keterbatasan di README.
- Env baru: `CHANNELS_BASE_URL`, `CHANNELS_API_KEY`, `NEXT_PUBLIC_STELLAR_RPC_URL`. Env Privy/Pimlico/Monad/Sepolia dihapus.

- [ ] **Step 1: Test yang gagal**: `relay-policy.test.ts::{allows_vault_deposit, allows_wallet_deploy_with_known_wasm, rejects_unknown_contract, rejects_token_transfer_direct, rejects_unlisted_method}`, `relay-proxy.test.ts::{403_on_policy_reject, 429_when_rate_limited, forwards_func_and_auth_to_channels}`, `use-smart-account.test.ts::{cancelled_passkey_returns_to_retryable_state, webauthn_unavailable_sets_error, send_rejects_multi_call}`.
- [ ] **Step 2–4:** FAIL, implementasi, PASS.
- [ ] **Step 5: Verifikasi manual** (Chrome, testnet, `CHANNELS_API_KEY` dari `/gen`): buat wallet passkey, klaim faucet, tip $1 USDC. Tip harus muncul di overlay `/overlay/<handle>` dalam beberapa detik (lewat indexer).
- [ ] **Step 6:** Commit `feat(web): passkey smart accounts with sponsored relay`.

### Task 17: Tip XLM di UI, saldo XLM, rapikan sisa EVM

**Files:** Modify `web/src/components/app/tip-panel.tsx`, `web/src/components/studio/studio-overview.tsx`, `web/src/lib/data/{types,mappers,indexer,sample}.ts` dan test-testnya, `web/src/lib/server/tip-routes.ts`, `web/src/app/api/tip-quote/route.ts`; Delete `web/src/components/app/crosschain-tip.tsx`, `web/src/app/api/tip-status/route.ts`, serta pemakaiannya

**Interfaces:**
- Tip panel: `SquishSwitch` yang sudah ada dipakai ulang untuk memilih aset `USDC | XLM`. Untuk XLM, tampilkan "≈ $x.xx" dari `/api/tip-quote?asset=xlm&amount=<stroops>` (memanggil `quoteXlm`), dan tombol nonaktif di luar $1–$100.
- Studio overview: baris "XLM" di bawah saldo creator, dengan tombol withdraw yang memanggil `withdrawCreator(id, c.xlm, owner)`.
- Mapper: `Deposit.usdValue` menjadi angka tampilan. Aktivitas tip XLM ditampilkan sebagai "12.5 XLM (≈ $1.50)".

- [ ] **Step 1: Test yang gagal**: `mappers.test.ts::{xlm_deposit_shows_xlm_and_usd, totals_use_usd_value}`, `tip-routes.test.ts::{quote_xlm_returns_usd, rejects_non_numeric_amount}`.
- [ ] **Step 2–4:** FAIL, implementasi, PASS (`bun run test && bun run typecheck && bun run build`).
- [ ] **Step 5:** Commit `feat(web): XLM tips and balances`.

---

## Fase D: Jalankan dan dokumentasi

### Task 18: Satu perintah, README, snapshot

**Files:** Create `docker-compose.yml`, `.env.example` (root), `indexer-stellar/Dockerfile`, `web/Dockerfile`, `indexer-stellar/snapshot/snapshot.sql.gz`; Modify `README.md`, `web/.env.example`

**Interfaces:**
- `docker compose up --build` menjalankan `postgres:16` (port 5432), `hasura/graphql-engine` (tag v2 pasti yang sudah dirilis lebih dari 2 minggu, port 8080, admin secret `testing` untuk lokal), `indexer` (bergantung pada postgres dan hasura, memuat snapshot), dan `web` (port 3000, `NEXT_PUBLIC_SAMPLE_DATA=false`, `INDEXER_GRAPHQL_URL=http://hasura:8080/v1/graphql`). Tanpa `CHANNELS_API_KEY`, web berjalan read-only (`NEXT_PUBLIC_CHAIN_MODE=false`). Dengan key di `.env`, transaksi aktif.
- README (bahasa Inggris, untuk juri):
  - "What's new since Dec 14": daftar fitur Stellar dan tautan ke `git log --since=2026-12-14 --oneline stellar`.
  - "Still mocked": mock USDC (bukan USDC Circle), `mock_lst_leg` dan `mock_yield_vault` (yield di-mint, bukan yield nyata), keacakan juri dari `env.prng()` (bisa dipengaruhi validator), verifikasi tanda tangan profil memakai trust-on-first-use, snapshot indexer untuk data di luar retensi RPC, serta tip lintas chain yang dihapus.
  - "How to run": `cp .env.example .env && docker compose up --build`, lalu buka http://localhost:3000. Opsional: buat key di https://channels.openzeppelin.com/testnet/gen dan isi `CHANNELS_API_KEY` untuk mengaktifkan transaksi.
  - Contoh env tanpa secret: `CHANNELS_API_KEY=` dibiarkan kosong, sisanya contract ID dan URL publik.
  - Tabel contract ID testnet dari `deployments/testnet.json`. Bagian EVM lama dipindah ke "Original EVM version (before Dec 14)".

- [ ] **Step 1:** Tulis compose dan Dockerfile. Verifikasi dari clone bersih: `git clone <repo> /tmp/x && cd /tmp/x && git switch stellar && cp .env.example .env && docker compose up --build`. Dalam 3 menit, http://localhost:3000 menampilkan guild hasil seed, dan `curl -s localhost:8080/v1/graphql -H 'x-hasura-admin-secret: testing' -d '{"query":"{ Creator { handle } }"}'` mengembalikan handle seed.
- [ ] **Step 2:** `bun run snapshot:export` di `indexer-stellar/`, commit snapshot-nya. Ulangi Step 1 dengan volume kosong dan pastikan data muncul dari snapshot.
- [ ] **Step 3:** Tulis README. Cek tidak ada secret: `git grep -nE '(sk_|rorg_|S[A-Z2-7]{55}|apiKey: ?"[^"]+")' -- . ':!*.lock'` harus kosong.
- [ ] **Step 4:** Verifikasi akhir: `cd contracts-stellar && cargo test --workspace && stellar contract build`, `cd indexer-stellar && bun run test && bun run typecheck`, `cd web && bun run test && bun run typecheck && bun run build`. Semua harus PASS.
- [ ] **Step 5:** Commit `docs: Stellar README, one-command run and indexer snapshot`. Ekspor ulang snapshot pada 29 Des sebelum submit.

---

## Jadwal yang disarankan

| Tanggal (Des) | Task |
|---|---|
| 18–19 | 1, 2, 3 |
| 20–21 | 4a, 4b, 4c |
| 22 | 5, 6 |
| 23 | 7, 8, 9, 10 |
| 24 | 11 (deploy testnet) |
| 25–26 | 12, 13, 14 |
| 27–28 | 15, 16, 17 |
| 29 (sebelum 20:00 UTC) | 18, snapshot terakhir, submit |

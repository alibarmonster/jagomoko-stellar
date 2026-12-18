# Riset port jagomoko ke Stellar (Langkah 1)

Tanggal: 2026-12-18. Deadline hackathon Stellar Hacks: Full Orbit: 30 Des 2026 03:00 WIB (29 Des 20:00 UTC).

## 1. Kontrak EVM di `contracts/src`

Semua uang memakai MockUSD (6 desimal). `Verdict` = None/Yes/No/Invalid. `XPKind` = Back/Predict/Jury/Clip/Tip/Governance.

| Kontrak | Fungsi | State utama | Event | Role / akses |
|---|---|---|---|---|
| `CreatorRegistry` | Daftar guild: handle (2–32 byte, unik) + split bps. Split harus total 10000 dan treasury+community >= 200 bps. Perubahan split di-timelock 1 hari. | `creatorCount`, `_creators{owner, handle, split, pendingSplit, pendingAt}`, `idOfHandle`, `idOfOwner`, `isModerator` | `CreatorRegistered`, `SplitChangeQueued`, `SplitChanged`, `ModeratorSet` | owner creator (queueSplit, setModerator); siapa pun bisa `applySplit` setelah delay. `isOperator` = owner atau moderator. |
| `Character` | NFT soulbound ERC-721, satu per alamat. Role Knight/Seer/Judge/Bard. XP hanya dari aksi game; +50% kalau jenis XP cocok dengan role. Level = sqrt(xp/100)+1. Bobot vote = sqrt(xp). | `nextId`, `_profiles{role, name, xp}`, `characterOf` | `CharacterMinted`, `XPChanged` | `XP_GRANTER` (grantXP/slashXP) dipegang SplitVault, QuestEscrow, PredictionBattle, Jury, CommunityTreasury, ClipBoard. Admin = deployer. |
| `SplitVault` | Semua tip masuk ke sini dan langsung dibagi ke 3 ember: creator / treasury / community. 10 XP per $1. Treasury bisa diinvestasikan maksimal 50% ke satu strategi ERC-4626 lewat `rebalance`. | `creatorBalance`, `treasuryBalance` (liquid), `communityBalance`, `strategy`, `treasuryShares`, `totalTreasuryShares`, `treasuryTargetBps` | `Deposited`, `TreasuryFunded`, `CreatorWithdrawn`, `TreasurySpent`, `CommunitySpent`, `StrategySet`, `TreasuryTargetSet`, `TreasuryInvested`, `TreasuryDivested` | `TREASURY_SPENDER` (CommunityTreasury), `COMMUNITY_SPENDER` (Jury), `DEPOSIT_RELAYER` (TipReceiver), admin (setStrategy, exitStrategy). |
| `OptimisticResolver` (abstract) | Alur propose → jendela challenge → finalize. Peserta bisa dispute dan kasusnya naik ke Jury. | `_resolutions{stage, proposed, verdict, proposedAt, proposer, caseId, proofURI}` | `OutcomeProposed`, `OutcomeDisputed`, `MarketResolved` | hanya Jury yang boleh `onJuryVerdict`. |
| `QuestEscrow` | Tantangan streamer yang didanai viewer. Sukses: pool masuk SplitVault. Gagal: 90% bisa di-refund pro-rata, 10% ke treasury. Invalid: refund 100%. Setelah deadline + 1 jam siapa pun boleh mengusulkan "gagal". | `questCount`, `_quests{creatorId, title, goalDeadline, pool, refundable, backers}`, `backedOf`, `claimed` | `QuestCreated`, `QuestBacked`, `QuestSettled`, `QuestClaimed` + event resolver | operator creator membuat quest dan mengusulkan hasil. Klien Jury (`CLIENT_ROLE`). |
| `PredictionBattle` | Taruhan viewer vs viewer, tanpa bandar. Creator/mod tidak boleh ikut. Mode poin = gratis, cuma XP. 2% dari pool kalah masuk treasury. | `battleCount`, `_battles{creatorId, question, sides, closeTime, pointsMode, pools, players, winnings, refundAll}`, `positionOf` | `BattleCreated`, `BattleJoined`, `BattleSettled`, `BattleClaimed` + event resolver | operator membuat battle dan mengusulkan hasil. Klien Jury. |
| `Jury` | Judge dengan level >= minLevel bisa enlist. Setiap kasus mengambil juri acak (prevrandao) yang tidak ikut bertaruh. Juri mayoritas dapat XP + fee dari ember community, minoritas kena slash XP, yang absen juga. Seri = Invalid. | `minLevel`, `jurorsPerCase`, `voteWindow`, `jurorFee`, `_pool`, `_cases{client, marketId, creatorId, openedAt, resolved, verdict, yes/noVotes, jurors}`, `voteOf` | `JurorEnlisted`, `JurorLeft`, `CaseOpened`, `JuryVoted`, `CaseResolved`, `JurorRewarded`, `ParamsSet` | `CLIENT_ROLE` (QuestEscrow, PredictionBattle) untuk `openCase`. Admin untuk `setParams`. |
| `CommunityTreasury` | Anggota yang punya karakter membuat proposal Spend (bayar ke alamat) atau Allocate (target investasi bps). Vote berbobot sqrt(XP), quorum, creator bisa veto. | `proposalCount`, `_proposals{creatorId, proposer, recipient, amount, description, endsAt, forWeight, againstWeight, status, kind}`, `hasVoted` | `ProposalCreated`, `ProposalVoted`, `ProposalFinalized` | memegang `TREASURY_SPENDER` dan `XP_GRANTER`. |
| `ClipBoard` | Bounty klip. Operator membuat bounty (escrow opsional), bisa didanai dari proposal treasury yang sudah dieksekusi. Hanya Bard yang boleh submit (https, maks 50 klip). Vote berbobot sqrt(XP). Pemenang dapat semua dana; kalau tidak ada pemenang, escrow kembali ke funder dan dana community ke treasury. | `bountyCount`, `clipCount`, `_bounties`, `_clips`, `_clipsOf`, `hasSubmitted`, `votedClip`, `proposalUsed` | `BountyCreated`, `BountyFunded`, `ProposalFundsReturned`, `ClipSubmitted`, `ClipVoted`, `ClipHidden`, `BountyWon`, `BountyRefunded` | `XP_GRANTER`. Operator untuk create/hide. |
| `TipSender` (Sepolia) | Tip ETH/ERC-20 yang dihargai lewat Chainlink, lalu dikirim via LayerZero. | `assets{feed, scale}`, `minUsd`, `maxUsd`, `maxPriceAge` | `TipSent`, `AssetSet`, `LimitsSet`, `Withdrawn` | Ownable, Pausable. **Dibuang.** |
| `TipReceiver` (Monad) | Menerima pesan LayerZero, mint mUSD, lalu `depositFor` atas nama donor. Ada batas per tip dan batas harian. | `maxTipUsd`, `dailyCapUsd`, `day`, `mintedToday` | `CrossChainTip`, `TipBounced`, `LimitsSet` | OApp owner. **Dibuang.** |
| `CommunityPoolVault` | Vault ERC-4626 "jPOOL": dana idle dibagi ke leg stable (MockYieldVault) dan leg LST (maks 50%). Hanya SplitVault yang boleh deposit. | `lstBps`, `parked` | `MixSet`, `LegsRebalanced`, `Parked` | `CURATOR` (setMix), admin (emergencyExit/resume). |
| `LstStrategy` + `MokoSwap` + `MockLST` + `MockMON` | Leg LST: tukar USD ke MON lewat AMM harga tetap, stake ke LST mock (APR, biaya instant redeem). | harga, fee, APR, unbonding | `Staked`, `Unstaked`, `Swapped`, dll | Ownable. Semuanya mock. |
| `MockYieldVault` | ERC-4626 yang membayar APR dengan cara mint MockUSD. | `aprBps`, `lastAccrual` | `AprSet`, `Accrued` | Ownable. |
| `MockUSD` + `PracticeFaucet` | Token tes 6 desimal dengan daftar minter. Faucet $100 dengan cooldown 1 jam. | `minters`, `lastClaim` | `MinterSet`, `Claimed` | owner/minter. |

Catatan penting untuk Soroban:

- **Re-entrancy dilarang oleh host Soroban.** `QuestEscrow.dispute → Jury.openCase → QuestEscrow.isParticipant` adalah re-entry, jadi akan gagal. Pemilihan juri harus dipecah dua langkah (lihat plan, Task 5).
- Tidak ada `approve` + batch. Kontrak memanggil `token.transfer(from, …)`, dan `from.require_auth()` mencakup sub-invocation tersebut. Satu aksi = satu invocation.
- Aliran uang internal (quest/battle/clip ke vault) memakai pola "transfer lalu kredit saldo yang belum tercatat" supaya tidak butuh `authorize_as_current_contract`.

## 2. Envio HyperIndex

**Tidak mendukung Stellar/Soroban.** Halaman supported networks hanya menyebut EVM dan Fuel ("HyperIndex natively supports indexing any EVM blockchain… also supports data indexing on Fuel"). Sumber: https://docs.envio.dev/docs/HyperIndex/supported-networks

Usulan pengganti: **worker TypeScript sendiri** yang membaca `getEvents` dari Stellar RPC dan menulis ke Postgres, dengan Hasura tetap. Worker ini menyediakan shim yang meniru API Envio (`indexer.onEvent`, `context.<Entity>.get/getOrThrow/set/deleteUnsafe`), sehingga handler dan test yang sudah ada bisa dipakai ulang dan nama tabel/kolom di Hasura tetap sama. Akibatnya `web/src/lib/data/indexer.ts` hampir tidak berubah.

Alternatif yang dipertimbangkan: SubQuery (mendukung Stellar, tapi skema dan handler harus ditulis ulang) dan Mercury/Zephyr (hosted, ekosistem Stellar). Keduanya lebih banyak menulis ulang daripada shim.

Batasan: Stellar RPC hanya menyimpan event sekitar 7 hari (default 120960 ledger, cek lewat `getHealth`). Sumber: https://developers.stellar.org/docs/data/apis/rpc/api-reference/methods/getEvents. Kalau juri meng-clone setelah lebih dari 7 hari, event lama sudah hilang dari RPC. Solusinya ada di plan: snapshot database plus deteksi gap.

## 3. Relayer untuk sponsor biaya passkey wallet

| Layanan | Status | Catatan |
|---|---|---|
| Launchtube | **Dihentikan.** Repo di-archive 9 Mar 2026, dan SDF menyatakan layanannya discontinued. | https://github.com/stellar/launchtube |
| **OpenZeppelin Relayer, Stellar Channels plugin** | **Aktif.** Pengganti resmi Launchtube. | Testnet: `https://channels.openzeppelin.com/testnet`. API key self-serve di `https://channels.openzeppelin.com/testnet/gen`. npm `@openzeppelin/relayer-plugin-channels` 0.21.1, `ChannelsClient({ baseUrl, apiKey }).submitSorobanTransaction({ func, auth })`. Relayer jadi source dan membayar fee; wallet cukup menandatangani auth entry. Status: https://status.channels.openzeppelin.com/. Sumber: https://developers.stellar.org/docs/tools/openzeppelin-relayer |
| OpenZeppelin Relayer self-hosted | Aktif (open source) | Bisa dijalankan sendiri kalau layanan managed bermasalah. |

Wallet: **passkey-kit sudah legacy** (repo kalepail di-archive 31 Jul 2026, pindah ke stellar/passkey-kit, menargetkan Protocol 27, belum diaudit). Penggantinya **smart-account-kit** (npm `smart-account-kit` 0.11.1, butuh `@stellar/stellar-sdk` ^17.4), dibangun di atas kontrak smart account OpenZeppelin `stellar-accounts` v0.8.0. Konfigurasinya `relayerUrl` dan `indexerUrl` (Mercury). Di testnet: `accountWasmHash` `c514d35ea67eaea9bfc1fb3327854c0c06111bc1ddebd4fe217c504c1004b9e1`, verifier WebAuthn kemungkinan `CC7EKIHQP3TN4CARQDND6CEOY2UXLWWC2X5GHTD5NLAT7BG5GPZIOM3F` (label disimpulkan dari urutan tabel, wajib diverifikasi). Sumber: https://github.com/stellar/smart-account-kit dan `docs/deployments-stellar-accounts-0.8-2026-10-25.md` di repo itu. **Keputusan: smart-account-kit** (dikonfirmasi user).

## 4. Versi dan dependensi (dicek 2026-12-18)

- Protocol 30 aktif di testnet sejak 3 Nov 2026. Stellar CLI 30.0.1, RPC v30.0.0. Sumber: https://developers.stellar.org/docs/networks/software-versions
- `soroban-sdk` terbaru: **30.1.0** (rilis 2026-12-18).
- OpenZeppelin Stellar Contracts terbaru yang stabil: **0.8.0**, dan semua crate-nya mensyaratkan `soroban-sdk ^28.0.0`. **Tidak kompatibel dengan 30.x.** v0.9.0-rc.1 hanya berupa tag git (pre-release, belum diaudit). Keputusan: soroban-sdk 30.1.0 tanpa crate OZ di kontrak. Access control dan token mock ditulis sendiri (kecil). OZ tetap dipakai lewat smart account di sisi wallet.
- Reflector: antarmuka `lastprice(asset) -> Option<PriceData{price: i128, timestamp: u64}>`, `decimals() -> u32`, `resolution() -> u32` (300 detik), `Asset { Stellar(Address), Other(Symbol) }`. Tidak ada crate; antarmukanya disalin dengan `#[contractclient]`. **Contract ID testnet belum terverifikasi** dan harus dicek dengan CLI saat deploy. Sumber: https://github.com/reflector-network/reflector-contract
- USDC Circle testnet: issuer `GBBD47IF6LWK7P7MDEVSCWR7DPUWV3NY3DTQEVFL4NAT4AQH3ZLLFLA5`, faucet 20 USDC per 2 jam. **Tidak dipakai.** User memilih token tes sendiri (mock USDC yang bisa di-mint), supaya yield dan faucet bisa jalan.
- `proptest` 1.12.0.

## 5. Keputusan user (2026-12-18)

1. Wallet: smart-account-kit + OpenZeppelin Channels.
2. Yield: tetap di-port memakai mock USDC (bisa di-mint untuk yield).
3. Token tes: token sendiri (mock USDC, 6 desimal, faucet).
4. Reflector: viewer bisa tip dengan XLM, dihargai ke USD oleh Reflector.

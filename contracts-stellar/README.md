# jagomoko on Stellar (Soroban)

Soroban port of the jagomoko contracts: creator registry, character (XP), split vault with a pool strategy, jury, quest escrow, prediction battles, community treasury, clip bounties, plus a practice faucet and mock yield/LST legs.

## Build and test

```sh
stellar contract build            # wasm32v1-none, output in target/wasm32v1-none/release/*.wasm
cargo test --workspace            # unit + cross-contract integration tests (tests/integration)
cargo clippy --workspace --all-targets
```

Needs the Stellar CLI (30.x), `jq`, `curl`, and Rust with the `wasm32v1-none` target.

## Deploy to testnet

```sh
scripts/deploy.sh testnet     # build, upload wasm, deploy 13 contracts, wire roles, assert, write deployments/testnet.json, extend TTL
scripts/seed.sh testnet       # demo data (needs deployments/testnet.json)
scripts/extend-ttl.sh testnet # extend every instance, wasm and persistent storage entry to the max TTL (run at least every ~170 days)
```

- `deploy.sh` mirrors `tests/integration/src/setup.rs` (`deploy_all` with `Config::demo()`, including the admin as `XP_GRANTER`). It creates the `jago-deployer` identity in the Stellar CLI keystore (outside the repo, friendbot funded) if it does not exist. Each run deploys a fresh set and overwrites `deployments/testnet.json`.
- After wiring it asserts: mock yield vault, LST leg and faucet are mUSDC minters, `split_vault.strategy()` is the pool vault, and the jury has `CLIENT` for quest_escrow and prediction_battle.
- Entry TTL is extended to 3_110_399 ledgers (the network max entry TTL is 3_110_400; `extend_to` must be below it), about 180 days.

### Entry TTL

- The contracts extend a persistent entry to 518_400 ledgers (about 30 days) whenever they read or write it, and their instance on every call. Data nobody touches, such as the seeded role grants (`XP_GRANTER`, `CLIENT`, `TSPEND`, `CSPEND`, mUSDC minters), creators and their handle/owner indexes, buckets, characters, jury pool slots and cases, and quests, would otherwise be archived about 30 days after its last use.
- `scripts/extend-ttl.sh testnet` extends every contract instance, every uploaded wasm and every persistent storage entry of the deployment to 3_110_399 ledgers (about 180 days). It builds the keys from the storage key enums in `contracts/*/src` (numbered entities probed from id 1 until 50 in a row are missing, per-entity keys from their ids, per-address keys for the deployer, the contracts, the `seed-*` identities, every address in the indexer snapshot, `EXTRA_ADDRESSES` and every address found inside the entries), looks them up with `getLedgerEntries`, restores any that are already archived and extends the rest in batches.
- It is idempotent and resumable: entries already within about a day of the maximum are skipped, so a re-run after a failure (or a second run) only sends what is left. `DRY_RUN=1` probes and reports without sending.
- Last run: 2026-12-19 at ledger 6332160, 117 storage entries plus 13 instances and 13 wasm; every entry now lives until ledger 9428958 to 9442559 (around mid-June 2027). Run it again before then, and after any activity you want kept that nobody will touch for 30 days.
- Entries created later by other users (their own characters, tips, backings) get the contracts' 30 days from each use. Pass their addresses in `EXTRA_ADDRESSES` (or re-export the indexer snapshot first) to extend them too.
- `seed.sh` creates throwaway friendbot-funded identities (`seed-*`): creators `neonblade` and `pixelpriya`, four viewers (all four roles) who claim the faucet and tip (USDC, plus one XLM tip), an open quest with backers, an open battle with players, a clip bounty, 12 Judge characters at level 5 (admin-granted 1600 XP) enlisted in the jury, and one quest dispute against that pool.
- **Seeding runs once per deployment.** Only identity creation, creator registration (an existing handle is skipped) and character minting (skipped if the account has one) are safe to repeat. Faucet claims (1 h cooldown), tips, quest/battle/bounty creation, judge enlisting and the dispute are not. If the script fails after those steps, run a fresh `scripts/deploy.sh testnet` and seed again. Quest and battle ids are read from the invoke results, not hardcoded.
- Network: passphrase `Test SDF Network ; September 2015`, RPC `https://soroban-testnet.stellar.org`.

`deployments/testnet.json` holds `startLedger` (latest ledger right before the first deploy), the contract IDs, `reflectorAsset`, `reflectorDecimals`, `reflectorMock` and the uploaded `wasmHashes`.

## Contract IDs (testnet)

| Contract | ID | Explorer |
| --- | --- | --- |
| CreatorRegistry | `CDKZKXAKHXCA76CEWQOGBAH2SG6I4YY2EWZUGJ4RSAR6P3R5VGF2WN5M` | [view](https://stellar.expert/explorer/testnet/contract/CDKZKXAKHXCA76CEWQOGBAH2SG6I4YY2EWZUGJ4RSAR6P3R5VGF2WN5M) |
| Character | `CBIHIFQARCBT7ZFG5BEI4D2YR26TV3UKS7I5A4WFLQZDI3MXKNRKKG2C` | [view](https://stellar.expert/explorer/testnet/contract/CBIHIFQARCBT7ZFG5BEI4D2YR26TV3UKS7I5A4WFLQZDI3MXKNRKKG2C) |
| SplitVault | `CDW5MWWFQCJ22QLCSHRYL4QDEAFEMOOKEPYO6BMYHS33BDIYIOJFBQ3Z` | [view](https://stellar.expert/explorer/testnet/contract/CDW5MWWFQCJ22QLCSHRYL4QDEAFEMOOKEPYO6BMYHS33BDIYIOJFBQ3Z) |
| Jury | `CBE42BE2QD5QZN5H6DMCZJFYSDHIL3QKOK7GM7NL7TEHFPJ4T5UG5LCS` | [view](https://stellar.expert/explorer/testnet/contract/CBE42BE2QD5QZN5H6DMCZJFYSDHIL3QKOK7GM7NL7TEHFPJ4T5UG5LCS) |
| QuestEscrow | `CCWVQRCXRZEAAM25RB3FWMC5LX5TCIZROLFDFIQRWNZHLJLNPTGV7GGL` | [view](https://stellar.expert/explorer/testnet/contract/CCWVQRCXRZEAAM25RB3FWMC5LX5TCIZROLFDFIQRWNZHLJLNPTGV7GGL) |
| PredictionBattle | `CCA32NZII3YCNJDFUDHXNBTH572UYYWS65TEK6FBE6J7X2NRRTSRUZQV` | [view](https://stellar.expert/explorer/testnet/contract/CCA32NZII3YCNJDFUDHXNBTH572UYYWS65TEK6FBE6J7X2NRRTSRUZQV) |
| CommunityTreasury | `CBTDACJJYR4VTSTIMQMJ7AVLVPDOZA2MMQLUIBYFXXKMZBU3LPZVDE3T` | [view](https://stellar.expert/explorer/testnet/contract/CBTDACJJYR4VTSTIMQMJ7AVLVPDOZA2MMQLUIBYFXXKMZBU3LPZVDE3T) |
| ClipBoard | `CAHFUK6QUFTOGDIOEY7HIYNEFPWCZYTFEHRFWUCN4BIWPSIP4SL7TPZ6` | [view](https://stellar.expert/explorer/testnet/contract/CAHFUK6QUFTOGDIOEY7HIYNEFPWCZYTFEHRFWUCN4BIWPSIP4SL7TPZ6) |
| MockUSDC | `CDIGIXHQJKGN6ZDLUIXOZ64S3AA4XDRRQF4VVYOLPSDXYYK4MXBX6HTT` | [view](https://stellar.expert/explorer/testnet/contract/CDIGIXHQJKGN6ZDLUIXOZ64S3AA4XDRRQF4VVYOLPSDXYYK4MXBX6HTT) |
| PracticeFaucet | `CDLWD64OXVUEUCTCGMSPKHA4E4NAO4AMKZ7XGRCNCCLNBMWL76D3VTHJ` | [view](https://stellar.expert/explorer/testnet/contract/CDLWD64OXVUEUCTCGMSPKHA4E4NAO4AMKZ7XGRCNCCLNBMWL76D3VTHJ) |
| MockYieldVault | `CBJU6UHUVJXN656RNUYEEG7WOYX7RVOTHHD473LSIF6QJLQXSMRH45OE` | [view](https://stellar.expert/explorer/testnet/contract/CBJU6UHUVJXN656RNUYEEG7WOYX7RVOTHHD473LSIF6QJLQXSMRH45OE) |
| MockLstLeg | `CAD6UFWULP5JS5THYRJJFXYTAZX5CQIIBBHUOAG5YJRGHCZKJ43SECCY` | [view](https://stellar.expert/explorer/testnet/contract/CAD6UFWULP5JS5THYRJJFXYTAZX5CQIIBBHUOAG5YJRGHCZKJ43SECCY) |
| PoolVault | `CDH5KETQJRYCP2NWYBSLFBLL4RYSGFUHUMU4COLSXMOUGG76BWRWJ4CZ` | [view](https://stellar.expert/explorer/testnet/contract/CDH5KETQJRYCP2NWYBSLFBLL4RYSGFUHUMU4COLSXMOUGG76BWRWJ4CZ) |
| XLM | `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC` | [view](https://stellar.expert/explorer/testnet/contract/CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC) |
| Reflector | `CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63` | [view](https://stellar.expert/explorer/testnet/contract/CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63) |

## Reflector

The deploy uses the **real** Reflector testnet oracle (external CEX and DEX feed) `CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63`: 14 decimals, XLM priced as `{"Other":"XLM"}` (`{"Stellar":"<XLM SAC>"}` returns null). It updates every 5 minutes; `split_vault.tip_xlm` rejects prices older than 900 s. `mock_reflector` is not deployed.

## Jury selection is deterministic

`jury.open_case` starts its pool scan at `sha256(case_id || market_id || client xdr)` modulo the pool size, not at a PRNG value. Simulation and execution therefore touch the same entries (a PRNG start made `dispute` trap on testnet with `Error(Storage, ExceededLimit)` on `PoolAt(i)`). The price is that selection is predictable; production needs a VRF or commit-reveal. If the pool changes between simulate and submit, retry.

## Dispute resource usage

`quest_escrow.dispute` (opens a jury case and seats 3 jurors) on testnet, quest with 2 backers, pool of 12 Judges, tx [4242fad2...](https://stellar.expert/explorer/testnet/tx/4242fad2925e98a602333fd45c2bf595478d20093afe6f905c2d2cc63f3b4253):

| | instructions | memory | read entries | write entries |
| --- | --- | --- | --- | --- |
| Real transaction (core_metrics) | 17,137,696 | 6,863,331 B (6.9 MB) | 45 | 6 |
| Simulation, pool of 12 | 18,858,702 | n/a | 38 ro + 7 rw footprint | |
| Simulation, pool of 6 | 13,789,468 | n/a | 29 ro + 7 rw footprint | |

The raw metrics are in `deployments/dispute-metrics.txt` (`seed.sh` rewrites it on each successful dispute).

Estimate for a 64-entry pool against the testnet limits (400M instructions, 40 MB, 400 read entries):
- **Typical** (all entries eligible): `open_case` stops after 9 candidates, so it costs about the pool-12 figure: roughly 17 to 30M instructions, 45 to 60 entries, 7 to 16 MB. Fits.
- **Worst case** (almost all 64 entries ineligible, so all 64 are scanned): about 95M instructions and about 200 read entries (both fit), but about 42 MB of memory, which is **borderline over the 40 MB limit**. These are extrapolated from the native test measurement (about 25M instructions, 10 MB, 202 entries) scaled by the observed testnet/native ratios (3.8x cpu, 4.2x memory), not measured on chain. Consider lowering `MAX_SCAN` if pools grow large.

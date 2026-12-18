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
scripts/extend-ttl.sh testnet # re-extend every instance and wasm (run at least every ~170 days)
```

- `deploy.sh` mirrors `tests/integration/src/setup.rs` (`deploy_all` with `Config::demo()`, including the admin as `XP_GRANTER`). It creates the `jago-deployer` identity in the Stellar CLI keystore (outside the repo, friendbot funded) if it does not exist. Each run deploys a fresh set and overwrites `deployments/testnet.json`.
- After wiring it asserts: mock yield vault, LST leg and faucet are mUSDC minters, `split_vault.strategy()` is the pool vault, and the jury has `CLIENT` for quest_escrow and prediction_battle.
- Entry TTL is extended to 3_110_399 ledgers (the network max entry TTL is 3_110_400; `extend_to` must be below it), about 180 days.
- `seed.sh` creates throwaway friendbot-funded identities (`seed-*`): creators `neonblade` and `pixelpriya`, four viewers (all four roles) who claim the faucet and tip (USDC, plus one XLM tip), an open quest with backers, an open battle with players, a clip bounty, and 12 Judge characters at level 5 (admin-granted 1600 XP) enlisted in the jury.
- Network: passphrase `Test SDF Network ; September 2015`, RPC `https://soroban-testnet.stellar.org`.

`deployments/testnet.json` holds `startLedger` (latest ledger right before the first deploy), the contract IDs, `reflectorAsset`, `reflectorDecimals`, `reflectorMock` and the uploaded `wasmHashes`.

## Contract IDs (testnet)

| Contract | ID | Explorer |
| --- | --- | --- |
| CreatorRegistry | `CDQESFYC2IIOVBGCTMNDBJAQC6FD56FS3YHO5SQO7HSW36JL632SN5NN` | [view](https://stellar.expert/explorer/testnet/contract/CDQESFYC2IIOVBGCTMNDBJAQC6FD56FS3YHO5SQO7HSW36JL632SN5NN) |
| Character | `CCUP6MEVDZUFMDMK3CX3TEP6CP4DPA64OYD7DZCTRRIK6C7Z7LFUSWKN` | [view](https://stellar.expert/explorer/testnet/contract/CCUP6MEVDZUFMDMK3CX3TEP6CP4DPA64OYD7DZCTRRIK6C7Z7LFUSWKN) |
| SplitVault | `CBHOYUXMMYHRKIOFD6IVE3HL4HHTWIMHMXWFQSFIATAAO5OFUIASLQRD` | [view](https://stellar.expert/explorer/testnet/contract/CBHOYUXMMYHRKIOFD6IVE3HL4HHTWIMHMXWFQSFIATAAO5OFUIASLQRD) |
| Jury | `CC7QAW2PXSVEBEZEGH7MLQIB235HSLIHVLMH6Q5TS52AI65PT6MVAHCM` | [view](https://stellar.expert/explorer/testnet/contract/CC7QAW2PXSVEBEZEGH7MLQIB235HSLIHVLMH6Q5TS52AI65PT6MVAHCM) |
| QuestEscrow | `CBPX5M4T6MLNBN4BHJY4JVN5JZKE6OLKGWHRYJQJBCUHOUAQJTUOXYNV` | [view](https://stellar.expert/explorer/testnet/contract/CBPX5M4T6MLNBN4BHJY4JVN5JZKE6OLKGWHRYJQJBCUHOUAQJTUOXYNV) |
| PredictionBattle | `CBS3TBTC24CZKI366JYJDTW766WLZZTUK6APDKOCTXDAWZ72YH7ZMJSQ` | [view](https://stellar.expert/explorer/testnet/contract/CBS3TBTC24CZKI366JYJDTW766WLZZTUK6APDKOCTXDAWZ72YH7ZMJSQ) |
| CommunityTreasury | `CC3DGZLIXVHZYTR2RSAHMKVJ54PZTSWE4YNO6SCWCNYQJYIOEQKKQPKX` | [view](https://stellar.expert/explorer/testnet/contract/CC3DGZLIXVHZYTR2RSAHMKVJ54PZTSWE4YNO6SCWCNYQJYIOEQKKQPKX) |
| ClipBoard | `CCRTGBHSXZCAWZUFIREKFT5M236TVPCPXBKG7LHIU7FWCUEIHIPUTVTL` | [view](https://stellar.expert/explorer/testnet/contract/CCRTGBHSXZCAWZUFIREKFT5M236TVPCPXBKG7LHIU7FWCUEIHIPUTVTL) |
| MockUSDC | `CB2NSNZ4H2EIPDSTB367S2ZGUWXXKA3CSRXQBQU35ZWU4POP4KW4YYHT` | [view](https://stellar.expert/explorer/testnet/contract/CB2NSNZ4H2EIPDSTB367S2ZGUWXXKA3CSRXQBQU35ZWU4POP4KW4YYHT) |
| PracticeFaucet | `CD3YG2XS5JT2QFYVXWUFMSGVV2KRDZGESI3K4HGU3SAL2NAIF4VZHILT` | [view](https://stellar.expert/explorer/testnet/contract/CD3YG2XS5JT2QFYVXWUFMSGVV2KRDZGESI3K4HGU3SAL2NAIF4VZHILT) |
| MockYieldVault | `CDSVSPAVYKMATTEH4WF6SCRGRLTX4GZRGWTQ3X3CEBIFGVARPHVCCZX2` | [view](https://stellar.expert/explorer/testnet/contract/CDSVSPAVYKMATTEH4WF6SCRGRLTX4GZRGWTQ3X3CEBIFGVARPHVCCZX2) |
| MockLstLeg | `CDKDXVIIIGZCVHEAQMCEIZ6FONYEYWNJTSWPAZJJSCIDK3ZFDD4P5K4S` | [view](https://stellar.expert/explorer/testnet/contract/CDKDXVIIIGZCVHEAQMCEIZ6FONYEYWNJTSWPAZJJSCIDK3ZFDD4P5K4S) |
| PoolVault | `CCQNJVRQK4EL2KMQTQF6D2ZATM5DCPBVDARIH2ONUKSO2T3CAQJLBELV` | [view](https://stellar.expert/explorer/testnet/contract/CCQNJVRQK4EL2KMQTQF6D2ZATM5DCPBVDARIH2ONUKSO2T3CAQJLBELV) |
| XLM | `CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC` | [view](https://stellar.expert/explorer/testnet/contract/CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC) |
| Reflector | `CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63` | [view](https://stellar.expert/explorer/testnet/contract/CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63) |

## Reflector

The deploy uses the **real** Reflector testnet oracle (external CEX and DEX feed) `CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63`: 14 decimals, XLM priced as `{"Other":"XLM"}` (`{"Stellar":"<XLM SAC>"}` returns null). It updates every 5 minutes; `split_vault.tip_xlm` rejects prices older than 900 s. `mock_reflector` is not deployed.

## Known issue: jury dispute footprint

`jury.open_case` picks where it starts scanning the pool with the host PRNG. The footprint recorded by `simulateTransaction` therefore differs from the one needed at execution, and `quest_escrow.dispute` / `prediction_battle.dispute` submitted straight after simulation trap with `Error(Storage, ExceededLimit)` ("trying to access contract data key outside of the footprint", key `PoolAt(i)`). Observed on every attempt on testnet (pool of 12). The native tests do not enforce footprints, so they do not catch it.

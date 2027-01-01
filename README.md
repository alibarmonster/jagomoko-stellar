# jagomoko

**A place where streamers get closer to their community, now on Stellar.**

Viewers back the streamer's challenges, call the outcome of matches and vote on how the community treasury is spent, while their character levels up with every stream. Every tip splits instantly between the creator and the community, live on stream.

This branch (`stellar`) is the Stellar port of jagomoko, built for **Stellar Hacks: Full Orbit**. Everything that holds or moves money now runs as Soroban contracts on Stellar testnet. Viewers sign in with a **passkey** that controls a smart wallet, and the app pays every network fee for them through OpenZeppelin Channels. The original EVM (Monad) version is described at the end, under [Original EVM version (before Dec 14)](#original-evm-version-before-dec-14).

| | |
|---|---|
| **Judges** | Start with [For judges](#for-judges) |
| Live demo | https://3000-agrmd5vlczlhitjvrgewmgjvbu.instabox.tech (free VM, see the [note](#for-judges)) |
| Demo video | [youtu.be/4hZH3FEyk88](https://youtu.be/4hZH3FEyk88) (84 seconds; feature scenes are illustrations, the app page and transactions are real, narration is AI-generated) |
| Network | Stellar testnet (`Test SDF Network ; September 2015`) |
| Run it | `cp .env.example .env && docker compose up --build`, then open http://localhost:3000 |
| Contracts | 13 Soroban contracts, see [Testnet contracts](#testnet-contracts) |
| Work since Dec 14 | `git log --since=2026-12-14 --oneline stellar` |
| License | [MIT](LICENSE) |

---

## Contents

- [For judges](#for-judges)
- [How to run](#how-to-run)
- [What's new since Dec 14](#whats-new-since-dec-14)
- [Architecture](#architecture)
- [Testnet contracts](#testnet-contracts)
- [Still mocked and known limitations](#still-mocked-and-known-limitations)
- [Developer commands](#developer-commands)
- [Repository layout](#repository-layout)
- [Use of AI tools](#use-of-ai-tools)
- [Third-party code and services (Stellar version)](#third-party-code-and-services-stellar-version)
- [Original EVM version (before Dec 14)](#original-evm-version-before-dec-14)

---

## For judges

**In one sentence:** a streaming community app where tips, challenges, predictions and treasury votes are Soroban contracts, and a viewer needs only a passkey: no seed phrase, no XLM, no extension.

### Try it

| | Live demo | On your machine |
|---|---|---|
| Open | https://3000-agrmd5vlczlhitjvrgewmgjvbu.instabox.tech | `cp .env.example .env && docker compose up --build`, then http://localhost:3000 ([details](#how-to-run)) |
| Keys | None | None to browse live testnet data. A free Channels key to [send transactions](#turn-on-transactions-optional) |

The demo runs on a free VM that sleeps when idle. The first load can take up to a minute, and the VM may be offline for a while after long use. If it does not open, use the local run: it is the same stack. The demo's visitors also share one limit of 5 new wallets per hour, so if wallet creation says to slow down, try the local run or come back later.

### A five-minute tour

1. **Create with passkey** at `/onboarding`. This deploys a smart wallet on testnet, with the fee paid for you.
2. **Pick a role and a name.** This mints a soulbound character. A guild's name can't be used as a character name.
3. **Account menu → Add practice gold.** You get $100 of mock USDC (once an hour).
4. **Tip $1 to $100 in USDC** at `/tip/neonblade`. The tip splits between the creator, the treasury and the community fund in one transaction. (XLM tips work too, but a new wallet has [no XLM yet](#testnet-xlm-for-a-passkey-wallet).)
5. **See it arrive** in the feed at `/c/neonblade` and on the stream overlay at `/overlay/neonblade`.
6. **Switch the header to Web3** to show the contracts, accounts and transaction links.

No time to sign in? `/realms`, `/c/neonblade`, `/board` and `/jury` show live testnet data without an account.

### Proof on testnet

These were sent on 2026-12-29 from the live demo by one passkey wallet, [`CAJU…6B24A`](https://stellar.expert/explorer/testnet/contract/CAJUWBUXXTQUECWKM73CEFKUUBZ57COSFIXVU7CDGX3CBT5LCFF6B24A), which holds no XLM. OpenZeppelin Channels paid every fee.

| Action | Transaction |
|---|---|
| Open a guild | [`e003bc84…`](https://stellar.expert/explorer/testnet/tx/e003bc843b889e50c949dbedfd1f1c87ebb599eab205f7b8d275d3d39e0a6e91) |
| Mint a character | [`f4d58f20…`](https://stellar.expert/explorer/testnet/tx/f4d58f2096d30ac4d5ba0bc98a3e05a919f9e81e3b71fe2147a0284d5a383de3) |
| Claim practice gold | [`eaa8d0f1…`](https://stellar.expert/explorer/testnet/tx/eaa8d0f150462c1a6f035eeaf6ac7111384e110ba51071b8c880f4d57a592183) |
| Send a $5 tip: split, credited and XP awarded in one transaction | [`9f5dcd19…`](https://stellar.expert/explorer/testnet/tx/9f5dcd19ff286373ff2ee65926e33edcf0790879e016f3018420e4aea78bb52b) |

The seed script also disputed a quest, which seats a jury of three in the same transaction: [`49a86bd3…`](https://stellar.expert/explorer/testnet/tx/49a86bd31be89664614feda504580432413a4b9571422ae16f89c57714992ba0).

### Where Stellar matters in the code

| What | Where to look |
|---|---|
| Passkey smart wallets: a contract account checks the WebAuthn signature | [`web/src/lib/wallet/`](web/src/lib/wallet) |
| Sponsored fees through an allow-listed relay | [`web/src/lib/server/relay-policy.ts`](web/src/lib/server/relay-policy.ts) |
| Tip splitting, and XLM tips priced by the Reflector oracle | [`contracts-stellar/contracts/split_vault`](contracts-stellar/contracts/split_vault) |
| Disputes settled by a jury across several contracts | [`contracts-stellar/contracts/jury`](contracts-stellar/contracts/jury), [`quest_escrow`](contracts-stellar/contracts/quest_escrow) |
| End-to-end contract tests | [`contracts-stellar/tests/integration`](contracts-stellar/tests/integration) |
| Indexing Soroban events | [`indexer-stellar/src`](indexer-stellar/src) |

**What is new and what is not:** the project existed on Monad before Dec 14. See [What's new since Dec 14](#whats-new-since-dec-14) for the hackathon work, and [Still mocked and known limitations](#still-mocked-and-known-limitations) for what is simulated.

## How to run

You need Docker with Compose v2 and free ports 3000 and 8080 (you can change them in `.env`).

```bash
git clone -b stellar https://github.com/alibarmonster/jagomoko-stellar
cd jagomoko-stellar
cp .env.example .env
docker compose up --build
```

Open **http://localhost:3000**. The first build takes a few minutes. After that, the app shows the seeded testnet guilds (`neonblade` and `pixelpriya`) with their tips, quests, battles, jury case and members. Pages to try: `/realms`, `/c/neonblade`, `/tip/neonblade`, `/overlay/neonblade` (the OBS overlay), `/board` and `/jury`. The **Web2 / Web3** switch in the header shows the on-chain receipts (contract and account links to stellar.expert).

The stack has four services:

| Service | What it does |
|---|---|
| `postgres` | The indexer's database (`postgres:18.3`, internal only) |
| `hasura` | GraphQL over that database (`hasura/graphql-engine:v2.43.0`) on http://localhost:8080 |
| `indexer` | `indexer-stellar`: creates the tables, tracks them in Hasura, loads the committed snapshot into an empty database, then polls Stellar testnet RPC for new jagomoko events |
| `web` | The Next.js app (production build) on http://localhost:3000. It reads the indexer through Hasura on the server; the browser never talks to Hasura |

Check the indexer directly (the admin secret `testing` is for this local stack only):

```bash
curl -s localhost:8080/v1/graphql -H 'x-hasura-admin-secret: testing' -d '{"query":"{ Creator { handle } }"}'
# {"data":{"Creator":[{"handle":"neonblade"}, {"handle":"pixelpriya"}]}}
# plus any guild opened on testnet since
```

Stop with `docker compose down`. Add `-v` to delete the indexer database too; the next start loads the snapshot again and catches up from its cursor.

### Turn on transactions (optional)

Without a key, everything loads and shows live data, but nothing can be sent. **Create with passkey** and **Sign in with passkey** check `GET /api/relay` (which only says `{ "configured": false }`, never the key) first and stop with "Transactions are off on this server. Add CHANNELS_API_KEY to turn them on (see the README).", without asking for a passkey. Anything that still reaches the relay without a key gets a 503 `RELAY_NOT_CONFIGURED` and the same message. To send real testnet transactions:

1. Get a free testnet API key at https://channels.openzeppelin.com/testnet/gen.
2. Put it in your local `.env` as `CHANNELS_API_KEY=...` (never commit it). It is read only by the server at run time.
3. Run `docker compose up -d` again (this recreates the `web` container with the key).

Then, in a browser with passkey support (Chrome, Safari, Edge, Firefox; a phone or a password manager works too):

1. Open http://localhost:3000/onboarding and choose **Create with passkey**. The app creates a smart wallet for your passkey on testnet, and the relay pays for it.
2. Create your character, then use **Add practice gold** in the account menu ($100 of mock USDC from the practice faucet, once an hour).
3. Open http://localhost:3000/tip/neonblade and send a $1 tip in USDC.
4. Watch it arrive on http://localhost:3000/overlay/neonblade and in the guild's feed a few seconds later, once the indexer has picked up the event.

Passkeys are bound to the site's hostname, so a passkey made on `localhost` works only on `localhost`.

### Testnet XLM for a passkey wallet

Practice gold is mock USDC. A new passkey wallet is a smart account (a `C…` contract address) and starts with 0 XLM, so an XLM tip from it fails with "You need more XLM for that." until you fund it:

1. Turn on **Web3** in the header, open the account menu and choose **Copy address**.
2. Fund it with Friendbot. Friendbot accepts contract addresses and sends 10,000 testnet XLM through the XLM Stellar Asset Contract (we checked this on 2026-12-19):

   ```bash
   curl "https://friendbot.stellar.org/?addr=<your C… address>"
   ```

   Or send XLM from any funded testnet account with the Stellar CLI (XLM has 7 decimals, so this is 100 XLM):

   ```bash
   stellar contract invoke --network testnet --source <your funded identity> \
     --id CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC \
     -- transfer --from <your funded G… address> --to <your C… address> --amount 1000000000
   ```

The tip panel then quotes the XLM amount in dollars from the Reflector oracle (tips must be worth $1 to $100).

## What's new since Dec 14

Everything on this branch since 2026-12-14 is the Stellar port. The full list of commits:

```bash
git log --since=2026-12-14 --oneline stellar
```

- **13 Soroban contracts** (`contracts-stellar/`, soroban-sdk 30.1.0), a port of every EVM contract: `creator_registry`, `character` (soulbound, XP and levels), `split_vault` (tip splits, creator balances, treasury and community fund), `jury`, `quest_escrow`, `prediction_battle`, `community_treasury`, `clip_board`, the Community Pool (`pool_vault`, `mock_yield_vault`, `mock_lst_leg`), `mock_usdc` and `practice_faucet`. They use explicit `Address` + `require_auth` instead of `msg.sender`, contract-to-contract transfers authorized with `authorize_as_current_contract` (no approvals), TTL extension on every persistent write, and events with the same names and fields as the Solidity events.
- **XLM tips** next to USDC. `split_vault.tip_xlm` prices XLM with the real **Reflector** testnet oracle, rejects stale (over 900 s), missing or unreasonable prices with clear errors (`PriceStale`, `PriceUnavailable`, `BadPrice`), and keeps the $1 to $100 limits. Creators see and withdraw XLM balances in the studio.
- **Deterministic jury selection** so a dispute simulates and executes against the same storage footprint. A PRNG start made disputes trap on testnet.
- **Tests:** unit tests and proptest property tests for each contract, plus a cross-contract integration crate (`contracts-stellar/tests/integration`) with an end-to-end run and a full dispute.
- **Testnet deployment scripts** (`contracts-stellar/scripts/`): deploy and wire all contracts with assertions, seed demo data, extend TTLs. The measured resource usage of a dispute is in [`contracts-stellar/README.md`](contracts-stellar/README.md#dispute-resource-usage).
- **`indexer-stellar/`** replaces Envio HyperIndex. It polls Soroban RPC `getEvents`, decodes the XDR events into the old Envio parameter shapes, and runs the original Envio handlers on a small compatibility shim into Postgres + Hasura, so the web's GraphQL queries are unchanged. It also detects gaps when its cursor falls outside RPC retention, and ships a snapshot for data older than the RPC keeps.
- **`indexer-subquery/`** packages the same handlers as a [SubQuery](https://subquery.network) project, an optional second way to host the index. The web app reads either one (`INDEXER_KIND`). See [SubQuery version](#subquery-version-of-the-indexer-indexer-subquery).
- **Passkey smart wallets** (`smart-account-kit` on OpenZeppelin's `stellar-accounts`) replace Privy email sign-in and ERC-4337. **OpenZeppelin Channels** pays every fee through `/api/relay`, which only relays calls to the jagomoko contracts with allow-listed methods, plus wallet deploys of the expected shape; everything else gets 403.
- **Character names** are signed with the wallet's passkey and checked against its on-chain signer.
- **Web app** (`web/`) on `@stellar/stellar-sdk`: contract calls, reads and simulations, error messages mapped from each contract's error codes, Stellar wording, stellar.expert links. The UI is otherwise the same.
- **Cross-chain tips (LayerZero) removed.**
- **One-command local run** with Docker Compose.

## Architecture

```mermaid
flowchart LR
  subgraph Browser
    V["Viewer or streamer<br/>Next.js app"]
    P["Passkey wallet<br/>(smart-account-kit)"]
    O["OBS overlay"]
  end

  subgraph Server["Next.js server routes"]
    R["/api/relay<br/>allow-list + rate limits"]
    API["/api/realm, /api/tip-quote,<br/>/api/profile and more"]
  end

  CH["OpenZeppelin Channels<br/>(pays the fees)"]

  subgraph Stellar["Stellar testnet"]
    C["jagomoko Soroban contracts"]
    RF["Reflector oracle"]
  end

  IDX["indexer-stellar<br/>(RPC getEvents poller)"]
  DB[("Postgres")]
  GQL["Hasura GraphQL"]

  V --> P -- signed call --> R --> CH --> C
  C -- price --> RF
  C -- events --> IDX --> DB --> GQL
  API -- reads --> GQL
  API -- simulate / quote --> C
  V --> API
  O --> API
```

- **Writes.** A viewer's passkey controls a smart wallet (a Soroban account contract with a WebAuthn signer). The browser builds the contract call, simulates it, signs the authorization with the passkey and sends it to `/api/relay`. The relay checks it against the allow-list (only jagomoko contracts and methods, token `transfer` only inside them, kit-shaped wallet deploys), applies rate limits and hands it to OpenZeppelin Channels, which pays the fee and submits it.
- **Reads.** The contracts emit events. `indexer-stellar` polls `getEvents` for the 8 indexed contracts, decodes them, and runs the Envio-style handlers into Postgres, which Hasura serves as GraphQL. The browser never talks to Hasura: Next.js server routes read it, cache and rate-limit the requests, and shape the data. Live values such as the Community Pool and XLM tip quotes are simulated straight against the contracts.
- **Old data.** Soroban RPC keeps events for about 7 days. The committed snapshot (`indexer-stellar/snapshot/snapshot.sql.gz`) holds everything indexed since the deployment's start ledger; the worker loads it into an empty database and continues from its cursor. If the cursor is older than what the RPC still holds, the worker logs `INDEXER GAP: ledgers X..Y are outside RPC retention`, records the range in `_meta.gap` and carries on from the oldest ledger the RPC has. From then on an event whose handler fails (because it refers to something created inside the gap, say a deposit to a guild registered there) is rolled back on its own, logged as `INDEXER SKIP: <Contract>.<Event> <id>: <reason>` and listed in `_meta.skipped` (the last 200, with a running count), and indexing continues. Without a recorded gap a failing handler is treated as a bug: the page is rolled back and retried.
- **Overlay.** The OBS browser source polls the guild's activity and turns new events into alerts, quest and battle panels, and the optional tip QR.

## Testnet contracts

From [`contracts-stellar/deployments/testnet.json`](contracts-stellar/deployments/testnet.json) (start ledger 6470058). Deploy and seed details are in [`contracts-stellar/README.md`](contracts-stellar/README.md).

| Contract | ID |
|---|---|
| CreatorRegistry | [`CDMHEQF5JQFIKYP7O3P2XGHV6XMNUHNBKN777VX5MVA4MFM24S34EWJH`](https://stellar.expert/explorer/testnet/contract/CDMHEQF5JQFIKYP7O3P2XGHV6XMNUHNBKN777VX5MVA4MFM24S34EWJH) |
| Character | [`CD6BMIAMUGQTQOAVYMIEWRTAX2K44WTQTMCF6OWZO2FWVUSKNUJ5BLPS`](https://stellar.expert/explorer/testnet/contract/CD6BMIAMUGQTQOAVYMIEWRTAX2K44WTQTMCF6OWZO2FWVUSKNUJ5BLPS) |
| SplitVault | [`CD5JJRCXK6LRMAJ2M3N7NNNXUXLGDUM5WBGD7BD35UXH6B6QWR6K76UB`](https://stellar.expert/explorer/testnet/contract/CD5JJRCXK6LRMAJ2M3N7NNNXUXLGDUM5WBGD7BD35UXH6B6QWR6K76UB) |
| Jury | [`CAUDMDH4VDCUMDF65OWKXUZKEABOVAXXWAF3AUHLGOGXPDQMLGRRN6A7`](https://stellar.expert/explorer/testnet/contract/CAUDMDH4VDCUMDF65OWKXUZKEABOVAXXWAF3AUHLGOGXPDQMLGRRN6A7) |
| QuestEscrow | [`CBNOCT2YVJ4XX6ENUYNNK35VIFRDTBTAYPD3SLQ7H4I4UYKZJECWKRV3`](https://stellar.expert/explorer/testnet/contract/CBNOCT2YVJ4XX6ENUYNNK35VIFRDTBTAYPD3SLQ7H4I4UYKZJECWKRV3) |
| PredictionBattle | [`CDZJZ6N7SLZQZSVBG45G7CRDJGYQ6LVB4GDAS4ZCWJ7XJ6QV7KYGYET4`](https://stellar.expert/explorer/testnet/contract/CDZJZ6N7SLZQZSVBG45G7CRDJGYQ6LVB4GDAS4ZCWJ7XJ6QV7KYGYET4) |
| CommunityTreasury | [`CCAVEOST3UD2C73IVNNSQ2Q4QD6KPT42WZOZLRFEHEFTGOOSQR7AI5T5`](https://stellar.expert/explorer/testnet/contract/CCAVEOST3UD2C73IVNNSQ2Q4QD6KPT42WZOZLRFEHEFTGOOSQR7AI5T5) |
| ClipBoard | [`CB3QIPXORVSWJ2YVXBH6EMEIF6PWBC3MJNH32TPG7HZTCXNFLFMP67AL`](https://stellar.expert/explorer/testnet/contract/CB3QIPXORVSWJ2YVXBH6EMEIF6PWBC3MJNH32TPG7HZTCXNFLFMP67AL) |
| MockUSDC | [`CDVA2RCO2KRQKJR6B6TUI3TLBHKRDH4CPN762JGASR7ZGV553656G5YN`](https://stellar.expert/explorer/testnet/contract/CDVA2RCO2KRQKJR6B6TUI3TLBHKRDH4CPN762JGASR7ZGV553656G5YN) |
| PracticeFaucet | [`CCZYC3DCDPRCW3R46BXJJ4D2XBVNZCNP6FE5BRJV5OEILK2DZU7W3FR5`](https://stellar.expert/explorer/testnet/contract/CCZYC3DCDPRCW3R46BXJJ4D2XBVNZCNP6FE5BRJV5OEILK2DZU7W3FR5) |
| MockYieldVault | [`CBUSYGZC67B7X7HYMGGFUITUUQXPXEUDVFTD532LFZJGWVSFGV4YMVFH`](https://stellar.expert/explorer/testnet/contract/CBUSYGZC67B7X7HYMGGFUITUUQXPXEUDVFTD532LFZJGWVSFGV4YMVFH) |
| MockLstLeg | [`CAH64HNRKUGYJCBCS4FIZVO6AW4YESD7RRFEIFOQGGLSBJT7XN34KAFL`](https://stellar.expert/explorer/testnet/contract/CAH64HNRKUGYJCBCS4FIZVO6AW4YESD7RRFEIFOQGGLSBJT7XN34KAFL) |
| PoolVault | [`CB3RI2JFCMF7NXAXZGC6NRFKALBTRQ7GABMNYMS43ICA2Q7T5NSXS7WT`](https://stellar.expert/explorer/testnet/contract/CB3RI2JFCMF7NXAXZGC6NRFKALBTRQ7GABMNYMS43ICA2Q7T5NSXS7WT) |

External contracts the deployment uses:

| Contract | ID |
|---|---|
| XLM (native Stellar Asset Contract) | [`CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`](https://stellar.expert/explorer/testnet/contract/CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC) |
| Reflector price oracle (testnet, external CEX/DEX feed, 14 decimals) | [`CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63`](https://stellar.expert/explorer/testnet/contract/CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63) |
| WebAuthn verifier used by passkey wallets (OpenZeppelin `stellar-accounts`) | [`CC7EKIHQP3TN4CARQDND6CEOY2UXLWWC2X5GHTD5NLAT7BG5GPZIOM3F`](https://stellar.expert/explorer/testnet/contract/CC7EKIHQP3TN4CARQDND6CEOY2UXLWWC2X5GHTD5NLAT7BG5GPZIOM3F) |

## Still mocked and known limitations

jagomoko runs on testnet only. Nothing here has monetary value, and there is no token sale.

- **Mock USDC.** Practice gold is `mock_usdc` ("Mock USDC", mUSDC, 6 decimals), our own token handed out by `practice_faucet`. It is not Circle's USDC.
- **Simulated yield.** The Community Pool's legs, `mock_yield_vault` (token staking) and `mock_lst_leg` (liquid staking), mint their yield in mock USDC at a simulated rate. There is no real staking or yield source behind them.
- **Predictable jury selection.** `jury.open_case` starts its scan of the juror pool at `sha256(case_id ‖ market_id ‖ client)` modulo the pool size. That is deterministic, so simulation and execution agree, but anyone can predict (and try to game) who will be seated. Production needs a VRF or commit-reveal.
- **Profile passkey trust.** Character names are signed with the account's passkey. The server files each account's passkey public key, but only accepts and trusts it while it is the wallet's on-chain signer (the browser files it before the wallet is deployed, and again afterwards), so nobody else can take over an account's name. One gap remains at wallet creation, inside `smart-account-kit`: the wallet address depends only on the passkey's credential id, so someone who sees that id while the deploy is in flight could deploy their own wallet at that address first. They gain nothing, but the victim's wallet creation fails and they need a new passkey.
- **Rate limits are per server instance.** `/api/relay`, `/api/profile` and the data routes count requests in memory. Several instances (for example on Vercel) each count on their own; Channels' per-key fee budget is the backstop. Visitors are told apart by `x-forwarded-for` only behind a proxy you trust (`TRUST_PROXY=true`, on by default on Vercel); otherwise the header is ignored and everyone shares one bucket.
- **XLM prices come from Reflector.** XLM tips use the real Reflector testnet oracle (updated about every 5 minutes) and refuse prices older than 900 seconds. A tip right at the $1 or $100 edge can fail if the price moves between the quote and the transaction.
- **Entry TTL.** Soroban archives storage entries whose TTL runs out. The contracts extend what they read or write to about 30 days, and `contracts-stellar/scripts/extend-ttl.sh testnet` extends every instance, wasm and persistent entry of the deployment (role grants, guilds, characters, jury pool, quests, ...) to the network maximum, about 180 days. It was last run on 2026-12-27, after the redeploy, so the deployment lives until late June 2027 (about ledger 9580500). Re-run it before then; it skips entries that are already extended, so it is safe to repeat. See [Entry TTL](contracts-stellar/README.md#entry-ttl).
- **Event retention.** Soroban RPC keeps about 7 days of events. Data older than that comes from the committed indexer snapshot. If the snapshot's cursor is older than the RPC's oldest ledger, the events in between are lost: the indexer logs and records the gap (`_meta.gap`), and then skips, logs and records (`_meta.skipped`) any later event that depends on them instead of stalling. Entities touched only inside the gap stay missing or stale.
- **SubQuery is not hosted yet.** `indexer-subquery` works locally and is published to IPFS, but its OnFinality deployment had not left the "processing" state on 2026-12-29. The demo and the one-command run use `indexer-stellar` with Hasura and do not depend on it.
- **Cross-chain tips removed.** The LayerZero tips from Sepolia in the EVM version are not part of the Stellar port.
- **The live passkey and relay flow needs your own Channels key** ([Turn on transactions](#turn-on-transactions-optional)). Without it the app is read-only, and the passkey buttons say that transactions are off instead of creating a passkey.
- **Local stack secrets.** The Postgres password and Hasura admin secret `testing` in `docker-compose.yml` are for the local stack only.
- **Names without Redis.** With no Upstash Redis configured (as in Docker), character names are kept in a file in the `webdata` volume and filed passkeys in memory. A passkey is filed again on the next sign-in.

## Developer commands

Prerequisites: Rust with the `wasm32v1-none` target and the [Stellar CLI](https://developers.stellar.org/docs/tools/cli) 30.x for the contracts; [Bun](https://bun.sh) 1.4 and Node.js 22.18 or newer for the indexer and the web app; Docker for the indexer's local Postgres and Hasura.

### Contracts (`contracts-stellar/`)

```bash
cd contracts-stellar
cargo test --workspace                                  # unit, property and integration tests
cargo clippy --workspace --all-targets -- -D warnings
stellar contract build                                  # wasm in target/wasm32v1-none/release
scripts/deploy.sh testnet                               # fresh deployment -> deployments/testnet.json
scripts/seed.sh testnet                                 # demo data, once per deployment
```

After a new deployment, run `bun run sync-deployment` in `indexer-stellar/` and `bun run sync:deployment` in `web/`.

### Indexer (`indexer-stellar/`)

```bash
cd indexer-stellar
bun install
bun run test && bun run typecheck                       # tests use in-process Postgres (PGlite)
docker compose -f docker-compose.dev.yml up -d          # Postgres on 5433, Hasura on 8080
DATABASE_URL=postgres://postgres:testing@localhost:5433/indexer \
  HASURA_URL=http://localhost:8080 HASURA_ADMIN_SECRET=testing bun run start
DATABASE_URL=postgres://postgres:testing@localhost:5433/indexer bun run snapshot:export   # refresh the snapshot
```

### SubQuery version of the indexer (`indexer-subquery/`)

Optional: the one-command run does not use it. It runs the `indexer-stellar` handlers inside SubQuery's sandbox, so there is one copy of the logic.

```bash
(cd indexer-stellar && bun install)                     # the handlers live there
cd indexer-subquery
bun install
bun run build && bun run test
docker compose up -d                                    # GraphQL on http://localhost:3001
bun run publish:ipfs                                    # prints the CID to deploy
```

To use it in the web app, set `INDEXER_KIND=subquery` and `INDEXER_GRAPHQL_URL=http://localhost:3001`. The web's Hasura queries are translated in [`web/src/lib/data/subquery.ts`](web/src/lib/data/subquery.ts). On 2026-12-27 both indexers held identical data for the same ledgers: 122 rows across 23 entities (`bun run compare`).

- **Published CID:** `QmTib83VgTYmudjnHMfQogL7eFDS78mDex9st8YpfYs3j7`
- **When hosting it,** set the Soroban endpoint (`--soroban-network-endpoint=https://soroban-testnet.stellar.org`), because publishing strips endpoints from the manifest. Without it the node exits.
- **It has no snapshot.** It indexes from start ledger 6470058, which the public RPC keeps only until about 2027-01-03. After that, a fresh index needs a new deployment and seed.

### Web app (`web/`)

```bash
cd web
bun install
bun run test && bun run typecheck && bun run build
cp .env.example .env     # sample data and no transactions by default: no keys needed
bun run dev              # http://localhost:3000
```

For live data in `bun run dev`, set `NEXT_PUBLIC_SAMPLE_DATA=false`, `INDEXER_GRAPHQL_URL=http://localhost:8080/v1/graphql` and `INDEXER_GRAPHQL_SECRET=testing`. For transactions, set `NEXT_PUBLIC_CHAIN_MODE=true` and `CHANNELS_API_KEY`. Every variable is explained in [`web/.env.example`](web/.env.example).

## Repository layout

```
contracts-stellar/  Soroban workspace: contracts/<crate>, tests/integration, scripts/ (deploy, seed, TTL), deployments/
indexer-stellar/    RPC event poller, Envio-compatible handlers, Postgres store, Hasura tracking, snapshot/
indexer-subquery/   The same handlers as a SubQuery project (optional)
web/                Next.js app: src/app routes, src/components, src/lib (chain, wallet, data, server ...)
docker-compose.yml  One-command local run (postgres, hasura, indexer, web)
contracts/          Original EVM contracts (Foundry), unchanged since Dec 14
indexer/            Original Envio HyperIndex indexer, unchanged since Dec 14
```

## Use of AI tools

- **Claude Code (Anthropic)** was used as a coding assistant for the Stellar port: researching the Stellar tooling, writing and testing the Soroban contracts, the indexer, the web changes and the deploy scripts, and reviewing each step. Product decisions, reviews, deployments and the final call on every change were made by the team.
- **Nano Banana Pro (Google Gemini)** generated the mascot, scene and logo artwork in `web/public` (from the original version).

## Third-party code and services (Stellar version)

| Library | Used for |
|---|---|
| [soroban-sdk](https://github.com/stellar/rs-soroban-sdk) | Soroban contracts and their tests |
| [proptest](https://github.com/proptest-rs/proptest) | Property tests |
| [@stellar/stellar-sdk](https://github.com/stellar/js-stellar-sdk) | RPC, XDR, transactions in the web app and the indexer |
| [smart-account-kit](https://github.com/stellar/smart-account-kit) with OpenZeppelin [stellar-accounts](https://github.com/OpenZeppelin/stellar-contracts) | Passkey smart wallets |
| [@openzeppelin/relayer-plugin-channels](https://github.com/OpenZeppelin/relayer-plugin-channels) | Fee relay client |
| [@simplewebauthn/browser and server](https://simplewebauthn.dev) | Passkey signatures for character names |
| [pg](https://node-postgres.com), [graphql](https://github.com/graphql/graphql-js), [PGlite](https://pglite.dev) | Indexer store, schema parsing, in-process Postgres for tests |
| [Next.js](https://nextjs.org), [React](https://react.dev), Tailwind CSS, Radix UI, GSAP, zod, uqr | Web app (as in the original version) |
| [Vitest](https://vitest.dev), [TypeScript](https://www.typescriptlang.org) | Tests and types |

Services: Stellar testnet and its public Soroban RPC, [OpenZeppelin Channels](https://channels.openzeppelin.com) (fee relay), [Reflector](https://reflector.network) (price oracle), Friendbot (testnet XLM), the Mercury smart-account indexer used by `smart-account-kit`, [Hasura](https://hasura.io) and [PostgreSQL](https://www.postgresql.org).

---

## Original EVM version (before Dec 14)

Everything below describes the original jagomoko on Monad testnet, built before Dec 14 for an earlier hackathon. It is kept for reference; the code is still in `contracts/` and `indexer/`.

| | |
|---|---|
| Technical demo | [youtu.be/zn7P4IuayUY](https://youtu.be/zn7P4IuayUY) |
| Ad video | [youtu.be/bMncCEOuzlg](https://youtu.be/bMncCEOuzlg) |
| Live site | [jagomoko.alibar.xyz](https://jagomoko.alibar.xyz) |
| Network | Monad testnet (chain id 10143), plus Ethereum Sepolia as a source chain for cross-chain tips |


### What it does

Every streamer opens a **guild**. Every viewer who joins gets a soulbound **character** (Knight, Seer, Judge or Bard) that earns XP and levels up as they take part.

- **Tips that split themselves.** A tip is divided the moment it lands: 98% to the creator, 1% to the guild's community treasury and 1% to its community fund (each guild sets its own split, but at least 2% always goes to the community). The split is public and enforced by the `SplitVault` contract.
- **Quests.** The streamer takes on a challenge ("beat the boss without getting hit") and viewers back it. The streamer reports the result, anyone can challenge it during a short window, and a disputed result goes to a small jury of viewers.
- **Battles.** Viewers call the outcome of a match before it ends, with real stakes or with points only.
- **Community treasury.** Members vote (weighted by the square root of their XP) on how the treasury is spent, for example clip bounties and giveaways. The creator can veto during the beta.
- **Clip bounties.** Bards submit clips, the guild votes, and the winner is paid from the bounty.
- **Community Pool (yield).** A guild can vote to put up to half of its treasury to work in a pool that splits it between token staking and liquid staking, and pull it back out instantly when a payout needs it.
- **Tips from another chain.** Viewers can tip with ETH on Sepolia from their own wallet. LayerZero carries the tip to Monad, where it splits like any other tip and shows on stream.
- **Tip from a phone.** A QR code on the stream overlay opens the guild's tip page on the viewer's phone, where they tip with just an email (or with ETH in Web3 mode).
- **Stream overlay.** An OBS browser source shows tips (with the viewer's message), backings, picks and results live, with the guild's mascots.
- **No crypto friction.** Viewers sign in with an email. Every action is a sponsored ERC-4337 user operation, so nobody needs a wallet or gas.
- **Web2 and Web3 modes.** A switch in the header and on the "Me" page. Web2, the default, works like any app: a tip is just "sent", with no transaction links, account addresses, contracts or token names. Web3 shows the receipts: every action links to Monadscan, and the account, the contracts and the chain a tip came from are on screen. Everything runs on Monad in both modes; only what the screen shows changes. The stream overlay follows the studio's choice through its URL (`?mode=web3`).

### How it uses Monad

Everything that holds or moves money, and every vote, lives in contracts on Monad testnet. The web app reads the chain through the Envio Indexer (HyperIndex) and writes to it through sponsored smart-account transactions.

Why Monad fits:

- **Real-time stream moments.** An alert has to appear on stream while the moment is still happening. Monad's sub-second blocks let a tip, a backing or a pick reach the overlay within a few seconds of the viewer pressing the button.
- **Many small actions.** A stream produces lots of $1 tips, votes, picks and XP updates. Monad's throughput and low fees make it practical to put every one of them on chain, and to sponsor the gas for viewers.
- **Full EVM compatibility.** The contracts use OpenZeppelin, ERC-4626 vaults, ERC-4337 smart accounts (Kernel) and LayerZero v2 without changes, and the same tooling (Foundry, viem, Envio Indexer) works out of the box.

What each on-chain piece is for:

| Contract | Purpose |
|---|---|
| `CreatorRegistry` | Guilds: handle, owner, moderators and the tip split (changes are time-locked) |
| `Character` | Soulbound characters with a role, XP and level |
| `SplitVault` | Receives every tip and quest payout, splits it, and holds each guild's creator balance, treasury and community fund |
| `QuestEscrow` | Holds the money behind a challenge until the result is settled |
| `PredictionBattle` | Calls on a match outcome, with stakes or points |
| `OptimisticResolver` / `Jury` | Reported results, the challenge window, and jury votes on disputes |
| `CommunityTreasury` | Proposals and XP-weighted votes: payouts (Spend) and how much of the treasury goes into the Community Pool (Allocate) |
| `ClipBoard` | Clip bounties: submissions, votes, winner payout |
| `CommunityPoolVault` | ERC-4626 pool that is the SplitVault's strategy; splits money between `MockYieldVault` (token staking) and `LstStrategy` (liquid staking) |
| `LstStrategy`, `MokoSwap`, `MockLST`, `MockMON` | The liquid staking leg: mUSD swapped to mMON and staked as stMON, with an instant exit |
| `TipReceiver` | Monad end of cross-chain tips (LayerZero v2 OApp); credits the tip through `SplitVault.depositFor` |
| `TipSender` (Sepolia) | Source end of cross-chain tips: prices ETH with Chainlink, checks limits and sends the tip over LayerZero |
| `MockUSD`, `MockYieldVault` | Testnet practice dollars and a simulated staking vault |
| `PracticeFaucet` | Hands out $100 of practice dollars per claim, once an hour (a MockUSD minter) |

### Deployed contracts

Monad testnet (chain id 10143, start block 68089043). The same list is in [`contracts/deployments/10143.json`](contracts/deployments/10143.json).

| Contract | Address |
|---|---|
| CreatorRegistry | [`0x5F4ef1E644659cE869e8273C57a01b3eef941c0b`](https://testnet.monadscan.com/address/0x5F4ef1E644659cE869e8273C57a01b3eef941c0b) |
| Character | [`0x87843d5F023b8bE8677A46947786e774faB8561f`](https://testnet.monadscan.com/address/0x87843d5F023b8bE8677A46947786e774faB8561f) |
| SplitVault | [`0x3C802933e46ECB281f1a3983b37E4576581dFA9c`](https://testnet.monadscan.com/address/0x3C802933e46ECB281f1a3983b37E4576581dFA9c) |
| QuestEscrow | [`0x82639195476756691Cb9C1293c7043a8713F1339`](https://testnet.monadscan.com/address/0x82639195476756691Cb9C1293c7043a8713F1339) |
| PredictionBattle | [`0xa53AB74a11A0eaAeEF044B550A1385445606CC95`](https://testnet.monadscan.com/address/0xa53AB74a11A0eaAeEF044B550A1385445606CC95) |
| Jury | [`0xc7bA804F8acb6FE2e6C2734394D10D93b8a79A11`](https://testnet.monadscan.com/address/0xc7bA804F8acb6FE2e6C2734394D10D93b8a79A11) |
| CommunityTreasury | [`0xC0f226A4707A0a84c6cD00595409a4ccD7801334`](https://testnet.monadscan.com/address/0xC0f226A4707A0a84c6cD00595409a4ccD7801334) |
| ClipBoard | [`0xF8fc3d288c5CE2f773cAbC979576908B19663f5d`](https://testnet.monadscan.com/address/0xF8fc3d288c5CE2f773cAbC979576908B19663f5d) |
| MockUSD | [`0x287b1F1FC2BA902321D0c11Cc6dBfC729e9D8be0`](https://testnet.monadscan.com/address/0x287b1F1FC2BA902321D0c11Cc6dBfC729e9D8be0) |
| MockYieldVault | [`0x741c30C83B4bFb54595334fc7D6AC2d2dc1E6d79`](https://testnet.monadscan.com/address/0x741c30C83B4bFb54595334fc7D6AC2d2dc1E6d79) |
| CommunityPoolVault | [`0x2E387Ce1B5b2E72d0d293107f52F660eBe867560`](https://testnet.monadscan.com/address/0x2E387Ce1B5b2E72d0d293107f52F660eBe867560) |
| LstStrategy | [`0x14584DF7aC5ea662f9e5f8e8B89FFb51c8d06F06`](https://testnet.monadscan.com/address/0x14584DF7aC5ea662f9e5f8e8B89FFb51c8d06F06) |
| MockLST | [`0xe6b9Feb8b5B0332a4868D60e9073E1425889AC81`](https://testnet.monadscan.com/address/0xe6b9Feb8b5B0332a4868D60e9073E1425889AC81) |
| MockMON | [`0x0a4C0f0f5Ed4B575eBfaf1a9254abadb276d2B86`](https://testnet.monadscan.com/address/0x0a4C0f0f5Ed4B575eBfaf1a9254abadb276d2B86) |
| MokoSwap | [`0xD0c4f4635d34B38843d1d5E119603cB55cA56854`](https://testnet.monadscan.com/address/0xD0c4f4635d34B38843d1d5E119603cB55cA56854) |
| TipReceiver | [`0x271EC27A148D04462449C8F13788695B88Ce4d05`](https://testnet.monadscan.com/address/0x271EC27A148D04462449C8F13788695B88Ce4d05) |

Ethereum Sepolia (chain id 11155111), see [`contracts/deployments/11155111.json`](contracts/deployments/11155111.json).

| Contract | Address |
|---|---|
| TipSender | [`0x13d99ea6c25a7bb1ef50e52A722eD9Fd2Ec7617F`](https://sepolia.etherscan.io/address/0x13d99ea6c25a7bb1ef50e52A722eD9Fd2Ec7617F) |

LayerZero v2 endpoint ids: Monad testnet `40442`, Sepolia `40161`.

### Architecture

```mermaid
flowchart LR
  subgraph Browser
    V["Viewer or streamer<br/>Next.js app"]
    O["OBS overlay"]
    W["Viewer wallet<br/>on Sepolia"]
  end

  subgraph Server["Next.js server routes"]
    AA["/api/aa<br/>sponsored user ops"]
    API["/api/realm, /api/tip-quote,<br/>/api/tip-status and more"]
  end

  subgraph Monad["Monad testnet"]
    C["jagomoko contracts"]
    RX["TipReceiver"]
  end

  subgraph Sepolia
    TX["TipSender"]
  end

  IDX["Envio Indexer<br/>(HyperIndex)"]
  GQL[("Hasura GraphQL")]

  V -- email sign-in (Privy) --> AA
  AA -- bundler + paymaster (Pimlico) --> C
  C -- events --> IDX --> GQL
  API -- reads --> GQL
  V --> API
  O --> API
  W -- tip + LayerZero fee --> TX
  TX -- LayerZero v2 --> RX -- depositFor --> C
```

- **Writes.** A viewer signs in with an email through Privy. Privy gives them an embedded signer that owns a Kernel smart account. Every action is an ERC-4337 user operation sent through our `/api/aa` proxy, which only allows calls to the jagomoko contracts and adds the Pimlico key, so Pimlico's paymaster pays the gas.
- **Reads.** The Envio Indexer (HyperIndex) turns contract events into guilds, characters, quests, battles, proposals, members and a live activity feed in Postgres, served by Hasura GraphQL. The browser never talks to the indexer directly. Next.js server routes read it, rate-limit the requests and shape the data. The Community Pool's live values are read straight from the chain with a multicall.
- **Overlay.** The OBS browser source polls the guild's activity and turns new events into alerts, quest and battle panels, and the optional tip QR.
- **Cross-chain tips.** On Sepolia, `TipSender` prices the ETH with Chainlink, enforces the allowed assets and the $1 to $100 limits, and sends the tip (creator, donor, amount and message) over LayerZero v2. On Monad, `TipReceiver` mints the practice dollars and deposits them for the donor through `SplitVault.depositFor`. It never reverts, so a failed deposit sends the money back to the donor's own address instead of getting stuck.
- **Community Pool.** The `CommunityPoolVault` is the SplitVault's ERC-4626 strategy. Guilds vote what share of their treasury goes in (at most 50%), and a curator sets how the pool is split between token staking and liquid staking (liquid staking at most 50%). A payout pulls the money back out automatically, idle money first, then token staking, then liquid staking through an instant exit.

### Technology stack

| Layer | Tools |
|---|---|
| Contracts | Solidity 0.8.28, Foundry, OpenZeppelin 5, LayerZero v2 OApp, Chainlink price feeds |
| Indexer | Envio Indexer (HyperIndex v3), Postgres, Hasura GraphQL |
| Web | Next.js 16 (App Router), React 19, TypeScript, Tailwind CSS 4, Radix UI, GSAP |
| Chain access | viem, permissionless, Kernel v0.3.1 smart accounts, Pimlico bundler and paymaster, Privy email sign-in |
| Testing | forge test (including fork tests and LayerZero's TestHelperOz5), Vitest |
| Package manager | Bun |

### Repository layout

```
contracts/   Foundry project: src/ contracts, script/ deploy scripts, test/, deployments/ addresses
indexer/     Envio Indexer (HyperIndex): config.yaml, schema.graphql, src/handlers, test/
web/         Next.js app: src/app routes, src/components, src/lib (chain, data, domain, server ...)
```

### Setup

#### Prerequisites

- [Bun](https://bun.sh) 1.2 or newer
- [Foundry](https://book.getfoundry.sh) (forge, cast)
- Node.js 20.9+ for the web app, Node.js 22+ for the indexer
- For the indexer: Linux, macOS or WSL 2 on Windows, plus Docker

#### Quick start: the web app with sample data (no keys needed)

```bash
cd web
bun install
cp .env.example .env    # NEXT_PUBLIC_SAMPLE_DATA=true by default
bun run dev             # http://localhost:3000
```

Every screen renders clearly labelled sample data, so you can click through guilds, quests, battles, the treasury, the studio and the overlay (`/overlay/neonblade`).

#### Contracts

```bash
cd contracts
git submodule update --init --recursive   # forge-std, openzeppelin-contracts
bun install                               # LayerZero packages from npm
forge build
forge test
```

#### Indexer

```bash
cd indexer
bun install
cp .env.example .env          # add your ENVIO_API_TOKEN (https://envio.dev/app/api-tokens)
bun run sync:deployment       # copies the addresses from contracts/deployments/10143.json
bun run dev                   # Linux/macOS; on Windows use: bun run dev:wsl
```

GraphQL is served at `http://localhost:8080/v1/graphql` (local dev admin secret `testing`). After a schema change, start it with `-r` to re-index from scratch, for example `bun run dev:wsl -r`.

#### Web app with live data and real transactions

In `web/.env`:

- `NEXT_PUBLIC_SAMPLE_DATA=false` and `INDEXER_GRAPHQL_URL` / `INDEXER_GRAPHQL_SECRET` to read the indexer
- `NEXT_PUBLIC_CHAIN_MODE=true` with `NEXT_PUBLIC_PRIVY_APP_ID`, `PRIVY_APP_SECRET` and `PIMLICO_API_KEY` for email sign-in and sponsored gas
- optional `MONAD_RPC_URL`, `SEPOLIA_RPC_URL`, and `NEXT_PUBLIC_SITE_URL` (the public address the overlay's tip QR points to)

Every variable is explained in [`web/.env.example`](web/.env.example). Then:

```bash
cd web
bun run sync:deployment   # writes src/lib/chain/deployment.json from contracts/deployments
bun run dev
```

### Deployment

Contracts are deployed with Foundry scripts. Each one is a dry run without `--broadcast`, and records the new addresses in `contracts/deployments/<chainId>.json` only when it broadcasts.

A fresh deployment takes three steps:

```bash
cd contracts
export PRIVATE_KEY=0x...   # the deployer
```

```bash
LZ_ENDPOINT=0x3aCAAf60502791D199a5a5F0B173D78229eBFe32 DEMO_MODE=true forge script script/Deploy.s.sol --rpc-url monad_testnet --broadcast
```

```bash
forge script script/DeployTipSender.s.sol --rpc-url sepolia --broadcast
```

```bash
forge script script/SetTipPeer.s.sol --rpc-url monad_testnet --broadcast
```

1. `Deploy.s.sol` deploys every Monad contract (guilds, characters, vault, quests, battles, jury, treasury, clip bounties, the Community Pool and, with `LZ_ENDPOINT`, the TipReceiver). `DEMO_MODE=true` uses short demo timings, a 2 minute challenge window and a 5 minute jury vote (the treasury vote stays 24 hours). Leave it off for a real deployment.
2. `DeployTipSender.s.sol` deploys the TipSender on Sepolia (the deployer needs a little Sepolia ETH) and points it at the TipReceiver.
3. `SetTipPeer.s.sol` lets the TipReceiver accept messages from that TipSender.

Then add the practice gold faucet with `forge script script/DeployPracticeFaucet.s.sol --rpc-url monad_testnet --broadcast` (it makes the faucet a MockUSD minter).

The live testnet deployment was built in stages, so it also has two upgrade scripts that add contracts to an existing deployment without touching the rest: `DeployClipBoard.s.sol` (clip bounties) and `DeployV2.s.sol` (the Community Pool and TipReceiver, with an optional `CURATOR` address).

Then run `bun run sync:deployment` in `web/` and in `indexer/`, and restart the indexer with `-r`. The web app is a standard Next.js app (`bun run build`, `bun run start`) and can be hosted on any Node.js host, such as Vercel.

### Tests

```bash
cd contracts && forge test                                                  # unit, fuzz and LayerZero tests
cd contracts && FORK_TESTS=true forge test --match-path test/ForkV2.t.sol   # against live Monad testnet and Sepolia
cd indexer && bun run test                                                  # handler tests (Linux/WSL)
cd web && bun run typecheck && bun run test
```

### Testnet only: no real money, no token sale

jagomoko runs on testnets only. mUSD ("practice dollars"), mMON, stMON, the MokoSwap price and the pool's yield are all mock contracts with no monetary value, made to show how the product works. There is no token sale, no liquidity, and no trading. On mainnet, the mocks would be replaced by a real stablecoin, a real DEX and a real liquid staking protocol.

### Originality and build window

The EVM version was written during that earlier hackathon. Its first commit is from 2026-10-01, and the commit history covers the whole build window. No pre-existing jagomoko code or product was used as a foundation. The only code from outside the project is the open source libraries listed under [Third-party code and services](#third-party-code-and-services).

### Use of AI tools

AI tools were used to build jagomoko, as the rules allow:

- **Claude Code (Anthropic)** was used as a coding assistant throughout the project, to write and test much of the smart contracts, indexer, web app and deploy scripts, to check the deployed contracts, and to build the Figma designs. All product decisions, reviews, deployments and the final call on every change were made by the team.
- **Nano Banana Pro (Google Gemini)** was used to generate the mascot, scene and logo artwork in `web/public`.

### Third-party code and services

Libraries (each under its own license, see the package or repository):

| Library | Used for |
|---|---|
| [OpenZeppelin Contracts](https://github.com/OpenZeppelin/openzeppelin-contracts) | ERC-20, ERC-721, ERC-4626, AccessControl, ReentrancyGuard, SafeERC20 |
| [forge-std](https://github.com/foundry-rs/forge-std) | Foundry tests and scripts |
| [LayerZero v2](https://github.com/LayerZero-Labs/LayerZero-v2) (`@layerzerolabs/oapp-evm`, `lz-evm-protocol-v2`, `lz-evm-messagelib-v2`, `lz-evm-v1-0.7`, `oft-evm`, `test-devtools-evm-foundry`) | Cross-chain tips (OApp) and their tests |
| [solidity-bytes-utils](https://github.com/GNSPS/solidity-bytes-utils) | Required by the LayerZero packages |
| [Envio Indexer (HyperIndex)](https://envio.dev) | Turns contract events into the app's data |
| [viem](https://viem.sh) | Chain reads and writes |
| [permissionless](https://docs.pimlico.io/permissionless) | Kernel smart accounts and user operations |
| [Privy](https://privy.io) (`@privy-io/react-auth`, `@privy-io/node`) | Email sign-in and embedded signers |
| [Next.js](https://nextjs.org), [React](https://react.dev) | Web app |
| [Tailwind CSS](https://tailwindcss.com), [Radix UI](https://www.radix-ui.com), class-variance-authority, clsx, tailwind-merge | UI |
| [GSAP](https://gsap.com) | Landing page motion |
| [lucide-react](https://lucide.dev), [simple-icons](https://simpleicons.org) | Icons |
| [Geist](https://vercel.com/font) | Typeface |
| [uqr](https://github.com/unjs/uqr) | QR code on the stream overlay |
| [zod](https://zod.dev) | Input validation |
| [sharp](https://sharp.pixelplumbing.com) | Image processing for the mascot assets |
| [Vitest](https://vitest.dev), [TypeScript](https://www.typescriptlang.org) | Tests and types |

Services and on-chain infrastructure:

- [Monad testnet](https://monad.xyz) and its public RPC
- [Pimlico](https://pimlico.io) bundler and paymaster (sponsored gas)
- [Privy](https://privy.io) authentication
- [LayerZero v2](https://layerzero.network) endpoints and DVN
- [Chainlink](https://chain.link) ETH/USD price feed on Sepolia
- [Envio Indexer (HyperIndex)](https://envio.dev) and a QuickNode RPC for indexing

### License

[MIT](LICENSE)

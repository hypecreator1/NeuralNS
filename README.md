# neurons_registry — on-chain `.agent` namespace (native Solana, no Anchor)

A real, minimal Solana program. A name is a PDA `["name", sha256(name)]` storing
**owner / resolver / expiry / name** on chain. No simulation — forward resolution
is "derive the PDA and read it"; the off-chain indexer reads these accounts with
`getProgramAccounts` for reverse/discover.

## Live on Solana mainnet-beta
- **Program:** [`7DFyauedGVDRHGooFB5bQjVEApEgNxie2jEsWsKuR5J6`](https://explorer.solana.com/address/7DFyauedGVDRHGooFB5bQjVEApEgNxie2jEsWsKuR5J6) (BPFLoaderUpgradeable)
- **First name registered:** `neuralns.agent` → PDA [`CwdjswFqr6nZcuCyC4JMWgBFMr9P1dEJrdwYibsDPpCy`](https://explorer.solana.com/address/CwdjswFqr6nZcuCyC4JMWgBFMr9P1dEJrdwYibsDPpCy)
- **Deploy tx:** [`2DY3Srn…GKqFc`](https://explorer.solana.com/tx/2DY3SrnUmXmiSTf2DBvAZMujrf2DveBiCqgy6JGAajNvGc31PBJ6jphTt7MJB4prhErTVndqZxgFR7nuPGdGKqFc)
- **Register tx:** [`3DJYYgu…MZSef`](https://explorer.solana.com/tx/3DJYYgurmJ7CNoG8r33tjmVizwyAug1EQQffVhxZct2DDPKrqD26esoeoPz3zBycDNv6dvxvyK4ADHLwv4dMZSef)

Verify it yourself: `node verify.mjs https://api.mainnet-beta.solana.com 7DFyauedGVDRHGooFB5bQjVEApEgNxie2jEsWsKuR5J6 <your-keypair.json> <name>.agent`

### Instructions
| ix | accounts | effect |
|----|----------|--------|
| `Register { name, resolver, years }` | payer(s,w), record(w,pda), treasury(w), system | create PDA, pay fee, set owner/resolver/expiry |
| `UpdateResolver { resolver }` | owner(s), record(w) | repoint resolution |
| `Transfer { new_owner }` | owner(s), record(w) | change owner |
| `Renew { years }` | payer(s,w), record(w), treasury(w), system | extend expiry |

### Build & deploy (on the server)
```bash
# 1. set program id + treasury (uses your generated keypair / project wallet)
bash scripts/set-config.sh <PROGRAM_ID> <TREASURY_PUBKEY>

# 2. build the SBF binary
cargo build-sbf            # -> target/deploy/neurons_registry.so

# 3a. DEVNET (free) — verify first
solana config set -u devnet
solana airdrop 2
solana program deploy target/deploy/neurons_registry.so

# 3b. MAINNET (when verified) — funded deploy keypair (~1-2 SOL)
solana config set -u mainnet-beta
solana program deploy target/deploy/neurons_registry.so
```

Config (fee, treasury, program id) lives at the top of `src/lib.rs`.
Default fee: **0.05 SOL / year**. Account rent per name: ~0.0016 SOL.

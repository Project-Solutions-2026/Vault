# Vault

A desktop crypto wallet where your keys never leave your computer.

Vault holds Bitcoin, Litecoin, Dogecoin, Ethereum (with USDT and USDC) and Solana. Your keys are made on your computer from one recovery phrase, locked with a password only you know, and never sent anywhere. It runs on Windows and Linux.

Vault is free and open source under the [MIT licence](LICENSE). Every line of it is in this repository, so you can read it, check it and build it yourself before you trust it with money.

Version 1.0 is a beta. Expect a few rough edges, and if something seems off, say so in [Discussions](../../discussions).

[Download](../../releases/latest) · [Discussions](../../discussions) · [Build it yourself](#build-it-yourself)

## Contents

- [Videos](#videos)
- [What it does](#what-it-does)
- [How your keys are kept safe](#how-your-keys-are-kept-safe)
- [What Vault sends over the internet](#what-vault-sends-over-the-internet)
- [Download and install](#download-and-install)
- [Check your download](#check-your-download)
- [Moving from Solutions Hub](#moving-from-solutions-hub)
- [Build it yourself](#build-it-yourself)
- [What's in this repository](#whats-in-this-repository)
- [Known limitations](#known-limitations)
- [Support the project](#support-the-project)
- [Feedback](#feedback)
- [Version history](#version-history)

## Videos

Promo (56 s):

https://github.com/user-attachments/assets/68805607-b9b0-4de7-9a28-cac8572168e2

How to use it (1 min 24 s). It covers installing, creating a wallet, restoring one (including from Solutions Hub), receiving, sending with a QR picture, settings, locking and updates:

https://github.com/user-attachments/assets/69a1854c-786d-4747-8e84-566a1e6c77ad

If you'd rather download them: [promo](media/vault-promo.mp4?raw=true), [how-to](media/vault-how-to.mp4?raw=true).

## What it does

- Create a new wallet with a 12 or 24 word recovery phrase, or restore one you already have, typed as words or as BIP39 numbers.
- Receive with an address and QR code. For Bitcoin, Litecoin and Dogecoin you can get a new address whenever you like, so your payments aren't all linked to one address.
- Send by pasting an address or opening a picture of a QR code. You see the fee and the total before anything is sent, and every send needs your Vault password.
- See your balance and history for each coin.
- Show or save your recovery phrase, as words or BIP39 numbers.
- Use your own node for any coin instead of the public servers.
- Try everything on test networks, with coins that have no value.

Your phrase works the same as in Electrum, Exodus, Trezor, MetaMask and Phantom. Vault uses these standard paths:

| Coin | Path | Address type |
|---|---|---|
| Bitcoin | m/84'/0'/0' | Native SegWit (bc1q...) |
| Litecoin | m/84'/2'/0' | Native SegWit (ltc1q...) |
| Dogecoin | m/44'/3'/0' | Legacy (D...) |
| Ethereum, USDT, USDC | m/44'/60'/0'/0/0 | 0x... |
| Solana | m/44'/501'/0'/0' | Base58 |

## How your keys are kept safe

- **Made on your computer.** The recovery phrase is generated from your operating system's secure random number source. Every key comes from that phrase, on your computer.
- **Locked with your password.** The wallet file is encrypted with AES-256-GCM. The key comes from your Vault password through Argon2id (64 MiB of memory, 3 passes), so guessing passwords is slow even on fast hardware. Nothing in the file can be read without the password.
- **Only in memory while open.** Once you unlock Vault, the wallet is kept in memory until you lock it or close Vault. It locks by itself after 10 minutes without use. Secret values are wiped from memory when they're no longer needed.
- **Every send needs the password again**, and so does showing or saving your recovery phrase.
- **Signed on your computer.** Payments are built and signed locally. Only the finished, signed payment is sent to the network.
- **No accounts, no tracking.** There's no sign-up, no analytics and no Project Solutions server. Vault never sends your phrase, your keys or your password anywhere.

On Linux, the wallet file can only be read by your own user account. Where it's kept:

- Windows: `%APPDATA%\com.projectsolutions.vault\wallet\vault.bin`
- Linux: `~/.local/share/com.projectsolutions.vault/wallet/vault.bin`

**If you lose your recovery phrase and forget your password, nobody can get your coins back.** Write the phrase on paper, keep it offline, and never type it into a website or share it with anyone, including anyone claiming to be from Project Solutions.

## What Vault sends over the internet

To show balances and send payments, Vault asks public servers about your addresses. By default those are:

| Coin | Default server |
|---|---|
| Bitcoin | mempool.space |
| Litecoin | litecoinspace.org |
| Dogecoin | BlockCypher |
| Ethereum, USDT, USDC | publicnode.com |
| Solana | Solana's public RPC |

Those servers can see your addresses and your IP address. They can't see your keys, and they can't spend your coins. If you'd rather keep your addresses private, run your own node and set it in **Settings, Servers**.

The only other connection Vault makes is to GitHub, and only when you press **Check now** under Updates.

## Download and install

Download from [Releases](../../releases/latest):

- **Windows 10 and 11:** `Vault_1.0.2_x64-setup.exe`. Windows may say "Windows protected your PC" because the installer isn't signed with a paid certificate. Click **More info**, then **Run anyway**.
- **Ubuntu, Mint, Debian:** `Vault_1.0.2_amd64.deb`
- **Other Linux:** `Vault_1.0.2_amd64.AppImage`. Make it executable, then run it.

Vault never updates by itself. Open **Updates** and press **Check now** when you want to look. Every version is checked against the Project Solutions signature before it runs, and you can go back to an earlier one.

## Check your download

Each release has a `SHA256SUMS.txt` with the checksum of every file. To check yours:

- Windows: `certutil -hashfile Vault_1.0.2_x64-setup.exe SHA256`
- Linux: `sha256sum Vault_1.0.2_amd64.deb`

The result should match the line in `SHA256SUMS.txt`.

Each file also has a `.sig` signature made with the Project Solutions key. The public half is in [signing/project-solutions.key.pub](signing/project-solutions.key.pub). The same key signs Solutions Hub.

## Moving from Solutions Hub

Vault used to be part of [Solutions Hub](https://github.com/Project-Solutions-2026/Solutions-Hub). It's now its own app, so its code can be public on its own and checked by anyone.

1. In Solutions Hub, open Vault and show your recovery phrase if you don't already have it written down.
2. Install this Vault, choose **Restore a wallet**, and type the phrase.
3. Your addresses and coins are the same as before. Your coins were never in Solutions Hub, they're on the blockchain, so nothing needs to be moved or sent.

## Build it yourself

You don't have to build Vault to use it. The installers on the [Releases](../../releases) page are ready to go. Building it yourself is for anyone who'd rather not take a downloaded installer on trust: read the code here, build your own copy from it, and you know exactly what's running on your computer.

You need [Rust](https://rustup.rs) and the [Tauri CLI](https://v2.tauri.app/start/prerequisites/) (`cargo install tauri-cli --version "^2" --locked`). On Linux you also need the WebKitGTK packages Tauri lists for your distribution.

```
cd app/src-tauri
cargo tauri build
```

The installers end up in `app/src-tauri/target/release/bundle`.

On Windows there's an easier way. Once Rust and the Tauri CLI are installed, double-click `build-windows.bat`. It runs the same build command, saves a log to `build-log.txt` if anything goes wrong, and puts the finished installer in a `builds` folder. It's a short script, so you can open it in Notepad and check what it does before running it. It only builds the app. It doesn't install anything or go online except to download the code libraries the build needs.

Debug builds have some extra checks you can run from the command line:

- `vault --wallet-test` prints the addresses for the standard test phrase (`abandon` x11 + `about`), so you can compare them with other wallets.
- `vault --wallet-sign-test` and `vault --wallet-chain-test` sign made-up payments so the signatures can be checked with other tools.

## What's in this repository

| Path | What it is |
|---|---|
| `app/src-tauri/src/wallet/` | The wallet: keys, addresses, building and signing payments, the encrypted file, reading QR codes |
| `app/src-tauri/src/updates.rs` | Checking and installing signed updates |
| `app/src-tauri/src/main.rs` | Starts the app |
| `app/ui/` | The window: plain HTML, CSS and JavaScript |
| `build-windows.bat` | Builds the Windows installer for you, see [Build it yourself](#build-it-yourself) |
| `signing/project-solutions.key.pub` | The public key that checks release signatures |
| `versions.json`, `versions.json.sig` | The signed list of versions that Updates reads |
| [Releases](../../releases) | The installers |

## Known limitations

- Vault hasn't been independently audited yet.
- Only one account per coin, and only the address types listed above.
- Ethereum and Solana history only shows sends made from this Vault, because the public servers don't list history for free.
- Fees for Bitcoin, Litecoin and Dogecoin come from the server you use. Check them on the review screen before you confirm.
- No hardware wallet support yet.

## Support the project

Vault is free, with no ads and no tracking. If you'd like to help keep it going, you can [donate in Bitcoin](https://github.com/Project-Solutions-2026/.github/blob/main/DONATE.md). It's always optional, and nothing is locked behind paying.

## Feedback

Questions, ideas and bug reports are welcome in [Discussions](../../discussions). Please never post your recovery phrase, password or anything from your wallet anywhere public. Nobody from Project Solutions will ever ask for them.

If you find a security problem, please report it privately with the **Report a vulnerability** button under this repository's **Security** tab.

## Version history

**A note on this repository:** the previous repository was deleted and this one was started fresh in December 2026. We couldn't find an earlier commit that was still in a good state to go back to, and later changes kept causing bugs we couldn't fix. The older releases went with it, so only the newest version is available to download. It includes everything listed below.

### 1.0.2 (beta)

- Minor bug fixes.

### 1.0.1 (beta)

- Minor bug fixes.

### 1.0 (beta)

- The first release of Vault as its own app, with its code public under the MIT licence.
- Everything Vault did in Solutions Hub: create or restore a wallet, receive, send with a QR picture, balances and history, your own nodes and test networks.
- Its own window and its own signed updates.
- The wallet file can only be read by your own user account on Linux.

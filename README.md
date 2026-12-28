# CC Switch Plus

Additions for [CC Switch](https://github.com/farion1231/cc-switch) (MIT), kept outside its code. Unofficial build for Windows x64.

## What it adds

- **Use now**: one badge on the account to work with next, on the Accounts page, on the provider card and in the tray panel. The week that would expire unused goes first. The five-hour window only says whether an account can be used now. When every account is used up, the first one back is named.
- **Background limits**: accounts that are not in use are read one by one, about every 30 minutes. Only with two or more accounts of a service, and only while "Query quota automatically" is on.
- **Free Claude profiles** in the Claude group, with their last limits and an Open button.
- **The Antigravity account in use**, also when it was not added to CC Switch.
- **Reset early**: a note for a day when a weekly limit came back before its time.

It never switches accounts by itself, sends no prompts and changes no sign-ins. `plus.json` in the CC Switch folder holds account ids, percentages and times.

## How it stays compatible

- `overlay/` only adds files. `apply.mjs` adds five lines at three places in `src-tauri/src/lib.rs`. If a place is missing, it stops.
- The interface uses wrappers (`overlay/plus-wrap.ts`) around three modules. TypeScript checks them against every new version.
- `release.yml` looks for a new CC Switch every six hours, puts the additions in, tests, builds and releases. If anything fails, nothing is released and the installed app stays as it is.

## Build it here

```powershell
git clone --depth 1 --branch v4.0.64 https://github.com/farion1231/cc-switch app
node apply.mjs app
cd app
pnpm install --frozen-lockfile
pnpm tauri build --config src-tauri/plus.conf.json --bundles msi
```

A build made this way has no update address. The installer replaces the original CC Switch and uses the same data. To go back, install the original one of the same or a newer version.

## Release setup

1. `pnpm tauri signer generate`. Keep the private key and its password outside the repository, with a backup. Without it, installed apps cannot be updated any more.
2. Repository secrets `PLUS_SIGNING_KEY` and `PLUS_SIGNING_PASSWORD`, repository variable `PLUS_PUBKEY`.
3. Start the Release workflow once by hand.

## Tests

`node --test test.mjs` here. Inside a prepared checkout: `pnpm exec vitest run --workspace vitest.plus.workspace.ts tests/plus/plus.test.tsx` and `cargo test --lib plus::`.

# CC Switch Plus

Additions for [CC Switch](https://github.com/farion1231/cc-switch) (MIT), kept outside its code. Unofficial build for Windows x64.

## What it adds

- **Use now**: one badge on the account to work with next, on the Accounts page, on the provider card and in the tray panel. Nothing to do: the account in use just says "In use".
  1. Stay with the account in use while it has enough left for a task (15% of a five-hour window).
  2. Then the one that loses the most by waiting: what is left of its week, spread over the time until the week ends.
  3. When all are used up, the one that is back first, with the time.
- **Background limits**: all accounts are read one by one, about every 30 minutes, the one in use every 10. Only with two or more accounts of a service, and only while "Query quota automatically" is on.
- **Announced resets**: the next and the last one, below the name of a service and, while one is on its way, in the tray panel. "Next reset by Wed 9:00 AM", or that none is announced yet. "Last reset Tue 12:29 AM, seen on your accounts" as soon as your own accounts show it. A time comes from the post. If a post only names a day, the end of that day counts, nothing else is guessed. The wording is in the tooltip, the post and the source are one click away. After a reset all accounts are read again at once.
- **More usage**: "Up to 2x usage until Jan 4, 1:00 AM" while a service gives more than usual, if the list names how much and until when.
- **Free Claude profiles** in the Claude group, with their last limits and an Open button.
- **The Antigravity account in use**, also when it was not added to CC Switch.
- **Reset early**: a note on an account, for a day, when its weekly limit came back before its time without an announcement.

It never switches accounts by itself, sends no prompts and changes no sign-ins. `plus.json` in the CC Switch folder holds CC Switch's account ids, percentages, times and the public posts. For Antigravity the id contains the e-mail address.

Announced resets come from [tokenusage.dev](https://tokenusage.dev/resets) (Codex), [tibosay.com](https://tibosay.com/) (Codex, also replies) and [claude-resets.com](https://claude-resets.com/) (all three services, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), asked every 15 minutes, or after two when one did not answer. The wording of a post comes from X's public embed service. The requests carry nothing about you or your accounts, and none are made while "Query quota automatically" is off.

## How it stays compatible

- `overlay/` only adds files. `apply.mjs` adds five lines at three places in `src-tauri/src/lib.rs`. If a place is missing, it stops.
- The interface uses wrappers (`overlay/plus-wrap.ts`) around three modules. TypeScript checks them against every new version.
- `release.yml` looks for a new CC Switch every six hours, puts the additions in, tests, builds and releases. If anything fails, nothing is released and the installed app stays as it is.

## Build it here

```powershell
git clone --depth 1 --branch v4.0.65 https://github.com/farion1231/cc-switch app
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

`node --test test.mjs` here. Inside a prepared checkout: `pnpm exec vitest run --workspace vitest.plus.workspace.ts tests/plus/plus.test.tsx` and `cargo test --lib -- plus:: mode::current`. The last one is the rule of CC Switch about how the provider in use is read.

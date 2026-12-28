#!/usr/bin/env node
// Puts CC Switch Plus into a clean checkout of CC Switch.
//   node apply.mjs <checkout> [--revision n] [--repo owner/name --pubkey text]
//
// Files are only added. The single changed file is src-tauri/src/lib.rs, by three lines. When
// a place for one of them is missing or not unique, nothing is written and the exit code is 1.
import { cpSync, existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const here = path.dirname(fileURLToPath(import.meta.url));

export const LINES = [
  { after: "mod tray;\n", add: "mod plus;\n" },
  {
    after: ".invoke_handler(tauri::generate_handler![\n",
    add: "            plus::plus_state,\n            plus::plus_free_profiles,\n            plus::plus_open_free_profile,\n",
  },
  { after: "app.manage(app_state);\n", add: "            plus::start(app.handle().clone());\n" },
];

export function connect(source) {
  const newline = source.includes("\r\n") ? "\r\n" : "\n";
  let text = source.replaceAll("\r\n", "\n");
  for (const { after, add } of LINES) {
    const found = text.split(after).length - 1;
    if (found !== 1) {
      throw new Error(`lib.rs: expected "${after.trim()}" once, found it ${found} times`);
    }
    text = text.replace(after, () => after + add);
  }
  return text.replaceAll("\n", newline);
}

function files(folder, base = folder) {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(folder, entry.name);
    return entry.isDirectory() ? files(full, base) : [path.relative(base, full)];
  });
}

export function buildConfig({ version, revision = 0, repo, pubkey }) {
  return {
    // "+n" marks a newer build of the additions for the same CC Switch.
    version: revision > 0 ? `${version}+${revision}` : version,
    build: { beforeBuildCommand: "pnpm exec vite build --config vite.plus.config.ts" },
    // The installer is signed later, by a job that runs none of the code built here.
    bundle: { createUpdaterArtifacts: false },
    plugins: {
      updater: {
        // The original's own updates would replace the additions, so they never apply here.
        endpoints: [
          repo
            ? `https://github.com/${repo}/releases/latest/download/latest.json`
            : "https://updates.invalid/latest.json",
        ],
        ...(pubkey ? { pubkey } : {}),
      },
    },
  };
}

export function apply(target, options = {}) {
  const overlay = path.join(here, "overlay");
  const added = files(overlay);
  const taken = added.filter((file) => existsSync(path.join(target, file)));
  if (taken.length > 0) throw new Error(`Already there: ${taken.join(", ")}`);
  const { version } = JSON.parse(readFileSync(path.join(target, "package.json"), "utf8"));
  const lib = path.join(target, "src-tauri/src/lib.rs");
  const connected = connect(readFileSync(lib, "utf8"));
  const config = buildConfig({ version, ...options });

  cpSync(overlay, target, { recursive: true });
  writeFileSync(lib, connected);
  writeFileSync(
    path.join(target, "src-tauri/plus.conf.json"),
    `${JSON.stringify(config, null, 2)}\n`,
  );
  return config.version;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      revision: { type: "string", default: "0" },
      repo: { type: "string" },
      pubkey: { type: "string" },
    },
  });
  try {
    if (positionals.length !== 1) throw new Error("Usage: node apply.mjs <checkout>");
    if (Boolean(values.repo) !== Boolean(values.pubkey)) {
      throw new Error("--repo and --pubkey belong together");
    }
    const version = apply(path.resolve(positionals[0]), {
      revision: Number(values.revision),
      repo: values.repo,
      pubkey: values.pubkey,
    });
    console.log(`CC Switch Plus is in, version ${version}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}

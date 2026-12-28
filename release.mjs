#!/usr/bin/env node
// Small steps of the release workflow, kept here so they can be tested.
//   node release.mjs plan <upstream tag> <event>     own release tags on stdin, one per line
//   node release.mjs manifest <tag> <version> <repo> <installer> <signature file>
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

/** What to build: a new CC Switch once, or the same one again when the additions changed. */
export function plan(upstream, tags, event) {
  const version = /^v(\d+\.\d+\.\d+)$/.exec(upstream)?.[1];
  if (!version) throw new Error(`Not a release version: ${upstream}`);
  const built = tags
    .map((tag) => (tag === upstream ? 0 : Number(tag.split(`${upstream}-plus.`)[1] ?? NaN)))
    .filter(Number.isInteger);
  if (built.length > 0 && event === "schedule") return { build: false };
  const revision = built.length > 0 ? Math.max(...built) + 1 : 0;
  return {
    build: true,
    upstream,
    revision,
    tag: revision > 0 ? `${upstream}-plus.${revision}` : upstream,
    version: revision > 0 ? `${version}+${revision}` : version,
  };
}

export function manifest(tag, version, repo, installer, signature, date = new Date()) {
  if (!signature.trim()) throw new Error("The signature is empty");
  return {
    version,
    notes: `CC Switch ${version.split("+")[0]} with the Plus additions`,
    pub_date: date.toISOString(),
    platforms: {
      "windows-x86_64": {
        signature: signature.trim(),
        url: `https://github.com/${repo}/releases/download/${tag}/${path.basename(installer)}`,
      },
    },
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [step, ...args] = process.argv.slice(2);
  if (step === "plan") {
    const tags = readFileSync(0, "utf8").split(/\s+/).filter(Boolean);
    for (const [name, value] of Object.entries(plan(args[0], tags, args[1]))) {
      console.log(`${name}=${value}`);
    }
  } else if (step === "manifest") {
    const [tag, version, repo, installer, signature] = args;
    const text = readFileSync(signature, "utf8");
    console.log(JSON.stringify(manifest(tag, version, repo, installer, text), null, 2));
  } else {
    console.error("Unknown step");
    process.exitCode = 1;
  }
}

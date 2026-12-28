// node --test test.mjs
import assert from "node:assert/strict";
import { test } from "node:test";
import { buildConfig, connect } from "./apply.mjs";
import { manifest, plan } from "./release.mjs";

const LIB = `mod tray;
fn run() {
            app.manage(app_state);
        .invoke_handler(tauri::generate_handler![
            commands::get_providers,
        ])
}
`;

test("connects the module, the commands and the start", () => {
  const text = connect(LIB);
  assert.match(text, /mod tray;\nmod plus;\n/);
  assert.match(text, /generate_handler!\[\n +plus::plus_state,\n/);
  assert.match(text, /manage\(app_state\);\n +plus::start\(app\.handle\(\)\.clone\(\)\);/);
  assert.equal(connect(LIB.replaceAll("\n", "\r\n")), text.replaceAll("\n", "\r\n"));
});

test("stops when a place is missing or not unique", () => {
  assert.throws(() => connect(LIB.replace("mod tray;", "mod panel;")), /found it 0 times/);
  assert.throws(() => connect(LIB + "            app.manage(app_state);\n"), /found it 2 times/);
});

test("never points to the updates of the original", () => {
  for (const options of [{}, { repo: "me/plus", pubkey: "key" }]) {
    const config = JSON.stringify(buildConfig({ version: "4.0.64", ...options }));
    assert.doesNotMatch(config, /farion1231|dl\.ccswitch\.io/);
  }
});

test("builds each CC Switch once and newer additions on top", () => {
  assert.deepEqual(plan("v4.0.65", ["v4.0.64"], "schedule"), {
    build: true, upstream: "v4.0.65", revision: 0, tag: "v4.0.65", version: "4.0.65",
  });
  assert.deepEqual(plan("v4.0.65", ["v4.0.65"], "schedule"), { build: false });
  const again = plan("v4.0.65", ["v4.0.65", "v4.0.65-plus.1", "v4.0.6-plus.9"], "push");
  assert.equal(again.tag, "v4.0.65-plus.2");
  assert.equal(again.version, "4.0.65+2");
  assert.throws(() => plan("v5.0.0-beta.1", [], "schedule"));
});

test("the manifest needs a signature", () => {
  const good = manifest("v1.0.0", "1.0.0", "me/plus", "out/a.msi", "sig\n");
  assert.equal(good.platforms["windows-x86_64"].signature, "sig");
  assert.equal(
    good.platforms["windows-x86_64"].url,
    "https://github.com/me/plus/releases/download/v1.0.0/a.msi",
  );
  assert.throws(() => manifest("v1.0.0", "1.0.0", "me/plus", "a.msi", " "));
});

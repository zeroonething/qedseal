#!/usr/bin/env node
// Runs the prebuilt QEDseal binary for this platform, installed by npm as one
// of the optional @qedseal/cli-* packages.
"use strict";
const { spawnSync } = require("node:child_process");
const path = require("node:path");

const key = `${process.platform}-${process.arch}`;
const exe = process.platform === "win32" ? "qedseal.exe" : "qedseal";
let binary;
try {
  binary = path.join(path.dirname(require.resolve(`@qedseal/cli-${key}/package.json`)), "bin", exe);
} catch {
  console.error(
    `qedseal: no prebuilt binary for ${key}. Supported: darwin-arm64, darwin-x64, linux-x64, linux-arm64, win32-x64.\n` +
      "Install from source instead: cargo install qedseal",
  );
  process.exit(3);
}
const r = spawnSync(binary, process.argv.slice(2), { stdio: "inherit" });
if (r.error) {
  console.error(`qedseal: could not run ${binary}: ${r.error.message}`);
  process.exit(3);
}
process.exit(r.status === null ? 3 : r.status);

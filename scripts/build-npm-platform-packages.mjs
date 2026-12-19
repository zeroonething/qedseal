#!/usr/bin/env node
// Builds one npm package per platform from the release binaries.
//   node scripts/build-npm-platform-packages.mjs <bins-dir> <out-dir>
// <bins-dir> holds bin-<platform>/<exe> (the release workflow's artifacts).
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const [binsDir, outDir] = process.argv.slice(2);
if (!binsDir || !outDir) {
  console.error("usage: build-npm-platform-packages.mjs <bins-dir> <out-dir>");
  process.exit(2);
}
const platforms = JSON.parse(readFileSync(path.join(root, "npm/platforms.json"), "utf8"));
const wrapper = JSON.parse(readFileSync(path.join(root, "npm/qedseal/package.json"), "utf8"));
const version = wrapper.version;
let missing = 0;
for (const [key, p] of Object.entries(platforms)) {
  const src = path.join(binsDir, `bin-${key}`, p.exe);
  if (!existsSync(src)) {
    console.error(`missing binary for ${key}: ${src}`);
    missing++;
    continue;
  }
  const dir = path.join(outDir, `cli-${key}`);
  mkdirSync(path.join(dir, "bin"), { recursive: true });
  copyFileSync(src, path.join(dir, "bin", p.exe));
  chmodSync(path.join(dir, "bin", p.exe), 0o755);
  const pkg = {
    name: `@qedseal/cli-${key}`,
    version,
    description: `The QEDseal binary for ${key}. Install \`qedseal\` instead; it picks this package for you.`,
    license: wrapper.license,
    homepage: wrapper.homepage,
    repository: { ...wrapper.repository, directory: "npm/qedseal" },
    os: [p.os],
    cpu: [p.cpu],
    files: ["bin"],
    preferUnplugged: true,
    publishConfig: { access: "public", provenance: true },
  };
  writeFileSync(path.join(dir, "package.json"), JSON.stringify(pkg, null, 2) + "\n");
  writeFileSync(path.join(dir, "README.md"), `# ${pkg.name}\n\n${pkg.description}\n`);
  console.log(`built ${pkg.name}@${version}`);
}
if (missing) process.exit(1);

#!/usr/bin/env node
// The adapter process: newline-delimited JSON requests on stdin, responses on
// stdout, logs on stderr. See docs/adapter-protocol.md.

import { createInterface } from "node:readline";
import { handleLine } from "./protocol.js";

// stdout carries protocol responses only. Anything a dependency logs goes to stderr.
console.log = console.error;
console.info = console.error;
console.debug = console.error;

function write(obj: unknown): Promise<void> {
  return new Promise((resolve) => {
    process.stdout.write(JSON.stringify(obj) + "\n", () => resolve());
  });
}

async function main(): Promise<void> {
  const rl = createInterface({ input: process.stdin, crlfDelay: Infinity, terminal: false });
  // One request at a time: the loop does not read the next line until this one is answered.
  for await (const line of rl) {
    if (line.trim() === "") continue;
    const { response, shutdown } = await handleLine(line);
    await write(response);
    if (shutdown) {
      rl.close();
      process.exit(0);
    }
  }
  // stdin closed.
  process.exit(0);
}

main().catch((e: unknown) => {
  process.stderr.write(`qedseal-adapter-typescript: ${e instanceof Error ? (e.stack ?? e.message) : String(e)}\n`);
  process.exit(1);
});

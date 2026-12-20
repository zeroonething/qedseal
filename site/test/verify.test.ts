// The browser verifier on the shared vectors (site/test/vectors), which
// crates/qedseal/tests/vectors.rs also runs through the Rust verifier.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { identityMatches, verifyReceipt, SCT_DETAIL } from "../src/verify/verify.ts";
import type { VerifyResult } from "../src/verify/verify.ts";
import { pae } from "../src/verify/dsse.ts";
import { ecdsaDerToRaw } from "../src/verify/der.ts";
import { rootFromInclusionProof, leafHash, parseCheckpoint } from "../src/verify/rekor.ts";
import { base64Decode, base64Encode, hex, sha256 } from "../src/verify/x509.ts";

const VECTORS = fileURLToPath(new URL("./vectors/", import.meta.url));
const NOW = new Date("2026-12-21T00:00:00Z");

interface Expected {
  valid: boolean;
  checks: Record<string, string>;
  rustArea?: string;
}

const expected: { vectors: Record<string, Expected> } = JSON.parse(
  await readFile(join(VECTORS, "expected.json"), "utf8"),
);

async function readJson(path: string): Promise<unknown | null> {
  try {
    return JSON.parse(await readFile(path, "utf8"));
  } catch (e: any) {
    if (e?.code === "ENOENT") return null;
    throw e;
  }
}

function fetcher(name: string) {
  return async (path: string): Promise<Uint8Array | null> => {
    if (path.split("/").some((p) => p === ".." || p === "")) return null;
    try {
      return new Uint8Array(await readFile(join(VECTORS, name, "files", path)));
    } catch {
      return null;
    }
  };
}

async function load(name: string): Promise<{ receipt: any; config: any }> {
  return {
    receipt: await readJson(join(VECTORS, name, "receipt.json")),
    config: await readJson(join(VECTORS, name, "config.json")),
  };
}

async function check(name: string, override?: { receipt?: any; config?: any }): Promise<VerifyResult> {
  const v = await load(name);
  return verifyReceipt({
    receipt: override?.receipt ?? v.receipt,
    config: override && "config" in override ? override.config : v.config,
    fetchFile: fetcher(name),
    now: NOW,
  });
}

const statuses = (r: VerifyResult) => Object.fromEntries(r.checks.map((c) => [c.id, c.status]));
const failing = (r: VerifyResult) => r.checks.filter((c) => c.status === "fail").map((c) => c.id);

for (const [name, want] of Object.entries(expected.vectors)) {
  test(`vector ${name}: ${want.valid ? "passes" : `fails ${Object.keys(want.checks).filter((k) => want.checks[k] === "fail").join(", ")}`}`, async () => {
    const r = await check(name);
    assert.deepEqual(statuses(r), want.checks, JSON.stringify(r.checks, null, 2));
    assert.equal(r.valid, want.valid);
    if (want.rustArea) assert.ok(failing(r).includes(want.rustArea), `the Rust area ${want.rustArea} must fail here too`);
    for (const c of r.checks) {
      assert.ok(c.label.length > 0 && c.detail.length > 0, `${c.id} has a label and a detail`);
      assert.ok(!/^verified$/i.test(c.label), "labels say what was checked");
    }
    assert.ok(r.statement, "the statement is returned");
  });
}

test("acceptance: untouched receipts pass, each tampering names its failing check", async () => {
  for (const name of ["local", "sigstore-ts", "sigstore-py"]) assert.equal((await check(name)).valid, true, name);
  const cases: [string, string][] = [
    ["local-payload-byte", "signature"],
    ["sigstore-payload-byte", "signature"],
    ["local-other-key", "trusted-signer"],
    ["sigstore-identity-untrusted", "identity"],
    ["local-subject-differs", "subjects"],
    ["sigstore-subject-differs", "subjects"],
    ["sigstore-rekor-proof", "rekor-inclusion"],
  ];
  for (const [name, id] of cases) {
    const r = await check(name);
    assert.equal(r.valid, false, name);
    assert.ok(failing(r).includes(id), `${name} fails ${id}: ${JSON.stringify(failing(r))}`);
  }
});

test("sigstore receipts report the SCT as not checked in the browser, and the certificate identity as signer", async () => {
  const r = await check("sigstore-ts");
  const sct = r.checks.find((c) => c.id === "sct")!;
  assert.equal(sct.status, "not-checked");
  assert.equal(sct.detail, SCT_DETAIL);
  assert.equal(r.signer, "https://github.com/zeroonething/qedseal-demo/.github/workflows/qedseal.yml@refs/pull/4/merge");
  assert.ok(!r.checks.some((c) => c.id === "trusted-signer"));
  const l = await check("local");
  assert.match(l.signer, /^ed25519:[0-9a-f]{16}$/);
  for (const id of ["certificate-chain", "identity", "rekor-inclusion", "envelope-match", "sct"]) {
    assert.ok(!l.checks.some((c) => c.id === id), `${id} does not apply to local keys`);
  }
});

test("in-memory tampering is caught by the right check", async () => {
  const base = await load("sigstore-ts");
  // A signature byte flipped in both envelopes: the DSSE signature fails.
  const r1 = structuredClone(base.receipt);
  const sig = base64Decode(r1.envelope.signatures[0].sig);
  sig[sig.length - 1] = sig[sig.length - 1]! ^ 1;
  r1.envelope.signatures[0].sig = base64Encode(sig);
  r1.signer.sigstoreBundle.dsseEnvelope.signatures[0].sig = r1.envelope.signatures[0].sig;
  const out1 = await check("sigstore-ts", { receipt: r1 });
  assert.equal(statuses(out1).signature, "fail");
  assert.equal(statuses(out1)["rekor-inclusion"], "fail", "Rekor recorded the original signature");

  // The receipt claims another identity than its certificate.
  const r2 = structuredClone(base.receipt);
  r2.signer.identity = "https://github.com/zeroonething/qedseal-demo/.github/workflows/qedseal.yml@refs/heads/evil";
  assert.deepEqual(failing(await check("sigstore-ts", { receipt: r2 })), ["identity"]);

  // Signed long before the certificate was valid: the chain check fails.
  const r3 = structuredClone(base.receipt);
  r3.signer.sigstoreBundle.verificationMaterial.tlogEntries[0].integratedTime = "1700000000";
  const f3 = failing(await check("sigstore-ts", { receipt: r3 }));
  assert.ok(f3.includes("certificate-chain") && f3.includes("rekor-inclusion"), JSON.stringify(f3));

  // The checkpoint's signature damaged: rekor-inclusion fails.
  const r4 = structuredClone(base.receipt);
  const cp = r4.signer.sigstoreBundle.verificationMaterial.tlogEntries[0].inclusionProof.checkpoint;
  cp.envelope = cp.envelope.replace(/\u2014 (\S+) (\S+)\n/, (_m: string, n: string, s: string) => {
    const b = base64Decode(s);
    b[b.length - 2] = b[b.length - 2]! ^ 1;
    return `\u2014 ${n} ${base64Encode(b)}\n`;
  });
  assert.deepEqual(failing(await check("sigstore-ts", { receipt: r4 })), ["rekor-inclusion"]);

  // No config at the commit: nobody is trusted.
  assert.deepEqual(failing(await check("sigstore-ts", { config: null })), ["identity"]);
  assert.deepEqual(failing(await check("local", { config: null })), ["trusted-signer"]);

  // A local receipt whose embedded key is not the trusted key with its keyid.
  const l = await load("local");
  const other = (await load("local-other-key")).receipt;
  const r5 = structuredClone(l.receipt);
  r5.signer.publicKeyPem = other.signer.publicKeyPem;
  assert.ok(failing(await check("local", { receipt: r5 })).includes("signature"));
});

test("garbage input never throws, it fails", async () => {
  for (const receipt of [null, 42, {}, { mediaType: "x" }, { envelope: { payload: "%%%" }, signer: { kind: "sigstore" } }]) {
    const r = await verifyReceipt({ receipt, config: null, fetchFile: async () => null });
    assert.equal(r.valid, false);
    assert.ok(r.checks.some((c) => c.status === "fail"));
  }
  const l = await load("local");
  const r = structuredClone(l.receipt);
  r.signer.kind = "pgp";
  const out = await verifyReceipt({ receipt: r, config: l.config, fetchFile: fetcher("local") });
  assert.equal(out.valid, false);
  assert.equal(statuses(out).signature, "fail");
});

test("identity matching follows sigstore::identity_matches", () => {
  const wf = "https://github.com/o/r/.github/workflows/qedseal.yml";
  assert.ok(identityMatches(wf, `${wf}@refs/heads/main`));
  assert.ok(identityMatches(wf, `${wf}@refs/pull/5/merge`));
  assert.ok(identityMatches(`${wf}@refs/heads/main`, `${wf}@refs/heads/main`));
  assert.ok(!identityMatches(`${wf}@refs/heads/main`, `${wf}@refs/heads/evil`));
  assert.ok(!identityMatches(wf, `${wf}x@refs/heads/main`));
  assert.ok(!identityMatches(wf, "https://github.com/o/r/.github/workflows/other.yml@refs/heads/main"));
});

test("primitives: PAE, DER signatures, RFC 6962 proofs, checkpoints", async () => {
  assert.equal(
    new TextDecoder().decode(pae("http://example.com/HelloWorld", new TextEncoder().encode("hello world"))),
    "DSSEv1 29 http://example.com/HelloWorld 11 hello world",
  );
  // SEQUENCE { INTEGER 0x00ff, INTEGER 0x01 } -> 32-byte r || s.
  const raw = ecdsaDerToRaw(new Uint8Array([0x30, 0x07, 0x02, 0x02, 0x00, 0xff, 0x02, 0x01, 0x01]), 32);
  assert.equal(raw[31], 0xff);
  assert.equal(raw[63], 0x01);
  assert.equal(raw.length, 64);

  // A three-leaf tree: root = H(1 || H(1 || l0 || l1) || l2).
  const leaves = await Promise.all(["a", "b", "c"].map((s) => leafHash(new TextEncoder().encode(s))));
  const node = async (a: Uint8Array, b: Uint8Array) => sha256(new Uint8Array([1, ...a, ...b]));
  const n01 = await node(leaves[0]!, leaves[1]!);
  const root = await node(n01, leaves[2]!);
  assert.equal(hex((await rootFromInclusionProof(2n, 3n, leaves[2]!, [n01]))!), hex(root));
  assert.equal(hex((await rootFromInclusionProof(0n, 3n, leaves[0]!, [leaves[1]!, leaves[2]!]))!), hex(root));
  assert.equal(hex((await rootFromInclusionProof(1n, 3n, leaves[1]!, [leaves[0]!, leaves[2]!]))!), hex(root));
  assert.equal(await rootFromInclusionProof(3n, 3n, leaves[2]!, [n01]), null);
  assert.equal(await rootFromInclusionProof(2n, 3n, leaves[2]!, []), null, "too short a proof");

  const cp = parseCheckpoint("log - 1\n10\nAAAA\n\n\u2014 log AQIDBAU=\n");
  assert.equal(cp.size, 10n);
  assert.equal(new TextDecoder().decode(cp.body), "log - 1\n10\nAAAA\n");
  assert.deepEqual([...cp.signatures[0]!.hint], [1, 2, 3, 4]);
});

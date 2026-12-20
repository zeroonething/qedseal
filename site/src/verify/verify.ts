// Re-check a QEDseal receipt in the browser (WebCrypto only), the way
// `qedseal verify --no-rerun` checks it in crates/qedseal/src/receipt/verify.rs.
// Every check reports pass, fail or not-checked on its own, so a viewer can
// show exactly which part of a receipt holds.

import trustedRoot from "./trusted_root.json" with { type: "json" };
import { asEnvelope, decodePayload, ed25519KeyId, ed25519Spki, verifyEnvelopeEcdsa, verifyEnvelopeEd25519 } from "./dsse.ts";
import type { DsseEnvelope } from "./dsse.ts";
import { verifyRekorEntry } from "./rekor.ts";
import {
  OID,
  base64Decode,
  extendedKeyUsages,
  fulcioIssuer,
  hex,
  isCa,
  parseCertificate,
  sameBytes,
  sha256,
  signedBy,
  spkiInfo,
  subjectAltNames,
  validAt,
} from "./x509.ts";
import type { Certificate } from "./x509.ts";

export type CheckStatus = "pass" | "fail" | "not-checked";
export interface Check {
  id: string;
  label: string;
  status: CheckStatus;
  detail: string;
}
export interface VerifyInput {
  /** Parsed receipt JSON. */
  receipt: unknown;
  /** Parsed qedseal.config.json at the receipt's commit, or null if it has none. */
  config: unknown | null;
  /** A file's content at the receipt's commit, or null if absent. */
  fetchFile: (path: string) => Promise<Uint8Array | null>;
  now?: Date;
}
export interface VerifyResult {
  valid: boolean;
  checks: Check[];
  statement: any | null;
  signer: string;
}

export const RECEIPT_MEDIA_TYPE = "application/vnd.qedseal.receipt.v0+json";
export const DSSE_PAYLOAD_TYPE = "application/vnd.in-toto+json";
export const IN_TOTO_STATEMENT_TYPE = "https://in-toto.io/Statement/v1";
export const RECEIPT_PREDICATE_TYPE = "https://qedseal.dev/receipt/v0";
export const COMMIT_SUBJECT = "git+commit";
export const SCT_DETAIL = "checked by `qedseal verify`, not in the browser";

/** Checks that may be not-checked without making the receipt invalid. */
const OPTIONAL = new Set(["sct"]);

export const LABELS: Record<string, string> = {
  "payload-type": "Receipt media type and DSSE payload type",
  statement: "Payload is a QEDseal in-toto statement",
  signature: "DSSE signature over the statement",
  "trusted-signer": "Signing key trusted by qedseal.config.json at the commit",
  "certificate-chain": "Fulcio certificate chains to the Sigstore root (embedded trust root)",
  identity: "Certificate identity and issuer trusted by qedseal.config.json at the commit",
  "rekor-inclusion": "Rekor inclusion proof, signed checkpoint and signed entry timestamp",
  "envelope-match": "Receipt envelope equals the Sigstore bundle's envelope",
  sct: "Certificate transparency (SCT) of the Fulcio certificate",
  subjects: "Subject digests match the files at the commit",
};

/**
 * Whether a certificate identity matches a trusted one. A trusted identity
 * without `@` matches that workflow at any ref. Mirrors `sigstore::identity_matches`.
 */
export function identityMatches(trusted: string, actual: string): boolean {
  return actual === trusted || (!trusted.includes("@") && actual.startsWith(trusted) && actual[trusted.length] === "@");
}

type Outcome = [CheckStatus, string];

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

export async function verifyReceipt(input: VerifyInput): Promise<VerifyResult> {
  const checks: Check[] = [];
  const run = async (id: string, fn: () => Promise<Outcome> | Outcome, label = LABELS[id]!): Promise<CheckStatus> => {
    let out: Outcome;
    try {
      out = await fn();
    } catch (e) {
      out = ["fail", message(e)];
    }
    checks.push({ id, label, status: out[0], detail: out[1] });
    return out[0];
  };

  const r = (input.receipt ?? {}) as any;
  const now = input.now ?? new Date();
  const config = (input.config ?? null) as any;
  const kind: unknown = r?.signer?.kind;
  let signer: string = typeof r?.signer?.keyid === "string" ? r.signer.keyid : "unknown";

  // The envelope and the statement it carries (not yet trusted).
  let env: DsseEnvelope | null = null;
  let envError = "";
  try {
    env = asEnvelope(r?.envelope);
  } catch (e) {
    envError = message(e);
  }
  let payload: Uint8Array | null = null;
  let statement: any = null;
  let statementError = envError;
  if (env) {
    try {
      payload = decodePayload(env);
      statement = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(payload));
    } catch (e) {
      statementError = `the payload is not a statement: ${message(e)}`;
    }
  }

  await run("payload-type", () => {
    if (r?.mediaType !== RECEIPT_MEDIA_TYPE) return ["fail", `unsupported receipt media type ${r?.mediaType}`];
    if (!env) return ["fail", envError];
    if (env.payloadType !== DSSE_PAYLOAD_TYPE) return ["fail", `unexpected payload type ${env.payloadType}`];
    return ["pass", `${RECEIPT_MEDIA_TYPE}, payload ${DSSE_PAYLOAD_TYPE}`];
  });

  const statementOk = await run("statement", () => {
    if (!statement) return ["fail", statementError];
    if (statement._type !== IN_TOTO_STATEMENT_TYPE || statement.predicateType !== RECEIPT_PREDICATE_TYPE) {
      return ["fail", "not a QEDseal receipt statement"];
    }
    if (!Array.isArray(statement.subject)) return ["fail", "the statement has no subjects"];
    const result = statement.predicate?.result;
    if (!result || typeof result.head !== "string" || typeof result.verdict !== "string") {
      return ["fail", "the statement has no run result"];
    }
    if (!statement.subject.some((s: any) => s?.name === COMMIT_SUBJECT && typeof s?.digest?.gitCommit === "string")) {
      return ["fail", "the receipt has no git+commit subject"];
    }
    return ["pass", `${IN_TOTO_STATEMENT_TYPE}, predicate ${RECEIPT_PREDICATE_TYPE}`];
  });

  if (kind === "local-key") {
    await checkLocalKey(r, env, config, run);
  } else if (kind === "sigstore") {
    signer = await checkSigstore(r, env, config, now, run, signer);
  } else {
    await run("signature", () => ["fail", `unknown signer kind ${String(kind)}`]);
  }

  await run("subjects", async () => {
    if (statementOk !== "pass") return ["not-checked", "needs a readable statement"];
    const head = statement.predicate.result.head as string;
    const commit = statement.subject.find((s: any) => s?.name === COMMIT_SUBJECT)?.digest?.gitCommit;
    if (commit !== head) return ["fail", "the commit subject does not match the run's head"];
    const files = statement.subject.filter((s: any) => s?.name !== COMMIT_SUBJECT);
    const problems: string[] = [];
    for (const s of files) {
      const want = s?.digest?.sha256;
      if (typeof want !== "string") {
        problems.push(`subject ${s?.name} has no sha256`);
        continue;
      }
      const data = await input.fetchFile(String(s.name));
      if (data === null) {
        problems.push(`${s.name} is not in commit ${head.slice(0, 12)}`);
        continue;
      }
      const have = hex(await sha256(data));
      if (have !== want.toLowerCase()) problems.push(`${s.name} at ${head.slice(0, 12)} does not match the receipt's digest`);
    }
    if (problems.length) return ["fail", problems.join("; ")];
    return ["pass", `commit ${head.slice(0, 12)} and ${files.length} file digest(s) match`];
  });

  const valid = checks.every((c) => c.status === "pass" || (OPTIONAL.has(c.id) && c.status === "not-checked"));
  return { valid, checks, statement, signer };
}

type Run = (id: string, fn: () => Promise<Outcome> | Outcome, label?: string) => Promise<CheckStatus>;

async function checkLocalKey(r: any, env: DsseEnvelope | null, config: any, run: Run): Promise<void> {
  const keyid: string = String(r?.signer?.keyid ?? "");
  const embeddedPem: unknown = r?.signer?.publicKeyPem;
  const trusted: any[] = Array.isArray(config?.trustedKeys)
    ? config.trustedKeys.filter((k: any) => k?.role === "receipt" && k?.keyid === keyid)
    : [];

  await run(
    "signature",
    async () => {
      if (!env) return ["fail", "the receipt has no DSSE envelope"];
      let spki: Uint8Array;
      if (typeof embeddedPem === "string") {
        spki = ed25519Spki(embeddedPem);
        const computed = await ed25519KeyId(spki);
        if (computed !== keyid) return ["fail", `the receipt's public key has keyid ${computed}, not ${keyid}`];
      } else if (trusted[0] && typeof trusted[0].publicKeyPem === "string") {
        spki = ed25519Spki(trusted[0].publicKeyPem);
      } else {
        return ["fail", "the receipt carries no public key and no trusted key has its keyid"];
      }
      const v = await verifyEnvelopeEd25519(env, spki);
      return [v.ok ? "pass" : "fail", v.why];
    },
    "DSSE signature (Ed25519) over the statement",
  );

  await run("trusted-signer", async () => {
    if (!config) return ["fail", `the receipt is signed by ${keyid}, and there is no qedseal.config.json at its commit`];
    const k = trusted[0];
    if (!k) return ["fail", `the receipt is signed by ${keyid}, which qedseal.config.json at its commit does not trust`];
    const spki = ed25519Spki(String(k.publicKeyPem));
    if ((await ed25519KeyId(spki)) !== keyid) return ["fail", `the trusted key listed as ${keyid} has a different keyid`];
    if (typeof embeddedPem === "string" && !sameBytes(ed25519Spki(embeddedPem), spki)) {
      return ["fail", "the receipt's public key is not the trusted key with its keyid"];
    }
    return ["pass", `${keyid} is a trusted receipt key${k.owner ? ` (${k.owner})` : ""}`];
  });
}

async function checkSigstore(
  r: any,
  env: DsseEnvelope | null,
  config: any,
  now: Date,
  run: Run,
  fallbackSigner: string,
): Promise<string> {
  const bundle = r?.signer?.sigstoreBundle;
  const vm = bundle?.verificationMaterial;
  const entry = Array.isArray(vm?.tlogEntries) ? vm.tlogEntries[0] : undefined;
  let leaf: Certificate | null = null;
  let leafError = "";
  try {
    const rawBytes = vm?.certificate?.rawBytes ?? vm?.x509CertificateChain?.certificates?.[0]?.rawBytes;
    if (typeof rawBytes !== "string") throw new Error("the Sigstore bundle has no signing certificate");
    leaf = parseCertificate(base64Decode(rawBytes));
  } catch (e) {
    leafError = message(e);
  }
  let bundleEnv: DsseEnvelope | null = null;
  let bundleEnvError = "";
  try {
    if (!bundle) throw new Error("a sigstore receipt must carry its Sigstore bundle");
    bundleEnv = asEnvelope(bundle.dsseEnvelope);
  } catch (e) {
    bundleEnvError = message(e);
  }

  let identity = "";
  let issuer = "";
  if (leaf) {
    try {
      identity = subjectAltNames(leaf)[0] ?? "";
      issuer = fulcioIssuer(leaf) ?? "";
    } catch {
      // reported by the identity check
    }
  }

  await run(
    "signature",
    async () => {
      if (!leaf) return ["fail", leafError];
      if (!env) return ["fail", "the receipt has no DSSE envelope"];
      const info = spkiInfo(leaf.spki);
      if (info.alg !== OID.ecPublicKey || info.curve !== OID.p256) {
        return ["fail", "the certificate key is not ECDSA P-256"];
      }
      const v = await verifyEnvelopeEcdsa(env, leaf.spki);
      return [v.ok ? "pass" : "fail", v.why];
    },
    "DSSE signature (ECDSA P-256) by the Fulcio certificate key",
  );

  await run("certificate-chain", async () => {
    if (!leaf) return ["fail", leafError];
    if (!entry) return ["fail", "the bundle has no transparency-log entry to date the signature"];
    const seconds = Number(entry.integratedTime);
    if (!Number.isSafeInteger(seconds) || seconds <= 0) return ["fail", "the log entry has no integrated time"];
    const t = new Date(seconds * 1000);
    if (t.getTime() > now.getTime() + 5 * 60 * 1000) return ["fail", `the log entry's integrated time ${t.toISOString()} is in the future`];
    if (!validAt(leaf, t)) {
      return ["fail", `the certificate (valid ${leaf.notBefore.toISOString()} to ${leaf.notAfter.toISOString()}) was not valid at ${t.toISOString()}`];
    }
    if (!extendedKeyUsages(leaf).includes(OID.codeSigning)) return ["fail", "the certificate is not for code signing"];
    const problems: string[] = [];
    for (const ca of (trustedRoot as any).certificateAuthorities ?? []) {
      const start = ca.validFor?.start ? new Date(ca.validFor.start) : null;
      const end = ca.validFor?.end ? new Date(ca.validFor.end) : null;
      const chain = (ca.certChain?.certificates ?? []).map((c: any) => parseCertificate(base64Decode(c.rawBytes)));
      if (chain.length === 0 || !sameBytes(leaf.issuer, chain[0].subject)) continue;
      if ((start && t < start) || (end && t > end)) {
        problems.push(`${ca.uri} was not trusted at ${t.toISOString()}`);
        continue;
      }
      const path = [leaf, ...chain];
      let why = "";
      for (let i = 0; i < path.length && !why; i++) {
        const cert = path[i]!;
        const parent = path[i + 1] ?? cert; // the root signs itself
        if (i > 0 && !isCa(cert)) why = "a chain certificate is not a CA";
        else if (i > 0 && !validAt(cert, t)) why = "a chain certificate was not valid at the signing time";
        else if (!sameBytes(cert.issuer, parent.subject)) why = "the chain is out of order";
        else if (!(await signedBy(cert, parent))) why = i === 0 ? "the certificate's signature does not verify with the Fulcio intermediate" : "a chain signature does not verify";
      }
      if (!why) {
        return ["pass", `leaf -> ${chain.length - 1} intermediate(s) -> root of ${ca.uri}, valid at ${t.toISOString()} (Rekor integrated time)`];
      }
      problems.push(why);
    }
    return ["fail", problems.length ? problems.join("; ") : "no trusted Fulcio CA issued this certificate"];
  });

  await run("identity", () => {
    if (!leaf) return ["fail", leafError];
    if (!identity || !issuer) return ["fail", "the certificate names no identity or no issuer"];
    if (r?.signer?.identity !== identity || r?.signer?.issuer !== issuer) {
      return ["fail", `the receipt names signer ${r?.signer?.identity} but its certificate is for ${identity} (issuer ${issuer})`];
    }
    if (!config) return ["fail", `signed keylessly by ${identity}, and there is no qedseal.config.json at its commit`];
    const ids: any[] = Array.isArray(config.trustedIdentities) ? config.trustedIdentities : [];
    const t = ids.find((t) => t?.role === "receipt" && t?.issuer === issuer && typeof t?.identity === "string" && identityMatches(t.identity, identity));
    if (!t) {
      return ["fail", `signed keylessly by ${identity} (issuer ${issuer}), which qedseal.config.json at its commit does not trust`];
    }
    return ["pass", `${identity} (issuer ${issuer}) matches trusted identity ${t.identity}`];
  });

  await run("rekor-inclusion", async () => {
    if (!leaf) return ["fail", leafError];
    if (!bundleEnv) return ["fail", bundleEnvError];
    const v = await verifyRekorEntry({
      entry,
      trustedRoot,
      payload: decodePayload(bundleEnv),
      signatures: bundleEnv.signatures.map((s) => s.sig),
      leafDer: leaf.der,
    });
    return [v.ok ? "pass" : "fail", v.detail];
  });

  await run("envelope-match", () => {
    if (!bundleEnv) return ["fail", bundleEnvError];
    if (!env) return ["fail", "the receipt has no DSSE envelope"];
    const sigs = (e: DsseEnvelope) => e.signatures.map((s) => s.sig).join("\n");
    if (env.payloadType !== bundleEnv.payloadType || env.payload !== bundleEnv.payload) {
      return ["fail", "the receipt's envelope is not the statement its Sigstore bundle signed"];
    }
    if (sigs(env) !== sigs(bundleEnv)) return ["fail", "the receipt's envelope signatures differ from the bundle's"];
    return ["pass", "payload type, payload and signatures are the bundle's"];
  });

  await run("sct", () => ["not-checked", SCT_DETAIL]);

  return identity || r?.signer?.identity || fallbackSigner;
}


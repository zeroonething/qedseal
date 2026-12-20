// Rekor transparency-log checks: RFC 6962 inclusion proofs, signed checkpoints
// (signed notes) and signed entry timestamps, against the Rekor keys in the
// embedded Sigstore trusted root.

import { base64Decode, base64Encode, bytes, hex, sameBytes, sha256, spkiInfo, OID, verifyEcdsa } from "./x509.ts";

async function hashConcat(prefix: number, ...parts: Uint8Array[]): Promise<Uint8Array> {
  const len = parts.reduce((n, p) => n + p.length, 1);
  const buf = new Uint8Array(len);
  buf[0] = prefix;
  let o = 1;
  for (const p of parts) {
    buf.set(p, o);
    o += p.length;
  }
  return sha256(buf);
}

/** RFC 6962 leaf hash: SHA-256(0x00 || leaf). */
export function leafHash(leaf: Uint8Array): Promise<Uint8Array> {
  return hashConcat(0x00, leaf);
}

/**
 * The root an RFC 6962 / RFC 9162 inclusion proof leads to, or null when the
 * proof has the wrong shape for this index and tree size.
 */
export async function rootFromInclusionProof(
  index: bigint,
  treeSize: bigint,
  leaf: Uint8Array,
  proof: Uint8Array[],
): Promise<Uint8Array | null> {
  if (index < 0n || index >= treeSize) return null;
  let fn = index;
  let sn = treeSize - 1n;
  let r = leaf;
  for (const p of proof) {
    if (p.length !== 32) return null;
    if (sn === 0n) return null;
    if ((fn & 1n) === 1n || fn === sn) {
      r = await hashConcat(0x01, p, r);
      if ((fn & 1n) === 0n) {
        while ((fn & 1n) === 0n && fn !== 0n) {
          fn >>= 1n;
          sn >>= 1n;
        }
      }
    } else {
      r = await hashConcat(0x01, r, p);
    }
    fn >>= 1n;
    sn >>= 1n;
  }
  return sn === 0n ? r : null;
}

export interface TlogKey {
  logId: Uint8Array;
  spki: Uint8Array;
  keyDetails: string;
  start: Date | null;
  end: Date | null;
  baseUrl: string;
}

export function tlogKeys(trustedRoot: any): TlogKey[] {
  return (trustedRoot?.tlogs ?? []).map((t: any) => ({
    logId: base64Decode(t.logId.keyId),
    spki: base64Decode(t.publicKey.rawBytes),
    keyDetails: String(t.publicKey.keyDetails),
    start: t.publicKey.validFor?.start ? new Date(t.publicKey.validFor.start) : null,
    end: t.publicKey.validFor?.end ? new Date(t.publicKey.validFor.end) : null,
    baseUrl: String(t.baseUrl),
  }));
}

async function verifyWithLogKey(key: TlogKey, sig: Uint8Array, data: Uint8Array): Promise<boolean> {
  const info = spkiInfo(key.spki);
  if (info.alg === OID.ecPublicKey) return verifyEcdsa(key.spki, "SHA-256", sig, data);
  if (info.alg === OID.ed25519) {
    const k = await crypto.subtle.importKey("spki", bytes(key.spki), { name: "Ed25519" }, false, ["verify"]);
    return crypto.subtle.verify({ name: "Ed25519" }, k, bytes(sig), bytes(data));
  }
  throw new Error(`unsupported Rekor key algorithm ${info.alg}`);
}

export interface Checkpoint {
  origin: string;
  size: bigint;
  rootHash: Uint8Array;
  /** The signed text: every line up to and including the one before the blank line. */
  body: Uint8Array;
  signatures: { name: string; hint: Uint8Array; sig: Uint8Array }[];
}

export function parseCheckpoint(envelope: string): Checkpoint {
  const split = envelope.indexOf("\n\n");
  if (split < 0) throw new Error("the checkpoint has no signature block");
  const text = envelope.slice(0, split + 1);
  const lines = text.split("\n");
  if (lines.length < 4) throw new Error("the checkpoint is too short");
  const [origin, sizeLine, rootLine] = lines;
  if (!origin || !/^\d+$/.test(sizeLine ?? "") || !rootLine) throw new Error("the checkpoint header is malformed");
  const signatures: Checkpoint["signatures"] = [];
  for (const line of envelope.slice(split + 2).split("\n")) {
    if (line === "") continue;
    const m = line.match(/^\u2014 (\S+) (\S+)$/);
    if (!m) throw new Error("a checkpoint signature line is malformed");
    const blob = base64Decode(m[2]!);
    if (blob.length < 5) throw new Error("a checkpoint signature is too short");
    signatures.push({ name: m[1]!, hint: blob.subarray(0, 4), sig: blob.subarray(4) });
  }
  return {
    origin,
    size: BigInt(sizeLine!),
    rootHash: base64Decode(rootLine),
    body: new TextEncoder().encode(text),
    signatures,
  };
}

/** Whether some signature on the checkpoint verifies with `key` (key hint = first 4 bytes of the log id). */
export async function checkpointSignedBy(cp: Checkpoint, key: TlogKey): Promise<boolean> {
  for (const s of cp.signatures) {
    if (!sameBytes(s.hint, key.logId.subarray(0, 4))) continue;
    if (await verifyWithLogKey(key, s.sig, cp.body)) return true;
  }
  return false;
}

/**
 * Verify a Rekor v1 signed entry timestamp: the log's signature over the
 * canonical JSON of the body, integrated time, log id and log index.
 */
export async function verifySet(
  key: TlogKey,
  set: Uint8Array,
  canonicalizedBody: string,
  integratedTime: number,
  logIndex: number,
): Promise<boolean> {
  const payload = `{"body":${JSON.stringify(canonicalizedBody)},"integratedTime":${integratedTime},"logID":${JSON.stringify(
    hex(key.logId),
  )},"logIndex":${logIndex}}`;
  return verifyWithLogKey(key, set, new TextEncoder().encode(payload));
}

export interface InclusionInput {
  /** The bundle's `verificationMaterial.tlogEntries[0]`. */
  entry: any;
  trustedRoot: any;
  /** The DSSE envelope the entry must record. */
  payload: Uint8Array;
  signatures: string[];
  /** The Fulcio leaf certificate (DER) the entry must name as verifier. */
  leafDer: Uint8Array;
}

export interface InclusionResult {
  ok: boolean;
  detail: string;
  integratedTime: Date | null;
}

const fail = (detail: string): InclusionResult => ({ ok: false, detail, integratedTime: null });

function u64(v: unknown, what: string): bigint {
  if (typeof v === "number" && Number.isSafeInteger(v) && v >= 0) return BigInt(v);
  if (typeof v === "string" && /^\d+$/.test(v)) return BigInt(v);
  throw new Error(`${what} is not a non-negative integer`);
}

/**
 * Check a bundle's Rekor entry: it records this envelope's payload hash and
 * signature under this certificate, its inclusion proof leads to the
 * checkpoint's root, and the checkpoint and signed entry timestamp are signed
 * by a trusted Rekor key.
 */
export async function verifyRekorEntry(input: InclusionInput): Promise<InclusionResult> {
  const { entry } = input;
  if (!entry || typeof entry !== "object") return fail("the bundle has no transparency-log entry");
  if (entry.kindVersion?.kind !== "dsse") return fail(`the log entry kind is ${entry.kindVersion?.kind}, not dsse`);

  // 1. The entry body binds this envelope.
  const bodyB64 = String(entry.canonicalizedBody ?? "");
  const bodyBytes = base64Decode(bodyB64);
  const body = JSON.parse(new TextDecoder().decode(bodyBytes));
  if (body?.kind !== "dsse") return fail("the log entry body is not a dsse entry");
  const ph = body?.spec?.payloadHash;
  if (ph?.algorithm !== "sha256" || ph?.value !== hex(await sha256(input.payload))) {
    return fail("the log entry's payload hash does not match the envelope payload");
  }
  const sigs: any[] = Array.isArray(body?.spec?.signatures) ? body.spec.signatures : [];
  let bound = false;
  for (const s of sigs) {
    if (!input.signatures.includes(String(s?.signature))) continue;
    try {
      const pem = new TextDecoder().decode(base64Decode(String(s.verifier)));
      const der = base64Decode(pem.replace(/-----(BEGIN|END) CERTIFICATE-----/g, "").replace(/\s+/g, ""));
      if (sameBytes(der, input.leafDer)) bound = true;
    } catch {
      // not this one
    }
  }
  if (!bound) return fail("the log entry does not record this envelope's signature under this certificate");

  // 2. A trusted Rekor key for this log.
  const logId = base64Decode(String(entry.logId?.keyId ?? ""));
  const key = tlogKeys(input.trustedRoot).find((k) => sameBytes(k.logId, logId));
  if (!key) return fail(`log ${base64Encode(logId)} is not in the trusted root`);
  if (!sameBytes(await sha256(key.spki), key.logId)) return fail("the trusted Rekor key does not hash to its log id");
  const integrated = u64(entry.integratedTime, "integratedTime");
  const integratedTime = new Date(Number(integrated) * 1000);
  if ((key.start && integratedTime < key.start) || (key.end && integratedTime > key.end)) {
    return fail("the Rekor key was not valid at the entry's integrated time");
  }

  // 3. Inclusion proof to the checkpoint root.
  const proof = entry.inclusionProof;
  if (!proof) return fail("the log entry has no inclusion proof");
  const index = u64(proof.logIndex, "inclusionProof.logIndex");
  const treeSize = u64(proof.treeSize, "inclusionProof.treeSize");
  const rootHash = base64Decode(String(proof.rootHash));
  const hashes = (Array.isArray(proof.hashes) ? proof.hashes : []).map((h: unknown) => base64Decode(String(h)));
  const computed = await rootFromInclusionProof(index, treeSize, await leafHash(bodyBytes), hashes);
  if (!computed) return fail("the inclusion proof has the wrong shape for its index and tree size");
  if (!sameBytes(computed, rootHash)) {
    return fail(`inclusion proof leads to root ${hex(computed)}, not the recorded ${hex(rootHash)}`);
  }

  // 4. The checkpoint is signed by the log and commits to that root.
  const cp = parseCheckpoint(String(proof.checkpoint?.envelope ?? ""));
  if (cp.size !== treeSize || !sameBytes(cp.rootHash, rootHash)) {
    return fail("the checkpoint's tree size or root does not match the inclusion proof");
  }
  if (!(await checkpointSignedBy(cp, key))) return fail("the checkpoint signature does not verify with the Rekor key");

  // 5. The signed entry timestamp vouches for the integrated time.
  const set = entry.inclusionPromise?.signedEntryTimestamp;
  if (typeof set !== "string") return fail("the log entry has no signed entry timestamp");
  const logIndex = u64(entry.logIndex, "logIndex");
  if (!(await verifySet(key, base64Decode(set), bodyB64, Number(integrated), Number(logIndex)))) {
    return fail("the signed entry timestamp does not verify with the Rekor key");
  }

  return {
    ok: true,
    detail: `entry ${logIndex} in ${key.baseUrl}: inclusion proof to the signed checkpoint root (tree size ${treeSize}), signed entry timestamp ${integratedTime.toISOString()}`,
    integratedTime,
  };
}

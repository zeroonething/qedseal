// DSSE envelopes and the Ed25519 receipt key, as crates/qedseal/src/crypto/{dsse,keys}.rs define them.

import { base64Decode, bytes, hex, pemToDer, sha256, spkiInfo, OID, verifyEcdsa } from "./x509.ts";

export interface DsseSignature {
  keyid?: string;
  sig: string;
}

export interface DsseEnvelope {
  payloadType: string;
  payload: string;
  signatures: DsseSignature[];
}

const enc = new TextEncoder();

/** Pre-authentication encoding: `DSSEv1 SP len(type) SP type SP len(body) SP body`. */
export function pae(payloadType: string, payload: Uint8Array): Uint8Array {
  const typeBytes = enc.encode(payloadType);
  const head = enc.encode(`DSSEv1 ${typeBytes.length} ${payloadType} ${payload.length} `);
  const out = new Uint8Array(head.length + payload.length);
  out.set(head, 0);
  out.set(payload, head.length);
  return out;
}

export function asEnvelope(v: unknown): DsseEnvelope {
  const e = v as DsseEnvelope | null;
  if (
    !e ||
    typeof e !== "object" ||
    typeof e.payloadType !== "string" ||
    typeof e.payload !== "string" ||
    !Array.isArray(e.signatures) ||
    !e.signatures.every((s) => s && typeof s.sig === "string")
  ) {
    throw new Error("the envelope is not a DSSE envelope");
  }
  return e;
}

export function decodePayload(env: DsseEnvelope): Uint8Array {
  try {
    return base64Decode(env.payload);
  } catch {
    throw new Error("the envelope payload is not base64");
  }
}

/** `ed25519:` + the first 16 hex digits of SHA-256 of the SPKI DER. */
export async function ed25519KeyId(spki: Uint8Array): Promise<string> {
  return `ed25519:${hex(await sha256(spki)).slice(0, 16)}`;
}

export function ed25519Spki(pem: string): Uint8Array {
  const der = pemToDer(pem);
  if (spkiInfo(der).alg !== OID.ed25519) throw new Error("the public key is not Ed25519");
  return der;
}

/** Whether an Ed25519 signature (base64) over `message` verifies with the SPKI key. */
export async function verifyEd25519(spki: Uint8Array, message: Uint8Array, sigB64: string): Promise<boolean> {
  const key = await crypto.subtle.importKey("spki", bytes(spki), { name: "Ed25519" }, false, ["verify"]);
  let sig: Uint8Array;
  try {
    sig = base64Decode(sigB64);
  } catch {
    return false;
  }
  if (sig.length !== 64) return false;
  return crypto.subtle.verify({ name: "Ed25519" }, key, bytes(sig), bytes(message));
}

/**
 * Verify a local-key envelope: at least one signature whose keyid is the key's
 * own and that verifies over the PAE. Mirrors `dsse::verify_envelope`.
 */
export async function verifyEnvelopeEd25519(env: DsseEnvelope, spki: Uint8Array): Promise<{ ok: boolean; why: string }> {
  const payload = decodePayload(env);
  const keyid = await ed25519KeyId(spki);
  const message = pae(env.payloadType, payload);
  const mine = env.signatures.filter((s) => (s.keyid ?? "") === keyid);
  if (mine.length === 0) return { ok: false, why: `no signature by key ${keyid}` };
  for (const s of mine) {
    if (await verifyEd25519(spki, message, s.sig)) return { ok: true, why: `Ed25519 signature by ${keyid} matches the payload` };
  }
  return { ok: false, why: "the envelope signature does not match its payload" };
}

/** Verify a Sigstore envelope: some signature verifies (ECDSA P-256, SHA-256) with the certificate key. */
export async function verifyEnvelopeEcdsa(env: DsseEnvelope, spki: Uint8Array): Promise<{ ok: boolean; why: string }> {
  const payload = decodePayload(env);
  const message = pae(env.payloadType, payload);
  for (const s of env.signatures) {
    let sig: Uint8Array;
    try {
      sig = base64Decode(s.sig);
    } catch {
      continue;
    }
    if (await verifyEcdsa(spki, "SHA-256", sig, message)) {
      return { ok: true, why: "ECDSA signature by the certificate key matches the payload" };
    }
  }
  return { ok: false, why: "no envelope signature verifies with the certificate key over this payload" };
}

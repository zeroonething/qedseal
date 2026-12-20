// X.509 certificates: just what checking a Fulcio certificate chain needs.

import {
  TAG,
  DerError,
  bitString,
  children,
  content,
  ecdsaDerToRaw,
  expect,
  oid,
  parseDer,
  raw,
  readNode,
  str,
  time,
} from "./der.ts";
import type { DerNode } from "./der.ts";

export const OID = {
  ecPublicKey: "1.2.840.10045.2.1",
  ed25519: "1.3.101.112",
  p256: "1.2.840.10045.3.1.7",
  p384: "1.3.132.0.34",
  ecdsaSha256: "1.2.840.10045.4.3.2",
  ecdsaSha384: "1.2.840.10045.4.3.3",
  ecdsaSha512: "1.2.840.10045.4.3.4",
  subjectAltName: "2.5.29.17",
  basicConstraints: "2.5.29.19",
  keyUsage: "2.5.29.15",
  extKeyUsage: "2.5.29.37",
  codeSigning: "1.3.6.1.5.5.7.3.3",
  /** Fulcio OIDC issuer, raw string value (deprecated form). */
  fulcioIssuerV1: "1.3.6.1.4.1.57264.1.1",
  /** Fulcio OIDC issuer, DER UTF8String value. */
  fulcioIssuerV2: "1.3.6.1.4.1.57264.1.8",
} as const;

export interface Extension {
  critical: boolean;
  value: Uint8Array;
}

export interface Certificate {
  der: Uint8Array;
  tbs: Uint8Array;
  sigAlg: string;
  signature: Uint8Array;
  issuer: Uint8Array;
  subject: Uint8Array;
  notBefore: Date;
  notAfter: Date;
  spki: Uint8Array;
  extensions: Map<string, Extension>;
}

/** A copy whose buffer is a plain ArrayBuffer, as WebCrypto's types want. */
export function bytes(u: Uint8Array): Uint8Array<ArrayBuffer> {
  return new Uint8Array(u);
}

export function parseCertificate(der: Uint8Array): Certificate {
  const cert = expect(parseDer(der), TAG.SEQUENCE, "certificate");
  const [tbsNode, algNode, sigNode] = children(cert);
  const tbs = expect(tbsNode, TAG.SEQUENCE, "tbsCertificate");
  const sigAlg = oid(children(expect(algNode, TAG.SEQUENCE, "signature algorithm"))[0]!);
  const signature = bitString(expect(sigNode, TAG.BIT_STRING, "signature"));
  const f = children(tbs);
  let i = 0;
  if (f[i]?.tag === 0xa0) i++; // [0] version
  i++; // serialNumber
  const innerAlg = oid(children(expect(f[i++], TAG.SEQUENCE, "tbs signature algorithm"))[0]!);
  if (innerAlg !== sigAlg) throw new DerError("certificate: inner and outer signature algorithms differ");
  const issuer = raw(expect(f[i++], TAG.SEQUENCE, "issuer"));
  const validity = children(expect(f[i++], TAG.SEQUENCE, "validity"));
  const subject = raw(expect(f[i++], TAG.SEQUENCE, "subject"));
  const spki = raw(expect(f[i++], TAG.SEQUENCE, "subjectPublicKeyInfo"));
  const extensions = new Map<string, Extension>();
  for (; i < f.length; i++) {
    const n = f[i]!;
    if (n.tag !== 0xa3) continue; // [1]/[2] unique ids
    const seq = expect(children(n)[0], TAG.SEQUENCE, "extensions");
    for (const ext of children(seq)) {
      const parts = children(ext);
      const id = oid(parts[0]!);
      let critical = false;
      let valueNode: DerNode | undefined = parts[1];
      if (valueNode?.tag === TAG.BOOLEAN) {
        critical = content(valueNode)[0] !== 0;
        valueNode = parts[2];
      }
      if (extensions.has(id)) throw new DerError(`certificate: duplicate extension ${id}`);
      extensions.set(id, { critical, value: content(expect(valueNode, TAG.OCTET_STRING, `extension ${id}`)) });
    }
  }
  return {
    der,
    tbs: raw(tbs),
    sigAlg,
    signature,
    issuer,
    subject,
    notBefore: time(validity[0]!),
    notAfter: time(validity[1]!),
    spki,
    extensions,
  };
}

export interface SpkiInfo {
  alg: string;
  curve: string | null;
}

export function spkiInfo(spki: Uint8Array): SpkiInfo {
  const parts = children(expect(parseDer(spki), TAG.SEQUENCE, "subjectPublicKeyInfo"));
  const alg = children(expect(parts[0], TAG.SEQUENCE, "key algorithm"));
  const algOid = oid(alg[0]!);
  const curve = alg[1]?.tag === TAG.OID ? oid(alg[1]) : null;
  return { alg: algOid, curve };
}

const CURVES: Record<string, { name: string; size: number }> = {
  [OID.p256]: { name: "P-256", size: 32 },
  [OID.p384]: { name: "P-384", size: 48 },
};

const HASHES: Record<string, string> = {
  [OID.ecdsaSha256]: "SHA-256",
  [OID.ecdsaSha384]: "SHA-384",
  [OID.ecdsaSha512]: "SHA-512",
};

/** Verify an ASN.1 DER ECDSA signature over `data` with an SPKI public key. */
export async function verifyEcdsa(
  spki: Uint8Array,
  hash: string,
  derSignature: Uint8Array,
  data: Uint8Array,
): Promise<boolean> {
  const info = spkiInfo(spki);
  if (info.alg !== OID.ecPublicKey) throw new Error(`key algorithm ${info.alg} is not ECDSA`);
  const curve = info.curve ? CURVES[info.curve] : undefined;
  if (!curve) throw new Error(`unsupported elliptic curve ${info.curve}`);
  const key = await crypto.subtle.importKey("spki", bytes(spki), { name: "ECDSA", namedCurve: curve.name }, false, [
    "verify",
  ]);
  let rawSig: Uint8Array;
  try {
    rawSig = ecdsaDerToRaw(derSignature, curve.size);
  } catch {
    return false;
  }
  return crypto.subtle.verify({ name: "ECDSA", hash }, key, bytes(rawSig), bytes(data));
}

/** Whether `issuer` signed `cert` (ECDSA with SHA-256/384/512 only). */
export async function signedBy(cert: Certificate, issuer: Certificate): Promise<boolean> {
  const hash = HASHES[cert.sigAlg];
  if (!hash) throw new Error(`unsupported certificate signature algorithm ${cert.sigAlg}`);
  return verifyEcdsa(issuer.spki, hash, cert.signature, cert.tbs);
}

export function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

export function validAt(cert: Certificate, t: Date): boolean {
  return cert.notBefore.getTime() <= t.getTime() && t.getTime() <= cert.notAfter.getTime();
}

export function isCa(cert: Certificate): boolean {
  const ext = cert.extensions.get(OID.basicConstraints);
  if (!ext) return false;
  const parts = children(expect(parseDer(ext.value), TAG.SEQUENCE, "basicConstraints"));
  return parts[0]?.tag === TAG.BOOLEAN && content(parts[0])[0] !== 0;
}

export function extendedKeyUsages(cert: Certificate): string[] {
  const ext = cert.extensions.get(OID.extKeyUsage);
  if (!ext) return [];
  return children(expect(parseDer(ext.value), TAG.SEQUENCE, "extKeyUsage")).map(oid);
}

/** URI and email subject alternative names, in order. */
export function subjectAltNames(cert: Certificate): string[] {
  const ext = cert.extensions.get(OID.subjectAltName);
  if (!ext) return [];
  const out: string[] = [];
  for (const n of children(expect(parseDer(ext.value), TAG.SEQUENCE, "subjectAltName"))) {
    // [1] rfc822Name, [6] uniformResourceIdentifier (both IA5String, implicit).
    if (n.tag === 0x81 || n.tag === 0x86) out.push(new TextDecoder("ascii").decode(content(n)));
  }
  return out;
}

/** The OIDC issuer Fulcio recorded in the certificate. */
export function fulcioIssuer(cert: Certificate): string | null {
  const v2 = cert.extensions.get(OID.fulcioIssuerV2);
  if (v2) return str(expect(readNode(v2.value), TAG.UTF8_STRING, "Fulcio issuer"));
  const v1 = cert.extensions.get(OID.fulcioIssuerV1);
  if (v1) return new TextDecoder("utf-8", { fatal: true }).decode(v1.value);
  return null;
}

export function pemToDer(pem: string): Uint8Array {
  const b64 = pem.replace(/-----(BEGIN|END) [A-Z ]+-----/g, "").replace(/\s+/g, "");
  return base64Decode(b64);
}

export function base64Decode(s: string): Uint8Array {
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(s) || s.length % 4 !== 0) throw new Error("not base64");
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function base64Encode(b: Uint8Array): string {
  let s = "";
  for (let i = 0; i < b.length; i++) s += String.fromCharCode(b[i]!);
  return btoa(s);
}

export function hex(b: Uint8Array): string {
  let s = "";
  for (let i = 0; i < b.length; i++) s += b[i]!.toString(16).padStart(2, "0");
  return s;
}

export async function sha256(b: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", bytes(b)));
}

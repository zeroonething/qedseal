// A minimal DER reader: enough of ASN.1 to read X.509 certificates, SPKI
// public keys and ECDSA signatures. No runtime dependencies.

export interface DerNode {
  /** The full identifier octet (class, constructed bit and tag number). */
  tag: number;
  /** Tag class: 0 universal, 1 application, 2 context-specific, 3 private. */
  cls: number;
  constructed: boolean;
  /** Low tag number (only single-byte tags are supported). */
  num: number;
  /** Offset of the identifier octet in `buf`. */
  start: number;
  /** Offset of the first content byte. */
  contentStart: number;
  /** Offset just past the last content byte. */
  end: number;
  buf: Uint8Array;
}

export const TAG = {
  BOOLEAN: 0x01,
  INTEGER: 0x02,
  BIT_STRING: 0x03,
  OCTET_STRING: 0x04,
  NULL: 0x05,
  OID: 0x06,
  UTF8_STRING: 0x0c,
  PRINTABLE_STRING: 0x13,
  IA5_STRING: 0x16,
  UTC_TIME: 0x17,
  GENERALIZED_TIME: 0x18,
  SEQUENCE: 0x30,
  SET: 0x31,
} as const;

export class DerError extends Error {}

/** Read one TLV starting at `pos`. */
export function readNode(buf: Uint8Array, pos = 0, limit = buf.length): DerNode {
  if (pos >= limit) throw new DerError("DER: unexpected end of data");
  const tag = buf[pos]!;
  if ((tag & 0x1f) === 0x1f) throw new DerError("DER: multi-byte tags are not supported");
  let p = pos + 1;
  if (p >= limit) throw new DerError("DER: truncated length");
  let len = buf[p]!;
  p += 1;
  if (len & 0x80) {
    const n = len & 0x7f;
    if (n === 0) throw new DerError("DER: indefinite length is not DER");
    if (n > 4) throw new DerError("DER: length too large");
    if (p + n > limit) throw new DerError("DER: truncated length");
    len = 0;
    for (let i = 0; i < n; i++) len = len * 256 + buf[p + i]!;
    p += n;
  }
  const end = p + len;
  if (end > limit) throw new DerError("DER: content runs past the end of its container");
  return {
    tag,
    cls: tag >> 6,
    constructed: (tag & 0x20) !== 0,
    num: tag & 0x1f,
    start: pos,
    contentStart: p,
    end,
    buf,
  };
}

/** Parse a whole buffer that must hold exactly one TLV. */
export function parseDer(buf: Uint8Array): DerNode {
  const n = readNode(buf, 0);
  if (n.end !== buf.length) throw new DerError("DER: trailing data after the top-level value");
  return n;
}

export function children(node: DerNode): DerNode[] {
  if (!node.constructed) throw new DerError(`DER: tag 0x${node.tag.toString(16)} is not constructed`);
  const out: DerNode[] = [];
  let p = node.contentStart;
  while (p < node.end) {
    const c = readNode(node.buf, p, node.end);
    out.push(c);
    p = c.end;
  }
  return out;
}

export function content(node: DerNode): Uint8Array {
  return node.buf.subarray(node.contentStart, node.end);
}

/** The full encoding of a node, header included. */
export function raw(node: DerNode): Uint8Array {
  return node.buf.subarray(node.start, node.end);
}

export function expect(node: DerNode | undefined, tag: number, what: string): DerNode {
  if (!node) throw new DerError(`DER: missing ${what}`);
  if (node.tag !== tag) {
    throw new DerError(`DER: ${what} has tag 0x${node.tag.toString(16)}, expected 0x${tag.toString(16)}`);
  }
  return node;
}

export function oid(node: DerNode): string {
  expect(node, TAG.OID, "object identifier");
  const b = content(node);
  if (b.length === 0) throw new DerError("DER: empty OID");
  const parts: number[] = [];
  let v = 0;
  for (let i = 0; i < b.length; i++) {
    v = v * 128 + (b[i]! & 0x7f);
    if ((b[i]! & 0x80) === 0) {
      if (parts.length === 0) {
        const first = v < 80 ? Math.floor(v / 40) : 2;
        parts.push(first, v - first * 40);
      } else {
        parts.push(v);
      }
      v = 0;
    }
  }
  return parts.join(".");
}

/** BIT STRING content without the unused-bits octet (which must be 0). */
export function bitString(node: DerNode): Uint8Array {
  expect(node, TAG.BIT_STRING, "bit string");
  const b = content(node);
  if (b.length === 0 || b[0] !== 0) throw new DerError("DER: bit string with unused bits");
  return b.subarray(1);
}

/** Unsigned big-endian integer bytes with leading zero octets removed. */
export function unsignedInteger(node: DerNode): Uint8Array {
  expect(node, TAG.INTEGER, "integer");
  let b = content(node);
  if (b.length === 0) throw new DerError("DER: empty integer");
  if (b[0]! & 0x80) throw new DerError("DER: negative integer");
  while (b.length > 1 && b[0] === 0) b = b.subarray(1);
  return b;
}

export function str(node: DerNode): string {
  return new TextDecoder("utf-8", { fatal: true }).decode(content(node));
}

/** UTCTime or GeneralizedTime (Zulu only, as RFC 5280 requires). */
export function time(node: DerNode): Date {
  const s = new TextDecoder("ascii").decode(content(node));
  let m: RegExpMatchArray | null;
  if (node.tag === TAG.UTC_TIME) {
    m = s.match(/^(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})Z$/);
    if (!m) throw new DerError(`DER: bad UTCTime ${s}`);
    const yy = Number(m[1]);
    const year = yy >= 50 ? 1900 + yy : 2000 + yy;
    return new Date(Date.UTC(year, Number(m[2]) - 1, Number(m[3]), Number(m[4]), Number(m[5]), Number(m[6])));
  }
  if (node.tag === TAG.GENERALIZED_TIME) {
    m = s.match(/^(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})Z$/);
    if (!m) throw new DerError(`DER: bad GeneralizedTime ${s}`);
    return new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]), Number(m[4]), Number(m[5]), Number(m[6])));
  }
  throw new DerError(`DER: tag 0x${node.tag.toString(16)} is not a time`);
}

/**
 * An ECDSA signature `SEQUENCE { r INTEGER, s INTEGER }` as the fixed-size
 * `r || s` that WebCrypto expects.
 */
export function ecdsaDerToRaw(sig: Uint8Array, size: number): Uint8Array {
  const seq = expect(parseDer(sig), TAG.SEQUENCE, "ECDSA signature");
  const parts = children(seq);
  if (parts.length !== 2) throw new DerError("DER: ECDSA signature must hold r and s");
  const out = new Uint8Array(size * 2);
  parts.forEach((p, i) => {
    const v = unsignedInteger(p);
    if (v.length > size) throw new DerError("DER: ECDSA signature component too large");
    out.set(v, i * size + (size - v.length));
  });
  return out;
}

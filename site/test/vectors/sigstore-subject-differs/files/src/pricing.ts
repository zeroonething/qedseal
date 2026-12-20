// Pricing helpers for a small shop. Money is handled in whole cents
// internally so that rounding happens exactly once per step.

const CENTS = 100;

export interface LineItem {
  /** Unit price in currency units, e.g. 19.99. Must be whole cents. */
  price: number;
  /** Number of units; a non-negative integer. */
  qty: number;
}

/**
 * Restrict `x` to the closed range [lo, hi].
 * Throws a RangeError for NaN inputs or an empty range (lo > hi).
 */
export function clamp(x: number, lo: number, hi: number): number {
  if ([x, lo, hi].some(Number.isNaN)) {
    throw new RangeError("clamp: inputs must not be NaN");
  }
  if (lo > hi) {
    throw new RangeError(`clamp: empty range, lo ${lo} > hi ${hi}`);
  }
  if (x < lo) {
    return lo;
  }
  if (x > hi) {
    return hi;
  }
  return x;
}

/**
 * Take `percent` off `price`. The percentage is clamped to 0..100 and the
 * discount is rounded half-up to whole cents, so the result is never
 * negative and never above the price.
 */
export function applyDiscount(price: number, percent: number): number {
  if (!Number.isFinite(price) || price < 0) {
    throw new RangeError(`applyDiscount: price must be finite and >= 0, got ${price}`);
  }
  const rate = clamp(percent, 0, 100);
  const priceCents = Math.round(price * CENTS);
  const discountCents = Math.round((priceCents * rate) / 100);
  return (priceCents - discountCents) / CENTS;
}

/**
 * Sum of price x qty over all items, plus tax at `taxRate` (0.2 = 20%).
 * Tax is computed on the subtotal and rounded half-up to whole cents.
 */
export function totalWithTax(items: readonly LineItem[], taxRate: number): number {
  if (!Number.isFinite(taxRate) || taxRate < 0) {
    throw new RangeError(`totalWithTax: taxRate must be finite and >= 0, got ${taxRate}`);
  }
  let subtotalCents = 0;
  for (const item of items) {
    if (!Number.isInteger(item.qty) || item.qty < 0) {
      throw new RangeError(`totalWithTax: qty must be a whole number >= 0, got ${item.qty}`);
    }
    if (!Number.isFinite(item.price) || item.price < 0) {
      throw new RangeError(`totalWithTax: price must be finite and >= 0, got ${item.price}`);
    }
    subtotalCents += Math.round(item.price * CENTS) * item.qty;
  }
  const taxCents = Math.round(subtotalCents * taxRate);
  return (subtotalCents + taxCents) / CENTS;
}
// changed after the receipt was signed

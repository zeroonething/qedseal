// QEDseal spec for src/pricing.ts: fast-check properties per function.
// Prices are generated as whole cents (c / 100) so expected values are exact.
import fc from "fast-check";
import { defineSpec } from "@qedseal/typescript";
import { applyDiscount, clamp, totalWithTax, type LineItem } from "./pricing.js";

const int = fc.integer({ min: -1_000_000, max: 1_000_000 });
const range = fc.tuple(int, int).map(([a, b]): [number, number] => (a <= b ? [a, b] : [b, a]));
const cents = fc.integer({ min: 0, max: 10_000_000 });
const percent = fc.integer({ min: 0, max: 100 });
const items = fc.array(
  fc.record({ priceCents: fc.integer({ min: 0, max: 100_000 }), qty: fc.integer({ min: 0, max: 50 }) }),
  { maxLength: 8 },
);
const exactRate = fc.constantFrom(0, 0.125, 0.25, 0.5, 1, 2);
// Small integers so boundaries (x next to lo or hi) come up often.
const small = fc.integer({ min: -20, max: 20 });

const toItems = (xs: readonly { priceCents: number; qty: number }[]): LineItem[] =>
  xs.map((x) => ({ price: x.priceCents / 100, qty: x.qty }));
const subtotalCents = (xs: readonly { priceCents: number; qty: number }[]): number =>
  xs.reduce((sum, x) => sum + x.priceCents * x.qty, 0);
const isWholeCents = (amount: number): boolean => Math.abs(amount * 100 - Math.round(amount * 100)) < 1e-6;

/** True when `f` throws a RangeError whose message mentions `word`. */
const throwsRange = (f: () => unknown, word: string): boolean => {
  try {
    f();
    return false;
  } catch (e) {
    return e instanceof RangeError && e.message.includes(word);
  }
};

export default defineSpec(
  {
    clamp: {
      "values inside the range are unchanged": fc.property(int, int, int, (a, b, c) => {
        const [lo, x, hi] = [a, b, c].sort((p, q) => p - q) as [number, number, number];
        return clamp(x, lo, hi) === x;
      }),
      "values below the range give lo": fc.property(range, fc.nat(), ([lo, hi], d) => clamp(lo - 1 - d, lo, hi) === lo),
      "values above the range give hi": fc.property(range, fc.nat(), ([lo, hi], d) => clamp(hi + 1 + d, lo, hi) === hi),
      "result always lies in the range": fc.property(fc.double({ noNaN: true }), range, (x, [lo, hi]) => {
        const r = clamp(x, lo, hi);
        return r >= lo && r <= hi;
      }),
      "an empty range is rejected": fc.property(range, fc.integer(), ([lo, hi], x) =>
        lo === hi ? clamp(x, lo, hi) === lo : throwsRange(() => clamp(x, hi, lo), "empty range"),
      ),
      "NaN in any position is rejected": fc.property(fc.integer({ min: 0, max: 2 }), range, (pos, [lo, hi]) => {
        const args: [number, number, number] = [lo, lo, hi];
        args[pos] = Number.NaN;
        return throwsRange(() => clamp(...args), "NaN");
      }),
    },
    applyDiscount: {
      "takes the percentage off, rounding the discount half-up to cents": fc.property(
        cents,
        percent,
        (c, d) => applyDiscount(c / 100, d) === (c - Math.round((c * d) / 100)) / 100,
      ),
      "never negative": fc.property(cents, fc.integer(), (c, d) => applyDiscount(c / 100, d) >= 0),
      "never above the price": fc.property(cents, fc.integer(), (c, d) => applyDiscount(c / 100, d) <= c / 100),
      "a bigger discount never costs more": fc.property(
        cents,
        percent,
        percent,
        (c, d1, d2) => applyDiscount(c / 100, Math.min(d1, d2)) >= applyDiscount(c / 100, Math.max(d1, d2)),
      ),
      "percentages outside 0..100 are clamped": fc.property(
        cents,
        fc.integer({ min: 101, max: 1_000_000 }),
        (c, d) => applyDiscount(c / 100, d) === 0 && applyDiscount(c / 100, -d) === c / 100,
      ),
      "the result is whole cents": fc.property(cents, fc.double({ min: 0, max: 100, noNaN: true }), (c, d) =>
        isWholeCents(applyDiscount(c / 100, d)),
      ),
      "a free item stays free": fc.property(percent, (d) => applyDiscount(0, d) === 0),
      "a negative or non-finite price is rejected": fc.property(
        fc.oneof(
          fc.integer({ min: -10_000_000, max: -1 }).map((c) => c / 100),
          fc.constantFrom(Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY),
        ),
        percent,
        (p, d) => throwsRange(() => applyDiscount(p, d), "price"),
      ),
    },
    totalWithTax: {
      "an empty cart costs nothing": fc.property(exactRate, (rate) => totalWithTax([], rate) === 0),
      "with no tax the total is the sum of price times qty": fc.property(
        items,
        (xs) => totalWithTax(toItems(xs), 0) === subtotalCents(xs) / 100,
      ),
      "tax is the subtotal times the rate, rounded half-up to cents": fc.property(items, exactRate, (xs, rate) => {
        const s = subtotalCents(xs);
        return totalWithTax(toItems(xs), rate) === (s + Math.round(s * rate)) / 100;
      }),
      "tax never lowers the total": fc.property(
        items,
        fc.double({ min: 0, max: 1, noNaN: true }),
        (xs, rate) => totalWithTax(toItems(xs), rate) >= totalWithTax(toItems(xs), 0),
      ),
      "the order of items does not matter": fc.property(
        items,
        fc.double({ min: 0, max: 1, noNaN: true }),
        (xs, rate) => totalWithTax(toItems(xs), rate) === totalWithTax(toItems([...xs].reverse()), rate),
      ),
      "bad quantities, prices and rates are rejected": fc.property(
        fc.integer({ min: 0, max: 4 }),
        fc.integer({ min: 1, max: 1000 }),
        (which, n) => {
          switch (which) {
            case 0:
              return throwsRange(() => totalWithTax([{ price: 1, qty: -n }], 0), "qty");
            case 1:
              return throwsRange(() => totalWithTax([{ price: 1, qty: n + 0.5 }], 0), "qty");
            case 2:
              return throwsRange(() => totalWithTax([{ price: -n / 100, qty: 1 }], 0), "price");
            case 3:
              return throwsRange(() => totalWithTax([{ price: Number.NaN, qty: 1 }], 0), "price");
            default:
              return (
                throwsRange(() => totalWithTax([], -n / 100), "taxRate") &&
                throwsRange(() => totalWithTax([], Number.POSITIVE_INFINITY), "taxRate")
              );
          }
        },
      ),
    },
  },
  {
    numRuns: 200,
    // T5: clamp's Dafny model (src/pricing.qed.dfy) is compared with clamp on these arguments.
    t5: { clamp: fc.tuple(small, small, small).filter(([, lo, hi]) => lo <= hi) },
  },
);

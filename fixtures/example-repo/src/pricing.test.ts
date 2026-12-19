import { describe, expect, it } from "vitest";
import { applyDiscount, clamp, totalWithTax } from "./pricing.js";

describe("clamp", () => {
  it("returns values inside the range unchanged", () => {
    expect(clamp(5, 0, 10)).toBe(5);
    expect(clamp(0, 0, 10)).toBe(0);
    expect(clamp(10, 0, 10)).toBe(10);
    expect(clamp(2.5, 2.5, 2.5)).toBe(2.5);
  });

  it("pins values outside the range to the nearest bound", () => {
    expect(clamp(-3, 0, 10)).toBe(0);
    expect(clamp(42, 0, 10)).toBe(10);
    expect(clamp(Number.NEGATIVE_INFINITY, -1, 1)).toBe(-1);
    expect(clamp(Number.POSITIVE_INFINITY, -1, 1)).toBe(1);
  });

  it("rejects an empty range and NaN", () => {
    expect(() => clamp(1, 5, 0)).toThrow(RangeError);
    expect(() => clamp(Number.NaN, 0, 1)).toThrow(RangeError);
    expect(() => clamp(0, Number.NaN, 1)).toThrow(/NaN/);
  });
});

describe("applyDiscount", () => {
  it("takes the percentage off the price", () => {
    expect(applyDiscount(100, 10)).toBe(90);
    expect(applyDiscount(19.99, 25)).toBe(14.99);
    expect(applyDiscount(80, 0)).toBe(80);
    expect(applyDiscount(80, 100)).toBe(0);
  });

  it("rounds the discount half-up to whole cents", () => {
    expect(applyDiscount(0.99, 50)).toBe(0.49);
    expect(applyDiscount(10, 33.333)).toBeCloseTo(6.67, 10);
    expect(applyDiscount(0.01, 50)).toBe(0);
  });

  it("clamps the percentage to 0..100", () => {
    expect(applyDiscount(80, 150)).toBe(0);
    expect(applyDiscount(80, -20)).toBe(80);
    expect(applyDiscount(0, 50)).toBe(0);
  });

  it("rejects a negative or non-finite price", () => {
    expect(() => applyDiscount(-1, 10)).toThrow(RangeError);
    expect(() => applyDiscount(Number.POSITIVE_INFINITY, 10)).toThrow(RangeError);
    expect(() => applyDiscount(Number.NaN, 10)).toThrow(/price/);
  });
});

describe("totalWithTax", () => {
  it("sums the line items and adds tax", () => {
    expect(
      totalWithTax(
        [
          { price: 10, qty: 2 },
          { price: 5.5, qty: 1 },
        ],
        0.1,
      ),
    ).toBe(28.05);
    expect(totalWithTax([{ price: 3.33, qty: 3 }], 0)).toBe(9.99);
  });

  it("rounds the tax half-up to whole cents", () => {
    expect(totalWithTax([{ price: 0.99, qty: 1 }], 0.075)).toBe(1.06);
    expect(totalWithTax([{ price: 19.99, qty: 1 }], 0.2)).toBeCloseTo(23.99, 10);
  });

  it("costs nothing for an empty cart or zero quantities", () => {
    expect(totalWithTax([], 0.2)).toBe(0);
    expect(totalWithTax([{ price: 12.5, qty: 0 }], 0.2)).toBe(0);
  });

  it("rejects bad quantities, prices and tax rates", () => {
    expect(() => totalWithTax([{ price: 1, qty: -1 }], 0)).toThrow(RangeError);
    expect(() => totalWithTax([{ price: 1, qty: 1.5 }], 0)).toThrow(/qty/);
    expect(() => totalWithTax([{ price: -1, qty: 1 }], 0)).toThrow(/price/);
    expect(() => totalWithTax([], -0.1)).toThrow(/taxRate/);
    expect(() => totalWithTax([], Number.NaN)).toThrow(RangeError);
  });
});

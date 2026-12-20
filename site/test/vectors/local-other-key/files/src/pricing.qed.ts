import fc from "fast-check";
import { applyDiscount } from "./pricing.js";

export const properties = {
  "never negative": fc.property(fc.double({ min: 0, max: 1e6 }), fc.double(), (price, pct) => applyDiscount(price, pct) >= 0),
};

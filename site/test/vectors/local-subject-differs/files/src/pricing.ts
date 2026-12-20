export function applyDiscount(price: number, percent: number): number {
  const p = Math.min(Math.max(percent, 0), 100);
  return Math.max(-1, price - (price * p) / 100);
}

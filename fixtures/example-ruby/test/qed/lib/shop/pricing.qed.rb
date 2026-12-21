# frozen_string_literal: true

# QEDseal spec for lib/shop/pricing.rb. Each property is a method that returns
# true when it holds, false when it fails, and nil for an input outside its
# precondition; QEDseal generates the inputs (`args=` on the marker) from the
# run's seed. A human approves it with
# `qedseal spec approve test/qed/lib/shop/pricing.qed.rb`.

require "shop/pricing"

# qedseal: runs=200
# qedseal: property clamp "the result is within the range" args=int(-10000..10000), int(0..10000), int(-20000..20000)
def qed_clamp_within_range(lo, span, x)
  hi = lo + span
  r = Shop::Pricing.clamp(x, lo, hi)
  lo <= r && r <= hi
end

# qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
def qed_clamp_identity(lo, hi, x)
  return nil unless lo <= x && x <= hi

  Shop::Pricing.clamp(x, lo, hi) == x
end

# qedseal: property clamp "values outside go to the nearest end" args=int(-10000..10000), int(0..10000), int(1..10000)
def qed_clamp_nearest_end(lo, span, d)
  hi = lo + span
  Shop::Pricing.clamp(lo - d, lo, hi) == lo && Shop::Pricing.clamp(hi + d, lo, hi) == hi
end

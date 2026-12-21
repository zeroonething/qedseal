# QEDseal spec for lib/shop/pricing.ex: StreamData properties a human approves
# with `qedseal spec approve test/qed/lib/shop/pricing_qed_test.exs`. QEDseal
# runs them with the run's seed (mix test --seed) and run count.
defmodule Shop.PricingQedTest do
  use ExUnit.Case, async: true
  use ExUnitProperties
  alias Shop.Pricing

  @runs String.to_integer(System.get_env("QEDSEAL_NUM_RUNS", "100"))

  # qedseal: runs=200
  # qedseal: property clamp "the result is within the range"
  property "the result is within the range" do
    check all lo <- integer(-10_000..10_000), span <- integer(0..10_000), x <- integer(-20_000..20_000),
              max_runs: @runs do
      hi = lo + span
      r = Pricing.clamp(x, lo, hi)
      assert lo <= r and r <= hi
    end
  end

  # qedseal: property clamp "values in range are unchanged"
  property "values in range are unchanged" do
    check all lo <- integer(-10_000..10_000), span <- integer(0..10_000), k <- integer(0..10_000),
              max_runs: @runs do
      hi = lo + span
      x = lo + rem(k, span + 1)
      assert Pricing.clamp(x, lo, hi) == x
    end
  end

  # qedseal: property clamp "values outside go to the nearest end"
  property "values outside go to the nearest end" do
    check all lo <- integer(-10_000..10_000), span <- integer(0..10_000), d <- integer(1..10_000),
              max_runs: @runs do
      hi = lo + span
      assert Pricing.clamp(lo - d, lo, hi) == lo
      assert Pricing.clamp(hi + d, lo, hi) == hi
    end
  end
end

# Elixir

QEDseal's Elixir adapter is built into the `qedseal` binary
(`qedseal adapter elixir`). It works for Phoenix and Mix projects, and `qedseal init` picks
it when it finds `mix.exs`.

## Install

Elixir and Erlang/OTP, with StreamData as a test dependency (`mix deps.get`). Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `mix compile --warnings-as-errors`, plus `mix credo --strict` when Credo is in `mix.exs`.
- **T1** `mix test`, or `adapterConfig.testCommand`.
- **T2 properties** StreamData `property` blocks in `test/qed/<path>/x_qed_test.exs`. QEDseal runs each property by its line (`mix test file:line`) with `--seed`, and the spec reads the run count from `QEDSEAL_NUM_RUNS`.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `lib/shop/pricing.ex` is `test/qed/lib/shop/pricing_qed_test.exs`. This one is from
[fixtures/example-elixir](../../fixtures/example-elixir).

```elixir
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve test/qed/lib/shop/pricing_qed_test.exs`.

## Limits

- Dafny cannot translate to Elixir, so there is no T5.
- Functions are named with their module, like `Shop.Pricing.clamp`, and clauses of one function count as one function.

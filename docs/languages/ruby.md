# Ruby

QEDseal's Ruby adapter is built into the `qedseal` binary
(`qedseal adapter ruby`). It works for Rails and gems, and `qedseal init` picks
it when it finds `Gemfile`.

## Install

Ruby 3.1 or newer with Bundler (`bundle install`). Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `ruby -wc` on each Ruby file, plus RuboCop (`.rubocop.yml`), Standard (`.standard.yml`), Sorbet (`sorbet/config`) or Steep (`Steepfile`) when configured.
- **T1** `bundle exec rspec` when there is a `spec/` folder and RSpec in the Gemfile, `bin/rails test` in a Rails app, `bundle exec rake test` with a Rakefile, or `adapterConfig.testCommand`.
- **T2 properties** QEDseal's property runner, with plain methods in `test/qed/<path>/x.qed.rb` that return true, false or nil.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `lib/shop/pricing.rb` is `test/qed/lib/shop/pricing.qed.rb`. This one is from
[fixtures/example-ruby](../../fixtures/example-ruby).

```ruby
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve test/qed/lib/shop/pricing.qed.rb`.

## Limits

- Dafny cannot translate to Ruby, so there is no T5.
- Runner inputs are ints, bools and lists of ints.

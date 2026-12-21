defmodule Shop.Pricing do
  @moduledoc "The pricing rules QEDseal checks in this fixture."

  @doc "x limited to the range lo..hi (lo <= hi)."
  def clamp(x, lo, hi) do
    cond do
      x < lo -> lo
      x > hi -> hi
      true -> x
    end
  end

  @doc "A price in cents after a percentage discount, clamped to 0..100 percent."
  def discount(cents, percent) do
    p = clamp(percent, 0, 100)
    cents - div(cents * p, 100)
  end
end

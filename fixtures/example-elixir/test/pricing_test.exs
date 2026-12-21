defmodule Shop.PricingTest do
  use ExUnit.Case, async: true
  alias Shop.Pricing

  test "clamps into range" do
    assert Pricing.clamp(5, 0, 10) == 5
    assert Pricing.clamp(-3, 0, 10) == 0
    assert Pricing.clamp(42, 0, 10) == 10
  end

  test "discounts" do
    assert Pricing.discount(1000, 25) == 750
    assert Pricing.discount(1000, 150) == 0
  end
end

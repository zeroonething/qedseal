# frozen_string_literal: true

require "minitest/autorun"
require "shop/pricing"

class PricingTest < Minitest::Test
  def test_clamps_into_range
    assert_equal 5, Shop::Pricing.clamp(5, 0, 10)
    assert_equal 0, Shop::Pricing.clamp(-3, 0, 10)
    assert_equal 10, Shop::Pricing.clamp(42, 0, 10)
  end

  def test_discounts
    assert_equal 750, Shop::Pricing.discount(1000, 25)
    assert_equal 0, Shop::Pricing.discount(1000, 150)
  end
end

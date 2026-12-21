# frozen_string_literal: true

module Shop
  # The pricing rules QEDseal checks in this fixture.
  module Pricing
    module_function

    # x limited to the range lo..hi (lo <= hi).
    def clamp(x, lo, hi)
      if x < lo
        return lo
      end
      if x > hi
        return hi
      end
      x
    end

    # A price in cents after a percentage discount, clamped to 0..100 percent.
    def discount(cents, percent)
      p = clamp(percent, 0, 100)
      cents - (cents * p / 100)
    end
  end
end

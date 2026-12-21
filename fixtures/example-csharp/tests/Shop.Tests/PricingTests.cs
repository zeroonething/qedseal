using Shop;
using Xunit;

namespace Shop.Tests;

public class PricingTests
{
    [Fact]
    public void ClampsIntoRange()
    {
        Assert.Equal(5, Pricing.Clamp(5, 0, 10));
        Assert.Equal(0, Pricing.Clamp(-3, 0, 10));
        Assert.Equal(10, Pricing.Clamp(42, 0, 10));
    }

    [Fact]
    public void Discounts()
    {
        Assert.Equal(750, Pricing.Discount(1000, 25));
        Assert.Equal(0, Pricing.Discount(1000, 150));
    }
}

namespace Shop;

/// <summary>The pricing rules QEDseal checks in this fixture.</summary>
public static class Pricing
{
    /// <summary><paramref name="x"/> limited to the range lo..hi (lo &lt;= hi).</summary>
    public static int Clamp(int x, int lo, int hi)
    {
        if (x < lo)
        {
            return lo;
        }
        if (x > hi)
        {
            return hi;
        }
        return x;
    }

    /// <summary>A price in cents after a percentage discount, clamped to 0..100 percent.</summary>
    public static int Discount(int cents, int percent)
    {
        var p = Clamp(percent, 0, 100);
        return cents - cents * p / 100;
    }
}

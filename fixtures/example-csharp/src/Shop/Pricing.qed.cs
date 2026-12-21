// QEDseal spec for src/Shop/Pricing.cs: FsCheck properties a human approves
// with `qedseal spec approve src/Shop/Pricing.qed.cs`. QEDseal compiles it into
// the test project and runs it with the run's seed and run count (it writes
// both into each [Property] of its working copy).
using FsCheck.Xunit;

namespace Shop.Tests;

public class PricingQed
{
    // qedseal: runs=200
    // qedseal: property Clamp "the result is within the range"
    [Property]
    public bool WithinRange(short lo, ushort span, int x)
    {
        int hi = lo + span;
        int r = Pricing.Clamp(x, lo, hi);
        return lo <= r && r <= hi;
    }

    // qedseal: property Clamp "values in range are unchanged"
    [Property]
    public bool IdentityInRange(short lo, ushort span, ushort k)
    {
        int hi = lo + span;
        int x = lo + k % (span + 1);
        return Pricing.Clamp(x, lo, hi) == x;
    }

    // qedseal: property Clamp "values outside go to the nearest end"
    [Property]
    public bool NearestEnd(short lo, ushort span, ushort d0)
    {
        int hi = lo + span;
        int d = d0 + 1;
        return Pricing.Clamp(lo - d, lo, hi) == lo && Pricing.Clamp(hi + d, lo, hi) == hi;
    }

    // qedseal: t5 Clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
}

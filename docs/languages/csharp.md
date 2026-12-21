# C#

QEDseal's C# adapter is built into the `qedseal` binary
(`qedseal adapter csharp`). It works for ASP.NET Core and class libraries, and `qedseal init` picks
it when it finds a `.csproj` or `.sln`.

## Install

The .NET SDK (8 or newer). The test project needs `FsCheck.Xunit`. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `dotnet build`, which runs the analyzers your projects configure. `adapterConfig.lintCommand` adds another linter.
- **T1** `dotnet test`, or `adapterConfig.testCommand`.
- **T2 properties** FsCheck `[Property]` methods in `X.qed.cs` beside the source. `qedseal init` adds `DefaultItemExcludes` for `*.qed.cs` to `Directory.Build.props`, so specs never compile into the shipped assembly. QEDseal compiles the spec into your test project in its working copy and writes `MaxTest` and `Replay` into each `[Property]`.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T5** Dafny translates the model to C#. QEDseal compiles the translation and a generated xUnit test into the test project of its working copy. See [../dafny.md](../dafny.md).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/Shop/Pricing.cs` is `src/Shop/Pricing.qed.cs`. This one is from
[fixtures/example-csharp](../../fixtures/example-csharp).

```csharp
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/Shop/Pricing.qed.cs`.

## Limits

- Specs need a test project (one that references Microsoft.NET.Test.Sdk).
- T5 covers static methods.

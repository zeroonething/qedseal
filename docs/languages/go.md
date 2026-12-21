# Go

QEDseal's Go adapter is built into the `qedseal` binary
(`qedseal adapter go`). It works for Gin, Echo and net/http services, and `qedseal init` picks
it when it finds `go.mod`.

## Install

Go 1.22 or newer. Add rapid with `go get pgregory.net/rapid`. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `go build ./...` and `go vet ./...`, plus `golangci-lint run ./...` when a `.golangci.yml` (or .yaml, .toml, .json) exists, or `staticcheck ./...` when `staticcheck.conf` exists.
- **T1** `go test -count=1 ./...`, or `adapterConfig.testCommand`.
- **T2 properties** rapid tests in `x_qed_test.go` beside `x.go`, in the same package. QEDseal runs just the tests the function's property blocks declare, with `-rapid.seed` and `-rapid.checks` set from the run.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T5** Dafny translates the model to Go. QEDseal places the translation and its runtime under the module in its working copy and runs a generated `go test` that calls the shipped function and the model on the same inputs. Dafny's Go backend runs `goimports`, so install it with `go install golang.org/x/tools/cmd/goimports@latest`. See [../dafny.md](../dafny.md).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `pricing/clamp.go` is `pricing/clamp_qed_test.go`. This one is from
[fixtures/example-go](../../fixtures/example-go).

```go
// QEDseal spec for pricing/clamp.go: rapid properties a human approves with
// `qedseal spec approve pricing/clamp_qed_test.go`. QEDseal runs them with a
// fixed seed and run count (-rapid.seed, -rapid.checks).
package pricing

import (
	"testing"

	"pgregory.net/rapid"
)

// qedseal: runs=200
// qedseal: property Clamp "the result is within the range"
func TestQedClampWithinRange(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		x := rapid.IntRange(-20000, 20000).Draw(t, "x")
		got := Clamp(x, lo, hi)
		if got < lo || got > hi {
			t.Fatalf("Clamp(%d, %d, %d) = %d, outside the range", x, lo, hi, got)
		}
	})
}

// qedseal: property Clamp "values already in range are unchanged"
func TestQedClampIdentity(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		x := rapid.IntRange(lo, hi).Draw(t, "x")
		if got := Clamp(x, lo, hi); got != x {
			t.Fatalf("Clamp(%d, %d, %d) = %d, want %d", x, lo, hi, got, x)
		}
	})
}

// qedseal: property Clamp "values outside the range go to the nearest end"
func TestQedClampEnds(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		below := rapid.IntRange(-20000, lo).Draw(t, "below")
		above := rapid.IntRange(hi, 20000).Draw(t, "above")
		if got := Clamp(below, lo, hi); got != lo {
			t.Fatalf("Clamp(%d, %d, %d) = %d, want %d", below, lo, hi, got, lo)
		}
		if got := Clamp(above, lo, hi); got != hi {
			t.Fatalf("Clamp(%d, %d, %d) = %d, want %d", above, lo, hi, got, hi)
		}
	})
}

// qedseal: t5 Clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve pricing/clamp_qed_test.go`.

## Limits

- T5 covers top-level functions, not methods.
- Mutation testing rebuilds the package for each mutant, which Go's build cache keeps fast.

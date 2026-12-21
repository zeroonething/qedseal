# Languages

QEDseal checks TypeScript and JavaScript through the `@qedseal/typescript`
package, Python through `qedseal-python`, and 13 more languages through
adapters built into the `qedseal` binary. Every adapter speaks the same
protocol ([../adapter-protocol.md](../adapter-protocol.md)) and every built-in
one shares the same mutation engine and weakening rules, so a claim means the
same thing in each.

| Language | Page | Detected by |
| --- | --- | --- |
| TypeScript, JavaScript | [../../README.md#quick-start](../../README.md#quick-start) | `package.json`, `tsconfig.json` |
| Python | [../python-adapter.md](../python-adapter.md) | `pyproject.toml`, `setup.py`, `requirements.txt` |
| Go | [go.md](go.md) | `go.mod` |
| Rust | [rust.md](rust.md) | `Cargo.toml` |
| Java | [java.md](java.md) | `pom.xml`, `build.gradle` or `build.gradle.kts` |
| Kotlin | [kotlin.md](kotlin.md) | a Gradle or Maven build with Kotlin sources (`src/main/kotlin`) |
| C# | [csharp.md](csharp.md) | a `.csproj` or `.sln` |
| PHP | [php.md](php.md) | `composer.json` |
| Ruby | [ruby.md](ruby.md) | `Gemfile` |
| C | [c.md](c.md) | `CMakeLists.txt` or `Makefile` |
| C++ | [cpp.md](cpp.md) | `CMakeLists.txt` or `Makefile` with C++ sources |
| Scala | [scala.md](scala.md) | `build.sbt` |
| Swift | [swift.md](swift.md) | `Package.swift` |
| Dart | [dart.md](dart.md) | `pubspec.yaml` |
| Elixir | [elixir.md](elixir.md) | `mix.exs` |

## Specs in the built-in languages

A spec is an ordinary test file in your language. Marker comments, read
without running the file, say what it holds.

```text
// qedseal: runs=200 t4=clamp
// qedseal: property clamp "the result is within the range"
<the property, up to the next marker>
// qedseal: proof clamp
<a T4 proof harness, Rust and C>
// qedseal: t5 clamp args=int(-1000..1000), int(-1000..0), int(0..1000) requires=a1 <= a2
```

Ruby and Elixir write `#` instead of `//`. The function is the function or
method name, `clamp` for `Pricing.clamp`.

- `runs=` sets the run count. Lowering it later is a weakening finding.
- `property <function> "<name>"` starts a property. Changing or removing an
  approved one is a weakening finding.
- `args=<types>` after a property's name hands its inputs to QEDseal's own
  runner (PHP, Ruby, C, C++, Swift, Dart). The property is then a plain
  function that returns true, false, or nothing for an input outside its
  precondition. Types are `int(lo..hi)`, `nat(lo..hi)`, `bool` and
  `seq(int(lo..hi), maxLen)`.
- `proof <function>` starts a T4 harness, and `t4=<function>` opts in.
- `t5 <function> args=<types> requires=<expression>` opts in to T5 and gives
  the inputs of the differential test. `requires=` is the model's precondition
  in your language over `a0`, `a1` and so on, and inputs outside it are not
  compared.

`qedseal spec draft --function <name>` writes a placeholder in the right
place, which fails on purpose until someone writes real properties. A human
approves the file with `qedseal spec approve <file>`.

## What counts as a pass

An exit code of 0 is not enough. QEDseal checks that every approved property
really ran, by name or by count from the test runner's own report, or by a line
its own runner prints after the last input. A filter that matches nothing, or
code that calls `exit(0)` halfway, is could-not-tell.

## Mutation testing

For the built-in languages, QEDseal mutates only the function's own lines.
It flips relational, equality, arithmetic and logical operators, removes
negations, forces branch conditions true and false, empties `if` bodies,
replaces returned values with 0, swaps `min` and `max`, flips booleans and
bumps integer literals. Mutants are picked from the run seed, 24 at most per
function by default (`adapterConfig.mutationMaxMutants`), and each one is
built and tested in a temporary copy of the repository. A mutant that does
not compile is left out of the score, and one the checks catch by failing or
timing out is killed. Below `settings.mutationThreshold` (80% by default) T2 is
refused.

Some mutants can't be killed because they don't change behaviour, like
`x < lo` turning into `x <= lo` in a clamp. That is why the threshold is not
100%.

## Toolchains

Each adapter runs the tools your project already uses. A missing compiler,
build tool or library gives could-not-tell with what to install, never a pass.
`qedseal doctor` lists what it finds. Child tools get a scrubbed environment
(PATH, HOME, locale, temp dirs and the variables that locate toolchains, like
JAVA_HOME and GOPATH), so tokens and cloud credentials never reach them.

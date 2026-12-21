//! Weakening rules for the languages served by built-in adapters.

use qedseal::core::types::WeakeningKind;
use qedseal::weaken::compare_file;

fn kinds(path: &str, base: &str, head: &str) -> Vec<WeakeningKind> {
    compare_file(path, Some(base), Some(head))
        .unwrap()
        .into_iter()
        .map(|f| f.kind)
        .collect()
}

fn has(path: &str, base: &str, head: &str, kind: WeakeningKind) {
    let k = kinds(path, base, head);
    assert!(k.contains(&kind), "{path}: expected {kind:?}, got {k:?}");
}

fn clean(path: &str, base: &str, head: &str) {
    let k = kinds(path, base, head);
    assert!(k.is_empty(), "{path}: expected no findings, got {k:?}");
}

use WeakeningKind::*;

#[test]
fn go_rules() {
    let base = "package p\nfunc TestClamp(t *testing.T) {\n\tif Clamp(1, 2, 3) != 2 {\n\t\tt.Errorf(\"bad\")\n\t}\n\trequire.Equal(t, 2, Clamp(1, 2, 3))\n}\n";
    clean("p/c_test.go", base, base);
    has(
        "p/c_test.go",
        base,
        &base.replace("\trequire.Equal(t, 2, Clamp(1, 2, 3))\n", ""),
        AssertionRemoved,
    );
    has(
        "p/c_test.go",
        base,
        &base.replace(
            "require.Equal(t, 2, Clamp(1, 2, 3))",
            "require.NotNil(t, Clamp(1, 2, 3))",
        ),
        AssertionLoosened,
    );
    has(
        "p/c_test.go",
        base,
        &base.replace("{\n\tif", "{\n\tt.Skip(\"later\")\n\tif"),
        TestSkipped,
    );
    has("p/c_test.go", base, "package p\n", TestRemoved);
    has(
        "p/c.go",
        "package p\nfunc f() {}\n",
        "package p\n//nolint:gocyclo\nfunc f() {}\n",
        LintDisableAdded,
    );
    has(
        "p/c.go",
        "package p\nfunc f(x int) {}\n",
        "package p\nfunc f(x interface{}) {}\n",
        TypeEscapeAdded,
    );
}

#[test]
fn rust_inline_tests_and_allow() {
    let base = "pub fn clamp() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        assert_eq!(super::clamp(), ());\n    }\n}\n";
    clean("src/pricing.rs", base, base);
    has(
        "src/pricing.rs",
        base,
        &base.replace("    #[test]\n", "    #[test]\n    #[ignore]\n"),
        TestSkipped,
    );
    has(
        "src/pricing.rs",
        base,
        &base.replace("assert_eq!(super::clamp(), ())", "assert!(true)"),
        AssertionLoosened,
    );
    has(
        "src/pricing.rs",
        base,
        &format!("#[allow(clippy::all)]\n{base}"),
        LintDisableAdded,
    );
    has(
        "src/pricing.rs",
        base,
        &base.replace("pub fn clamp() {}", "pub fn clamp() { unsafe { } }"),
        TypeEscapeAdded,
    );
}

#[test]
fn jvm_rules() {
    let base = "class PricingTest {\n    @Test\n    void clamps() {\n        assertEquals(2, Pricing.clamp(1, 2, 3));\n    }\n}\n";
    let path = "src/test/java/shop/PricingTest.java";
    clean(path, base, base);
    has(
        path,
        base,
        &base.replace("    @Test\n", "    @Test\n    @Disabled\n"),
        TestSkipped,
    );
    has(
        path,
        base,
        &base.replace(
            "assertEquals(2, Pricing.clamp(1, 2, 3))",
            "assertNotNull(Pricing.clamp(1, 2, 3))",
        ),
        AssertionLoosened,
    );
    let kt = "class PricingTest {\n    @Test\n    fun clamps() {\n        assertEquals(2, clamp(1, 2, 3))\n    }\n}\n";
    has(
        "src/test/kotlin/shop/PricingTest.kt",
        kt,
        &kt.replace("        assertEquals(2, clamp(1, 2, 3))\n", ""),
        AssertionRemoved,
    );
}

#[test]
fn csharp_php_ruby_rules() {
    let cs = "public class PricingTests {\n    [Fact]\n    public void Clamps() {\n        Assert.Equal(2, Pricing.Clamp(1, 2, 3));\n    }\n}\n";
    let p = "tests/Shop.Tests/PricingTests.cs";
    clean(p, cs, cs);
    has(
        p,
        cs,
        &cs.replace("[Fact]", "[Fact(Skip = \"flaky\")]"),
        TestSkipped,
    );
    has(
        p,
        cs,
        &cs.replace(
            "Assert.Equal(2, Pricing.Clamp(1, 2, 3))",
            "Assert.True(Pricing.Clamp(1, 2, 3) > 0)",
        ),
        AssertionLoosened,
    );
    let php = "<?php\nclass PricingTest extends TestCase {\n    public function testClamp(): void {\n        $this->assertSame(2, clamp(1, 2, 3));\n    }\n}\n";
    has(
        "tests/PricingTest.php",
        php,
        &php.replace(
            "{\n        $this",
            "{\n        $this->markTestSkipped('x');\n        $this",
        ),
        TestSkipped,
    );
    has(
        "src/Pricing.php",
        "<?php\nfunction f() {}\n",
        "<?php\n// @phpstan-ignore-next-line\nfunction f() {}\n",
        LintDisableAdded,
    );
    let rb = "RSpec.describe 'clamp' do\n  it 'clamps' do\n    expect(clamp(1, 2, 3)).to eq(2)\n  end\nend\n";
    let rp = "spec/pricing_spec.rb";
    clean(rp, rb, rb);
    has(
        rp,
        rb,
        &rb.replace("  it 'clamps'", "  xit 'clamps'"),
        TestSkipped,
    );
    has(
        rp,
        rb,
        &rb.replace(".to eq(2)", ".to be_truthy"),
        AssertionLoosened,
    );
    has(
        "lib/pricing.rb",
        "def f; end\n",
        "# rubocop:disable Metrics\ndef f; end\n",
        LintDisableAdded,
    );
}

#[test]
fn c_scala_swift_dart_elixir_rules() {
    let cpp = "TEST(Clamp, Works) {\n    EXPECT_EQ(2, clamp(1, 2, 3));\n}\n";
    has(
        "tests/clamp_test.cpp",
        cpp,
        &cpp.replace("Works", "DISABLED_Works"),
        TestSkipped,
    );
    has(
        "tests/clamp_test.cpp",
        cpp,
        &cpp.replace(
            "EXPECT_EQ(2, clamp(1, 2, 3))",
            "EXPECT_TRUE(clamp(1, 2, 3))",
        ),
        AssertionLoosened,
    );
    let sc = "class PricingSpec extends AnyFunSuite {\n  test(\"clamps\") {\n    assert(Pricing.clamp(1, 2, 3) == 2)\n  }\n}\n";
    let sp = "src/test/scala/shop/PricingSpec.scala";
    clean(sp, sc, sc);
    has(
        sp,
        sc,
        &sc.replace("  test(\"clamps\")", "  ignore(\"clamps\")"),
        TestSkipped,
    );
    let sw = "final class PricingTests: XCTestCase {\n    func testClamp() {\n        XCTAssertEqual(clamp(1, 2, 3), 2)\n    }\n}\n";
    let swp = "Tests/ShopTests/PricingTests.swift";
    clean(swp, sw, sw);
    has(
        swp,
        sw,
        &sw.replace(
            "XCTAssertEqual(clamp(1, 2, 3), 2)",
            "XCTAssertNotNil(clamp(1, 2, 3))",
        ),
        AssertionLoosened,
    );
    let da =
        "void main() {\n  test('clamps', () {\n    expect(clamp(1, 2, 3), equals(2));\n  });\n}\n";
    clean("test/pricing_test.dart", da, da);
    has(
        "test/pricing_test.dart",
        da,
        &da.replace("  });", "  }, skip: true);"),
        TestSkipped,
    );
    has(
        "test/pricing_test.dart",
        da,
        &da.replace("equals(2)", "isNotNull"),
        AssertionLoosened,
    );
    let ex = "defmodule PricingTest do\n  use ExUnit.Case\n\n  test \"clamps\" do\n    assert Pricing.clamp(1, 2, 3) == 2\n  end\nend\n";
    let ep = "test/pricing_test.exs";
    clean(ep, ex, ex);
    has(
        ep,
        ex,
        &ex.replace("  test \"clamps\"", "  @tag :skip\n  test \"clamps\""),
        TestSkipped,
    );
    has(
        ep,
        ex,
        &ex.replace("    assert Pricing.clamp(1, 2, 3) == 2\n", ""),
        AssertionRemoved,
    );
}

#[test]
fn native_spec_rules() {
    let spec = "package p\n// qedseal: runs=200 t4=Clamp\n// qedseal: property Clamp \"in range\"\nfunc TestQedClamp(t *testing.T) {\n\trapid.Check(t, func(t *rapid.T) {})\n}\n";
    let p = "p/clamp_qed_test.go";
    clean(p, spec, spec);
    has(
        p,
        spec,
        &spec.replace("runs=200", "runs=50"),
        RunCountLowered,
    );
    has(p, spec, &spec.replace(" t4=Clamp", ""), PropertyRemoved);
    has(
        p,
        spec,
        &spec.replace("func(t *rapid.T) {}", "func(t *rapid.T) { return }"),
        PropertyChanged,
    );
    assert!(
        compare_file(p, Some(spec), None)
            .unwrap()
            .iter()
            .any(|f| f.kind == SpecDeleted)
    );
}

/// Skips that come from around a test, and test styles the first version of
/// these rules did not see.
#[test]
fn container_skips_and_other_test_styles() {
    let java = "class PricingTest {\n    @Test\n    void clamps() {\n        assertEquals(2, Pricing.clamp(1, 2, 3));\n    }\n}\n";
    let p = "src/test/java/shop/PricingTest.java";
    has(p, java, &format!("@Disabled\n{java}"), TestSkipped);
    has(
        p,
        java,
        &format!("@EnabledIfSystemProperty(named = \"x\", matches = \"y\")\n{java}"),
        TestSkipped,
    );

    let cs = "[TestClass]\npublic class PricingTests {\n    [TestMethod]\n    public void Clamps() {\n        Assert.AreEqual(2, Pricing.Clamp(1, 2, 3));\n    }\n}\n";
    has(
        "tests/Shop.Tests/PricingTests.cs",
        cs,
        &format!("[Ignore]\n{cs}"),
        TestSkipped,
    );

    let rb = "RSpec.describe 'clamp' do\n  describe 'range' do\n    it 'clamps' do\n      expect(clamp(1, 2, 3)).to eq(2)\n    end\n  end\nend\n";
    clean("spec/pricing_spec.rb", rb, rb);
    has(
        "spec/pricing_spec.rb",
        rb,
        &rb.replace("  describe 'range'", "  xdescribe 'range'"),
        TestSkipped,
    );
    has(
        "spec/pricing_spec.rb",
        rb,
        &rb.replace("      expect", "      skip 'later'\n      expect"),
        TestSkipped,
    );

    let ex = "defmodule PricingTest do\n  use ExUnit.Case\n\n  test \"clamps\" do\n    assert Pricing.clamp(1, 2, 3) == 2\n  end\nend\n";
    has(
        "test/pricing_test.exs",
        ex,
        &ex.replace(
            "  use ExUnit.Case\n",
            "  use ExUnit.Case\n  @moduletag :skip\n",
        ),
        TestSkipped,
    );
    has(
        "test/pricing_test.exs",
        ex,
        &ex.replace(
            "  test \"clamps\"",
            "  @tag :skip\n  @tag :slow\n  test \"clamps\"",
        ),
        TestSkipped,
    );

    let da = "void main() {\n  group('pricing', () {\n    test('clamps', () {\n      expect(clamp(1, 2, 3), equals(2));\n    });\n  });\n}\n";
    clean("test/pricing_test.dart", da, da);
    has(
        "test/pricing_test.dart",
        da,
        &da.replace("  });\n}\n", "  }, skip: true);\n}\n"),
        TestSkipped,
    );

    let go =
        "package p\n\nfunc TestClamp(t *testing.T) {\n\trequire.Equal(t, 2, Clamp(1, 2, 3))\n}\n";
    has(
        "p/c_test.go",
        go,
        &format!("//go:build never\n\n{go}"),
        TestSkipped,
    );
    let short = go.replace(
        "{\n\trequire",
        "{\n\tif testing.Short() {\n\t\tt.Skip(\"slow\")\n\t}\n\trequire",
    );
    has(
        "p/c_test.go",
        &short,
        &short.replace("\trequire.Equal(t, 2, Clamp(1, 2, 3))\n", ""),
        AssertionRemoved,
    );

    let rs = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        assert_eq!(super::clamp(1, 2, 3), 2);\n    }\n}\n";
    has(
        "src/pricing.rs",
        rs,
        &rs.replace("#[cfg(test)]", "#[cfg(all(test, feature = \"never\"))]"),
        TestSkipped,
    );
    has(
        "src/pricing.rs",
        rs,
        &rs.replace(
            "        assert_eq!(super::clamp(1, 2, 3), 2);\n",
            "        /* assert_eq!(super::clamp(1, 2, 3), 2); */\n",
        ),
        AssertionRemoved,
    );

    let pest = "<?php\n\nit('clamps', function () {\n    expect(clamp(1, 2, 3))->toBe(2);\n});\n";
    clean("tests/PricingTest.php", pest, pest);
    has("tests/PricingTest.php", pest, "<?php\n", TestRemoved);
    has(
        "tests/PricingTest.php",
        pest,
        &pest.replace("});", "})->skip();"),
        TestSkipped,
    );

    let catch = "#include <catch2/catch_test_macros.hpp>\n\nTEST_CASE(\"clamps\", \"[pricing]\") {\n    REQUIRE(clamp(1, 2, 3) == 2);\n}\n";
    clean("tests/clamp_test.cpp", catch, catch);
    has(
        "tests/clamp_test.cpp",
        catch,
        "#include <catch2/catch_test_macros.hpp>\n",
        TestRemoved,
    );
    has(
        "tests/clamp_test.cpp",
        catch,
        &catch.replace("[pricing]", "[.pricing]"),
        TestSkipped,
    );
    has(
        "tests/clamp_test.cpp",
        catch,
        &catch
            .replace("TEST_CASE", "/* TEST_CASE")
            .replace("}\n", "} */\n"),
        TestRemoved,
    );
    has(
        "tests/clamp_test.cpp",
        catch,
        &catch
            .replace("TEST_CASE", "#if 0\nTEST_CASE")
            .replace("}\n", "}\n#endif\n"),
        TestSkipped,
    );

    let c = "#include <assert.h>\n\nint main(void) {\n    expect_eq(clamp(1, 2, 3), 2);\n    assert(clamp(5, 2, 3) == 3);\n    return 0;\n}\n";
    clean("tests/clamp_test.c", c, c);
    has(
        "tests/clamp_test.c",
        c,
        &c.replace("    assert(clamp(5, 2, 3) == 3);\n", ""),
        AssertionRemoved,
    );

    let munit = "class PricingSuite extends munit.FunSuite {\n  test(\"clamps\") {\n    assertEquals(Pricing.clamp(1, 2, 3), 2)\n  }\n}\n";
    let sp = "src/test/scala/shop/PricingSuite.scala";
    has(
        sp,
        munit,
        &munit.replace("    assertEquals(Pricing.clamp(1, 2, 3), 2)\n", ""),
        AssertionRemoved,
    );
    let flat = "class PricingSpec extends AnyFlatSpec {\n  \"clamp\" should \"stay in range\" in {\n    assert(Pricing.clamp(1, 2, 3) == 2)\n  }\n}\n";
    clean(sp, flat, flat);
    has(
        sp,
        flat,
        "class PricingSpec extends AnyFlatSpec {\n}\n",
        TestRemoved,
    );
    has(
        sp,
        flat,
        &flat.replace("\" in {", "\" ignore {"),
        TestSkipped,
    );
}

#[test]
fn narrowing_t5_inputs_is_a_weakening() {
    let spec = "package p\n// qedseal: t5 Clamp args=int(-1000..1000) requires=a0 > 0\n";
    let p = "p/clamp_qed_test.go";
    clean(p, spec, spec);
    has(
        p,
        spec,
        &spec.replace("int(-1000..1000)", "int(0..0)"),
        PropertyChanged,
    );
}

/// Ordinary edits that change no evidence must not refuse a run.
#[test]
fn harmless_edits_are_not_findings() {
    let go = "//go:build linux\n\npackage p\n\nfunc TestClamp(t *testing.T) {\n\trequire.Equal(t, 2, Clamp(1, 2, 3))\n}\n";
    clean(
        "p/c_test.go",
        go,
        &go.replace("//go:build linux", "//go:build linux || darwin"),
    );
    clean(
        "p/c_test.go",
        &go.replace("//go:build linux", "// +build linux"),
        go,
    );
    clean(
        "p/c_test.go",
        &go.replace("//go:build linux", "// +build linux darwin"),
        &go.replace("//go:build linux", "//go:build linux || darwin"),
    );
    has(
        "p/c_test.go",
        go,
        &go.replace("//go:build linux", "//go:build never"),
        TestSkipped,
    );
    has(
        "p/c_test.go",
        go,
        &go.replace("//go:build linux", "//go:build linux && never"),
        TestSkipped,
    );
    has(
        "p/c_test.go",
        &go.replace("//go:build linux", "//go:build linux || darwin"),
        go,
        TestSkipped,
    );

    let rb = "RSpec.describe 'orders' do\n  it 'waits' do\n    order = build(:order)\n    expect(order).to eq(1)\n  end\nend\n";
    clean(
        "spec/order_spec.rb",
        rb,
        &rb.replace(
            "    order = build",
            "    pending = build(:order)\n    skip = 2\n    order = build",
        ),
    );
    has(
        "spec/order_spec.rb",
        rb,
        &rb.replace("    order = build", "    skip\n    order = build"),
        TestSkipped,
    );
    has(
        "spec/order_spec.rb",
        rb,
        &rb.replace(
            "    order = build",
            "    pending 'later'\n    order = build",
        ),
        TestSkipped,
    );

    let c = "#include <assert.h>\n\nstatic void expect_eq(int got, int want) {\n    if (got != want) failures++;\n}\n\nint main(void) {\n    expect_eq(clamp(1, 2, 3), 2);\n    assert(clamp(5, 2, 3) == 3);\n    return 0;\n}\n";
    let p = "tests/clamp_test.c";
    clean(p, c, &c.replace("expect_eq", "check_same"));
    clean(
        p,
        c,
        &c.replace("    assert(clamp(5, 2, 3) == 3);\n", "    test_high();\n")
            .replace(
                "int main",
                "static void test_high(void) {\n    assert(clamp(5, 2, 3) == 3);\n}\n\nint main",
            ),
    );
    clean(
        p,
        c,
        &c.replace(
            "assert(clamp(5, 2, 3) == 3);",
            "assert(\n        clamp(5, 2, 3) ==\n        3);",
        ),
    );
    has(
        p,
        c,
        &c.replace("    expect_eq(clamp(1, 2, 3), 2);\n", ""),
        AssertionRemoved,
    );
    has(
        p,
        c,
        &c.replace("clamp(5, 2, 3) == 3", "clamp(5, 2, 3)"),
        AssertionLoosened,
    );
    has(
        p,
        c,
        &c.replace(
            "    assert(clamp(5, 2, 3) == 3);\n",
            "#if 0\n    assert(clamp(5, 2, 3) == 3);\n#endif\n",
        ),
        AssertionRemoved,
    );

    let rs = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        assert_eq!(super::clamp(1, 2, 3), 2);\n    }\n}\n";
    clean(
        "src/pricing.rs",
        rs,
        &rs.replace("#[cfg(test)]", "#[cfg(any(test, kani))]"),
    );
    clean(
        "src/pricing.rs",
        rs,
        &rs.replace(
            "assert_eq!(super::clamp(1, 2, 3), 2)",
            "assert_eq!(\n            super::clamp(1, 2, 3),\n            2\n        )",
        ),
    );
}

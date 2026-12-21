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
        TestRemoved,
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

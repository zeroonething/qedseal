<?php

declare(strict_types=1);

namespace Shop\Tests;

use PHPUnit\Framework\TestCase;
use Shop\Pricing;

final class PricingTest extends TestCase
{
    public function testClampsIntoRange(): void
    {
        $this->assertSame(5, Pricing::clamp(5, 0, 10));
        $this->assertSame(0, Pricing::clamp(-3, 0, 10));
        $this->assertSame(10, Pricing::clamp(42, 0, 10));
    }

    public function testDiscounts(): void
    {
        $this->assertSame(750, Pricing::discount(1000, 25));
        $this->assertSame(0, Pricing::discount(1000, 150));
    }
}

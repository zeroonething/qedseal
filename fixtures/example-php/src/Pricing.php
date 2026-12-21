<?php

declare(strict_types=1);

namespace Shop;

/** The pricing rules QEDseal checks in this fixture. */
final class Pricing
{
    /** $x limited to the range $lo..$hi ($lo <= $hi). */
    public static function clamp(int $x, int $lo, int $hi): int
    {
        if ($x < $lo) {
            return $lo;
        }
        if ($x > $hi) {
            return $hi;
        }
        return $x;
    }

    /** A price in cents after a percentage discount, clamped to 0..100 percent. */
    public static function discount(int $cents, int $percent): int
    {
        $p = self::clamp($percent, 0, 100);
        return $cents - intdiv($cents * $p, 100);
    }
}

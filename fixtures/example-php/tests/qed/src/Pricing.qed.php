<?php

// QEDseal spec for src/Pricing.php. Each property is a function that returns
// true when it holds, false when it fails, and null for an input outside its
// precondition; QEDseal generates the inputs (`args=` on the marker) from the
// run's seed. A human approves it with
// `qedseal spec approve tests/qed/src/Pricing.qed.php`.

declare(strict_types=1);

use Shop\Pricing;

// qedseal: runs=200
// qedseal: property clamp "the result is within the range" args=int(-10000..10000), int(0..10000), int(-20000..20000)
function qed_clamp_within_range(int $lo, int $span, int $x): bool
{
    $hi = $lo + $span;
    $r = Pricing::clamp($x, $lo, $hi);
    return $lo <= $r && $r <= $hi;
}

// qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
function qed_clamp_identity(int $lo, int $hi, int $x): ?bool
{
    if (!($lo <= $x && $x <= $hi)) {
        return null;
    }
    return Pricing::clamp($x, $lo, $hi) === $x;
}

// qedseal: property clamp "values outside go to the nearest end" args=int(-10000..10000), int(0..10000), int(1..10000)
function qed_clamp_nearest_end(int $lo, int $span, int $d): bool
{
    $hi = $lo + $span;
    return Pricing::clamp($lo - $d, $lo, $hi) === $lo && Pricing::clamp($hi + $d, $lo, $hi) === $hi;
}

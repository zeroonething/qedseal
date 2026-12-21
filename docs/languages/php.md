# PHP

QEDseal's PHP adapter is built into the `qedseal` binary
(`qedseal adapter php`). It works for Laravel, Symfony and Composer packages, and `qedseal init` picks
it when it finds `composer.json`.

## Install

PHP 8.2 or newer and Composer, with PHPUnit or Pest as a dev dependency (`composer install`). Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `php -l` on the project's PHP files, plus PHPStan or Psalm when configured (`phpstan.neon`, `psalm.xml`).
- **T1** `vendor/bin/phpunit` or `vendor/bin/pest`, or `adapterConfig.testCommand`.
- **T2 properties** QEDseal's property runner. A spec in `tests/qed/<path>/X.qed.php` holds plain functions that return true when the property holds, false when it fails and null for an input outside its precondition. The marker's `args=` gives the input types, and QEDseal generates the inputs from the run's seed.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/Pricing.php` is `tests/qed/src/Pricing.qed.php`. This one is from
[fixtures/example-php](../../fixtures/example-php).

```php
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve tests/qed/src/Pricing.qed.php`.

## Limits

- Dafny cannot translate to PHP, so there is no T5.
- Runner inputs are ints, bools and lists of ints.

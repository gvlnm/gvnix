// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// MIT licence, verbatim (the vendored tree is read-only): "Copyright (c) uutils
// developers — Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software …" See vendor/uutils-coreutils/LICENSE.

// upstream: src/uu/seq/src/number.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// Adapted (08 §1.1 approach 2): the struct, its doc, and its three methods are
// upstream's; `ExtendedBigDecimal` (which is built on the `bigdecimal` crate, not
// allowed for applets — 04 §1) becomes our own [`Num`], and the `num_traits` calls
// (`Zero`) become plain methods.

use crate::dec::Dec;
use crate::num::Num;

/// A number with a specified number of integer and fractional digits.
///
/// This struct can be used to represent a number along with information
/// on how many significant digits to use when displaying the number.
/// The [`PreciseNumber::num_integral_digits`] field also includes the width needed to
/// display the "-" character for a negative number.
/// [`PreciseNumber::num_fractional_digits`] provides the number of decimal digits after
/// the decimal point (a.k.a. precision), or None if that number cannot intuitively be
/// obtained (i.e. hexadecimal floats).
/// Note: Those 2 fields should not necessarily be interpreted literally, but as matching
/// GNU `seq` behavior: the exact way of guessing desired precision from user input is a
/// matter of interpretation.
///
/// You can get an instance of this struct by calling [`crate::upstream::numberparse::parse_operand`].
#[derive(Debug, Clone)]
pub struct PreciseNumber {
    pub number: Num,
    pub num_integral_digits: usize,
    pub num_fractional_digits: Option<usize>,
}

impl PreciseNumber {
    pub fn new(
        number: Num,
        num_integral_digits: usize,
        num_fractional_digits: Option<usize>,
    ) -> PreciseNumber {
        PreciseNumber {
            number,
            num_integral_digits,
            num_fractional_digits,
        }
    }

    /// The integer number one: FIRST and INCREMENT both default to it (spec card §2).
    pub fn one() -> PreciseNumber {
        PreciseNumber {
            number: Num::Dec(Dec::one()),
            num_integral_digits: 1,
            num_fractional_digits: Some(0),
        }
    }

    /// Decide whether this number is zero (either positive or negative).
    pub fn is_zero(&self) -> bool {
        self.number.is_zero()
    }
}

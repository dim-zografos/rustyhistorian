// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use num_bigint::{BigInt, BigUint, Sign};
use serde::Serialize;

use crate::{Error, Measurement, QualityClass, TimeRange, Value};

const BINARY64_FRACTION_BITS: usize = 52;
const BINARY64_UNIT_EXPONENT: usize = 1074;
const BINARY64_HIDDEN_BIT: u64 = 1 << BINARY64_FRACTION_BITS;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AggregateStatus {
    Valid,
    Partial,
    Missing,
    Invalid,
}

/// Numeric statistics for one range over one committed history cut.
#[derive(Clone, Debug, Serialize)]
pub struct NumericAggregate {
    pub range: TimeRange,
    pub status: AggregateStatus,
    pub eligible: u32,
    pub excluded: u32,
    pub minimum: Option<Measurement>,
    pub maximum: Option<Measurement>,
    pub average: Option<f64>,
}

impl NumericAggregate {
    pub(crate) fn summarize(range: TimeRange, rows: &[Measurement]) -> Result<Self, Error> {
        let mut eligible = 0;
        let mut excluded = 0;
        let mut minimum: Option<(&Measurement, BigInt)> = None;
        let mut maximum: Option<(&Measurement, BigInt)> = None;
        let mut total = BigInt::ZERO;

        for row in rows {
            let (QualityClass::Good, Some(value)) =
                (row.event.quality.class, row.event.value.as_ref())
            else {
                excluded += 1;
                continue;
            };
            eligible += 1;
            let units = exact_units(value)?;
            total += &units;
            if minimum.as_ref().is_none_or(|(_, least)| &units < least) {
                minimum = Some((row, units.clone()));
            }
            if maximum.as_ref().is_none_or(|(_, most)| &units > most) {
                maximum = Some((row, units));
            }
        }

        let status = match (eligible, excluded) {
            (0, 0) => AggregateStatus::Missing,
            (0, _) => AggregateStatus::Invalid,
            (_, 0) => AggregateStatus::Valid,
            _ => AggregateStatus::Partial,
        };
        Ok(Self {
            range,
            status,
            eligible,
            excluded,
            minimum: minimum.map(|(row, _)| row.clone()),
            maximum: maximum.map(|(row, _)| row.clone()),
            average: (eligible != 0)
                .then(|| rounded_mean(total, u64::from(eligible)))
                .transpose()?,
        })
    }
}

// Express each finite input in exact units of the smallest positive binary64 value.
pub(crate) fn exact_units(value: &Value) -> Result<BigInt, Error> {
    match *value {
        Value::Signed(value) => Ok(BigInt::from(value) << BINARY64_UNIT_EXPONENT),
        Value::Unsigned(value) => Ok(BigInt::from(value) << BINARY64_UNIT_EXPONENT),
        Value::Float(value) if value.is_finite() => {
            let bits = value.to_bits();
            let exponent = ((bits >> BINARY64_FRACTION_BITS) & 0x7ff) as usize;
            let fraction = bits & (BINARY64_HIDDEN_BIT - 1);
            let significand = if exponent == 0 {
                fraction
            } else {
                fraction | BINARY64_HIDDEN_BIT
            };
            let units = BigInt::from(significand) << exponent.saturating_sub(1);
            Ok(if value.is_sign_negative() {
                -units
            } else {
                units
            })
        }
        _ => Err(Error::Integrity("invalid value in numeric aggregate")),
    }
}

pub(crate) fn rounded_mean(total: BigInt, count: u64) -> Result<f64, Error> {
    let (sign, magnitude) = total.into_parts();
    let whole_units = &magnitude / count;
    let precision = (BINARY64_FRACTION_BITS + 1) as u64;
    let shift = whole_units.bits().saturating_sub(precision) as usize;
    let significand = u64::try_from(whole_units >> shift)
        .map_err(|_| Error::Integrity("aggregate significand exceeded binary64 precision"))?;

    // Double the exact remainder to test the midpoint, also when the mean is subnormal.
    let divisor = BigUint::from(count) << shift;
    let remainder = magnitude - &divisor * significand;
    let half = (remainder << 1_usize).cmp(&divisor);
    let round_up = half.is_gt() || (half.is_eq() && significand & 1 == 1);
    let rounded = significand + u64::from(round_up);

    // Adding the hidden bit provides the normal exponent bias and propagates a rounding carry.
    let magnitude_bits = ((shift as u64) << BINARY64_FRACTION_BITS) + rounded;
    let sign_bit = u64::from(sign == Sign::Minus) << 63;
    let average = f64::from_bits(sign_bit | magnitude_bits);
    if average.is_finite() {
        Ok(average)
    } else {
        Err(Error::Integrity(
            "aggregate mean exceeded the finite input range",
        ))
    }
}

use rust_decimal::{Decimal, RoundingStrategy};

pub const ZERO: Decimal = Decimal::ZERO;

/// Round half-up to 4 decimal places (matches Django QUANT_4 / numeric(18,4)).
pub fn q4(val: Decimal) -> Decimal {
    let rounded = val.round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
    // Normalize exact scale to 4 digits so JSON strings match Django ("10.0000").
    format!("{rounded:.4}")
        .parse::<Decimal>()
        .unwrap_or(rounded)
}

/// Round half-up to 2 decimal places (display AZN money).
pub fn q2(val: Decimal) -> Decimal {
    let rounded = val.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    format!("{rounded:.2}")
        .parse::<Decimal>()
        .unwrap_or(rounded)
}

pub fn fmt4(val: Decimal) -> String {
    format!("{:.4}", q4(val))
}

pub fn fmt2(val: Decimal) -> String {
    format!("{:.2}", q2(val))
}

pub fn parse_decimal_field(raw: &serde_json::Value, field: &str) -> Result<Decimal, String> {
    match raw {
        serde_json::Value::String(s) => s
            .trim()
            .parse::<Decimal>()
            .map_err(|_| format!("Invalid decimal value for '{field}'.")),
        serde_json::Value::Number(n) => n
            .to_string()
            .parse::<Decimal>()
            .map_err(|_| format!("Invalid decimal value for '{field}'.")),
        _ => Err(format!("Expected decimal string or number for '{field}'.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn q2_rounds_half_away_from_zero() {
        assert_eq!(fmt2("9.9999".parse().unwrap()), "10.00");
        assert_eq!(fmt2("2.3450".parse().unwrap()), "2.35");
        assert_eq!(fmt2("-0.0050".parse().unwrap()), "-0.01");
        assert_eq!(fmt2("-0.0001".parse().unwrap()), "0.00");
        assert_eq!(fmt2("0.0000".parse().unwrap()), "0.00");
        assert_eq!(fmt2("11995.8449".parse().unwrap()), "11995.84");
        assert_eq!(fmt2("11995.8450".parse().unwrap()), "11995.85");
    }

    #[test]
    fn q4_preserves_four_decimals_and_rounds_midpoint() {
        assert_eq!(fmt4("10".parse().unwrap()), "10.0000");
        assert_eq!(fmt4("1.23455".parse().unwrap()), "1.2346");
        assert_eq!(fmt4("-1.23455".parse().unwrap()), "-1.2346");
        assert_eq!(fmt4("1600.0000".parse().unwrap()), "1600.0000");
    }

    #[test]
    fn parse_decimal_field_accepts_strings_and_numbers_rejects_bad() {
        assert_eq!(
            parse_decimal_field(&json!(" 12.3400 "), "qty").unwrap(),
            "12.3400".parse::<Decimal>().unwrap()
        );
        assert_eq!(
            parse_decimal_field(&json!(5), "qty").unwrap(),
            "5".parse::<Decimal>().unwrap()
        );
        assert!(parse_decimal_field(&json!("abc"), "qty").is_err());
        assert!(parse_decimal_field(&json!(null), "qty").is_err());
    }
}

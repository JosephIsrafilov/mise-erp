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

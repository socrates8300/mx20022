//! Shared calendar and timestamp checks for generated types, rules and translations.

/// Parse a 2-digit decimal field from a byte slice at `offset` and validate
/// that it falls in `[min, max]`.  Returns `Err` with a descriptive message
/// on failure.
fn parse_two_digits(s: &[u8], offset: usize, field: &str, min: u8, max: u8) -> Result<u8, String> {
    let a = s[offset];
    let b = s[offset + 1];
    if !a.is_ascii_digit() || !b.is_ascii_digit() {
        return Err(format!("{field} must be two decimal digits"));
    }
    let value = (a - b'0') * 10 + (b - b'0');
    if value < min || value > max {
        return Err(format!(
            "{field} must be in range [{min}, {max}], got {value}"
        ));
    }
    Ok(value)
}

/// Parse a 4-digit year and validate range [1900, 2099].
fn parse_year(s: &[u8], offset: usize) -> Result<u16, String> {
    let digits: Vec<u8> = s[offset..offset + 4].to_vec();
    for d in &digits {
        if !d.is_ascii_digit() {
            return Err("Year must be four decimal digits".to_owned());
        }
    }
    let year: u16 = u16::from(digits[0] - b'0') * 1000
        + u16::from(digits[1] - b'0') * 100
        + u16::from(digits[2] - b'0') * 10
        + u16::from(digits[3] - b'0');
    if !(1900..=2099).contains(&year) {
        return Err(format!("Year must be in range [1900, 2099], got {year}"));
    }
    Ok(year)
}

/// Validate the date portion `YYYY-MM-DD` given as a byte slice at offset 0.
/// The slice must be exactly 10 bytes.
fn validate_date_part(bytes: &[u8], original: &str) -> Result<(), String> {
    if bytes.len() < 10 {
        return Err(format!("Value is too short to be a date: `{original}`"));
    }
    let year = parse_year(bytes, 0)?;
    if bytes[4] != b'-' {
        return Err(format!(
            "Expected '-' after year in `{original}`, got `{}`",
            bytes[4] as char
        ));
    }
    let month = parse_two_digits(bytes, 5, "Month", 1, 12)?;
    if bytes[7] != b'-' {
        return Err(format!(
            "Expected '-' after month in `{original}`, got `{}`",
            bytes[7] as char
        ));
    }
    let last_day = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    parse_two_digits(bytes, 8, "Day", 1, last_day)?;
    Ok(())
}

/// Validate an ISO 20022 date string `YYYY-MM-DD`.
///
/// # Errors
/// Returns the first malformed or out-of-range component.
pub fn validate_iso_date(value: &str) -> Result<(), String> {
    let bytes = value.as_bytes();
    if bytes.len() != 10 {
        return Err(format!(
            "Date must be exactly 10 characters (YYYY-MM-DD), got {}: `{value}`",
            bytes.len()
        ));
    }
    validate_date_part(bytes, value)
}

/// Validate an ISO 20022 datetime string `YYYY-MM-DDThh:mm:ss[.sss][Z|+hh:mm|-hh:mm]`.
///
/// # Errors
/// Returns the first malformed or out-of-range component.
pub fn validate_iso_datetime(value: &str) -> Result<(), String> {
    let bytes = value.as_bytes();

    // Minimum: YYYY-MM-DDThh:mm:ss = 19 chars
    if bytes.len() < 19 {
        return Err(format!(
            "Datetime is too short (minimum 19 characters), got {}: `{value}`",
            bytes.len()
        ));
    }

    // Validate date portion (bytes 0..10)
    validate_date_part(bytes, value)?;

    // 'T' separator at position 10
    if bytes[10] != b'T' {
        return Err(format!(
            "Expected 'T' date/time separator at position 11 in `{value}`, got `{}`",
            bytes[10] as char
        ));
    }

    // Time: hh:mm:ss starting at offset 11
    parse_two_digits(bytes, 11, "Hour", 0, 23)?;
    if bytes[13] != b':' {
        return Err(format!(
            "Expected ':' after hour in `{value}`, got `{}`",
            bytes[13] as char
        ));
    }
    parse_two_digits(bytes, 14, "Minute", 0, 59)?;
    if bytes[16] != b':' {
        return Err(format!(
            "Expected ':' after minute in `{value}`, got `{}`",
            bytes[16] as char
        ));
    }
    parse_two_digits(bytes, 17, "Second", 0, 59)?;

    // Optional fractional seconds and timezone at offset 19
    let mut pos = 19;

    // Optional fractional seconds: .sss (1-9 digits)
    if pos < bytes.len() && bytes[pos] == b'.' {
        pos += 1;
        let frac_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        if pos == frac_start {
            return Err(format!("Expected fractional digits after '.' in `{value}`"));
        }
    }

    if pos == bytes.len() {
        return Ok(());
    }

    match bytes[pos] {
        b'Z' => {
            pos += 1;
        }
        b'+' | b'-' => {
            // Need at least 6 more characters: hh:mm
            if bytes.len() < pos + 6 {
                return Err(format!("Timezone offset is truncated in `{value}`"));
            }
            pos += 1;
            let hour = parse_two_digits(bytes, pos, "Timezone hour", 0, 14)?;
            pos += 2;
            if bytes[pos] != b':' {
                return Err(format!(
                    "Expected ':' in timezone offset in `{value}`, got `{}`",
                    bytes[pos] as char
                ));
            }
            pos += 1;
            parse_two_digits(
                bytes,
                pos,
                "Timezone minute",
                0,
                if hour == 14 { 0 } else { 59 },
            )?;
            pos += 2;
        }
        other => {
            return Err(format!(
                "Invalid timezone designator `{}` in `{value}`; expected Z, +, or -",
                other as char
            ));
        }
    }

    // No trailing garbage
    if pos != bytes.len() {
        return Err(format!(
            "Unexpected trailing characters in datetime `{value}`"
        ));
    }

    Ok(())
}

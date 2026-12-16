//! Reusable price-parsing helpers shared across spiders.
//!
//! Spiders extract model IDs cheaply, but pricing lives in heterogeneous
//! tables that each provider formats differently. These helpers turn the two
//! most common patterns — `$X.XX/<unit>` (audio/char pricing) and
//! `$X.XX` qualified by a per-1M-token unit — into numbers the diff engine can
//! compare against the catalog, so price drift gets flagged automatically.
//!
//! All helpers operate on plain text (HTML with tags stripped, or a table-row
//! fragment) and ignore values outside a sanity `range`, so stray dollar
//! amounts (plan prices, credits, etc.) don't get mistaken for token rates.

use crate::observation::PricingDimensionObservation;
use crate::pricing_contract::{
    BillingDirection, BillingMeter, BillingQualifiers, BillingScale, BillingUnitKind,
    ChargeComponent, ComponentState, Denomination, ExactDecimal, PricingContractError,
    PricingModality, SellerRole, TokenModality,
};
use std::ops::RangeInclusive;

/// Per-1M-token unit spellings seen across provider pricing pages, lowercased.
/// Matched against the remainder after the amount, with leading whitespace
/// already trimmed off (so no entry should start with a space).
const PER_MILLION_TOKEN_UNITS: &[&str] = &[
    "/1m",
    "/ 1m",
    "/mtok",
    "/m tok",
    "/m token",
    "/1m token",
    "/1m tokens",
    "per 1m",
    "per million",
    "per 1,000,000",
    "/1,000,000",
];

/// Find the first `$<number><unit>` occurrence in `s` whose value falls within
/// `range`, returning the number. `unit` is matched immediately after the
/// number, with any whitespace between the number and unit tolerated
/// (e.g. `"$0.0043/min"` or `"$0.0043 /min"` with `unit = "/min"`).
///
/// Returns `None` if no qualifying price is found.
pub fn first_unit_price(s: &str, unit: &str, range: &RangeInclusive<f64>) -> Option<f64> {
    let unit_lower = unit.to_ascii_lowercase();
    let mut search = s;
    loop {
        let dollar = search.find('$')?;
        let after = &search[dollar + 1..];
        let (num_str, rest) = split_amount(after);
        let rest_lower = rest.trim_start().to_ascii_lowercase();
        if rest_lower.starts_with(&unit_lower)
            && let Some(v) = parse_in_range(&num_str, range)
        {
            return Some(v);
        }
        // Advance past this dollar sign and keep searching.
        search = &search[dollar + 1..];
    }
}

/// Collect every `$<number><unit>` in `s` whose value falls within `range`, in
/// order of appearance. Used when a provider lists multiple billing tiers for
/// one model (e.g. pay-as-you-go and growth rates side by side).
pub fn all_unit_prices(s: &str, unit: &str, range: &RangeInclusive<f64>) -> Vec<f64> {
    let unit_lower = unit.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut search = s;
    while let Some(dollar) = search.find('$') {
        let after = &search[dollar + 1..];
        let (num_str, rest) = split_amount(after);
        if rest
            .trim_start()
            .to_ascii_lowercase()
            .starts_with(&unit_lower)
            && let Some(v) = parse_in_range(&num_str, range)
        {
            out.push(v);
        }
        search = &search[dollar + 1..];
    }
    out
}

/// Find the first `$<number>` qualified by a per-1M-token unit (e.g. `/1M`,
/// `/MTok`, `per 1M tokens`) whose value falls within `range`.
pub fn first_per_million_token_price(s: &str, range: &RangeInclusive<f64>) -> Option<f64> {
    let mut search = s;
    loop {
        let dollar = search.find('$')?;
        let after = &search[dollar + 1..];
        let (num_str, rest) = split_amount(after);
        let rest_lower = rest.trim_start().to_ascii_lowercase();
        let is_token_price = PER_MILLION_TOKEN_UNITS
            .iter()
            .any(|u| rest_lower.starts_with(u));
        if is_token_price && let Some(v) = parse_in_range(&num_str, range) {
            return Some(v);
        }
        search = &search[dollar + 1..];
    }
}

/// Split a string beginning right after a `$` into (numeric amount, remainder).
/// The amount is the leading run of digits, dots and commas (commas stripped).
fn split_amount(after: &str) -> (String, &str) {
    let (raw, rest) = split_amount_raw(after);
    (raw.replace(',', ""), rest)
}

fn split_amount_raw(after: &str) -> (&str, &str) {
    let end = after
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
        .unwrap_or(after.len());
    (&after[..end], &after[end..])
}

fn parse_in_range(num_str: &str, range: &RangeInclusive<f64>) -> Option<f64> {
    if num_str.is_empty() {
        return None;
    }
    match num_str.parse::<f64>() {
        Ok(v) if range.contains(&v) => Some(v),
        _ => None,
    }
}

/// Parses a nonnegative finite decimal currency amount without floating-point precision loss.
///
/// Accepts optional `USD`, `US$`, and `$` markers plus properly grouped US thousands commas
/// (e.g. `"$1,234.56"`, `"USD 0.0043"`, `"2,000"`). Rejects negatives, `NaN`/`inf`,
/// ambiguous multi-decimal strings, and malformed/European comma groupings (e.g. `"1,5"`, `"0,005"`).
pub fn parse_exact_amount(raw: &str) -> Result<ExactDecimal, PricingContractError> {
    let mut s = raw.trim();
    if s.is_empty() {
        return Err(PricingContractError::InvalidDecimal);
    }

    let mut saw_usd_prefix = false;
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[..3].eq_ignore_ascii_case(b"usd")
        && bytes
            .get(3)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'$' || b.is_ascii_digit())
    {
        s = s[3..].trim_start();
        saw_usd_prefix = true;
    } else if bytes.len() >= 3 && bytes[..2].eq_ignore_ascii_case(b"us") && bytes[2] == b'$' {
        s = s[3..].trim_start();
        saw_usd_prefix = true;
    }

    if let Some(after_dollar) = s.strip_prefix('$') {
        s = after_dollar.trim_start();
    }

    if !saw_usd_prefix && s.len() > 3 {
        let bytes = s.as_bytes();
        let tail = &bytes[bytes.len() - 3..];
        let prev = bytes[bytes.len() - 4];
        if tail.eq_ignore_ascii_case(b"usd")
            && (prev.is_ascii_whitespace() || prev.is_ascii_digit())
        {
            s = s[..bytes.len() - 3].trim_end();
        }
    }

    if s.is_empty() || s.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(PricingContractError::InvalidDecimal);
    }

    let (significand, exp_suffix) = match s.find(['e', 'E']) {
        Some(idx) => {
            let exp = &s[idx..];
            if exp[1..].contains(',') {
                return Err(PricingContractError::InvalidDecimal);
            }
            (&s[..idx], Some(exp))
        }
        None => (s, None),
    };

    let (int_part, frac_part) = match significand.find('.') {
        Some(dot_idx) => {
            let frac = &significand[dot_idx + 1..];
            if frac.is_empty() || frac.contains('.') || frac.contains(',') {
                return Err(PricingContractError::InvalidDecimal);
            }
            (&significand[..dot_idx], Some(frac))
        }
        None => (significand, None),
    };

    if int_part.contains(',') {
        let mut groups = int_part.split(',');
        let first = groups.next().ok_or(PricingContractError::InvalidDecimal)?;
        if !(1..=3).contains(&first.len())
            || !first.bytes().all(|b| b.is_ascii_digit())
            || first.starts_with('0')
        {
            return Err(PricingContractError::InvalidDecimal);
        }
        for group in groups {
            if group.len() != 3 || !group.bytes().all(|b| b.is_ascii_digit()) {
                return Err(PricingContractError::InvalidDecimal);
            }
        }

        let mut cleaned = int_part.replace(',', "");
        if let Some(frac) = frac_part {
            cleaned.push('.');
            cleaned.push_str(frac);
        }
        if let Some(exp) = exp_suffix {
            cleaned.push_str(exp);
        }
        ExactDecimal::parse(&cleaned)
    } else {
        ExactDecimal::parse(s)
    }
}

/// Parses a pricing unit descriptor (e.g. `"/1M tokens"`, `"/MTok"`, `"/1K tokens"`,
/// `"/min"`, `"/sec"`, `"/1M chars"`, `"/image"`, `"/request"`, `"/search"`,
/// `"/video_sec"`, `"/page"`, `"/document"`, `"/3d_asset"`, `"/credit"`) into its
/// canonical `(BillingMeter, PricingModality, BillingScale)` tuple without conflating
/// incompatible unit dimensions.
pub fn parse_unit_descriptor(unit: &str) -> Option<(BillingMeter, PricingModality, BillingScale)> {
    let normalized = normalize_unit_descriptor(unit)?;
    let words: Vec<&str> = normalized.split(' ').collect();

    if let Some(parsed) = parse_non_token_unit(&words) {
        return Some(parsed);
    }

    parse_token_unit(&words)
}

/// Builds and validates a typed `PricingDimensionObservation` against all BE-10
/// pricing contract invariants.
///
/// Enforces explicit `ComponentState` (rejecting zero rates on `KnownPrice` — callers
/// must pass `ComponentState::KnownFree` explicitly), explicit `Denomination` (never
/// guessing currency or auto-converting credits/FX), and explicit `BillingScale` +
/// `BillingQualifiers`.
#[allow(clippy::too_many_arguments)]
pub fn normalize_observed_charge(
    seller_id: &str,
    seller_role: Option<SellerRole>,
    route: Option<&str>,
    operation: Option<&str>,
    meter: BillingMeter,
    direction: BillingDirection,
    modality: PricingModality,
    state: ComponentState,
    rate: Option<ExactDecimal>,
    denomination: Option<Denomination>,
    scale: Option<BillingScale>,
    qualifiers: BillingQualifiers,
) -> Result<PricingDimensionObservation, PricingContractError> {
    let seller = seller_id.trim();
    if seller.is_empty() {
        return Err(PricingContractError::InvalidOfferSeller);
    }

    let normalized_rate = match state {
        ComponentState::KnownFree => match rate {
            Some(r) if !r.is_zero() => {
                return Err(PricingContractError::PositiveAmountOnFreeComponent);
            }
            _ => Some(ExactDecimal::ZERO),
        },
        _ => rate.map(ExactDecimal::normalized),
    };

    let component = ChargeComponent {
        meter,
        direction,
        modality,
        state,
        rate: normalized_rate,
        denomination,
        scale,
        qualifiers,
        included_allowance: None,
        additive: true,
        reason: None,
    };
    component.validate()?;

    Ok(PricingDimensionObservation {
        seller_id: seller.to_string(),
        seller_role,
        route: route
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        operation: operation
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        meter: component.meter,
        direction: component.direction,
        modality: component.modality,
        state: component.state,
        rate: component.rate,
        denomination: component.denomination,
        scale: component.scale,
        qualifiers: component.qualifiers,
    })
}

/// Exact-decimal successor to `first_per_million_token_price` preserving decimal precision.
///
/// Scans `text` for the first `$<amount>` qualified by a per-1M-token unit within `range`
/// (rejecting incompatible units such as `/1M chars` or `/1M credits`, and rejecting zero
/// rates on `ComponentState::KnownPrice`).
pub fn parse_typed_token_price(
    text: &str,
    direction: BillingDirection,
    denomination: Denomination,
    seller_id: &str,
    seller_role: SellerRole,
    range: &RangeInclusive<f64>,
) -> Option<PricingDimensionObservation> {
    if seller_id.trim().is_empty() || denomination.validate().is_err() {
        return None;
    }

    let meter = match direction {
        BillingDirection::Input => BillingMeter::InputTokens,
        BillingDirection::Output => BillingMeter::OutputTokens,
        BillingDirection::CachedRead => BillingMeter::CachedInputTokens,
        BillingDirection::CachedWrite => BillingMeter::CacheWriteTokens,
        BillingDirection::Storage
        | BillingDirection::Operation
        | BillingDirection::Request
        | BillingDirection::Credit => return None,
    };

    let mut search = text;
    loop {
        let dollar = search.find('$')?;
        let after = &search[dollar + 1..];
        let (raw_num, rest) = split_amount_raw(after);
        let rest_lower = rest.trim_start().to_ascii_lowercase();

        if matches_per_million_token_unit(&rest_lower)
            && let Ok(rate) = parse_exact_amount(raw_num)
            && !rate.is_zero()
            && let Ok(as_f64) = rate.to_canonical_string().parse::<f64>()
            && range.contains(&as_f64)
            && let Ok(obs) = normalize_observed_charge(
                seller_id,
                Some(seller_role),
                None,
                None,
                meter.clone(),
                direction,
                PricingModality::Text,
                ComponentState::KnownPrice,
                Some(rate),
                Some(denomination.clone()),
                Some(BillingScale::per_million_tokens()),
                BillingQualifiers::default(),
            )
        {
            return Some(obs);
        }

        search = &search[dollar + 1..];
    }
}

fn matches_per_million_token_unit(rest_lower: &str) -> bool {
    PER_MILLION_TOKEN_UNITS.iter().any(|u| {
        let Some(tail) = rest_lower.strip_prefix(u) else {
            return false;
        };
        if tail.chars().next().is_some_and(|c| c.is_alphanumeric()) {
            return false;
        }
        if u.contains("tok") {
            return true;
        }
        let next_word = tail
            .trim_start()
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap_or("");
        !matches!(
            next_word,
            "char"
                | "chars"
                | "character"
                | "characters"
                | "credit"
                | "credits"
                | "image"
                | "images"
                | "img"
                | "imgs"
                | "request"
                | "requests"
                | "req"
                | "reqs"
                | "page"
                | "pages"
                | "document"
                | "documents"
                | "doc"
                | "docs"
                | "search"
                | "searches"
                | "audio"
                | "video"
                | "min"
                | "minute"
                | "minutes"
                | "sec"
                | "second"
                | "seconds"
                | "3d"
                | "asset"
                | "assets"
                | "decision"
                | "decisions"
        )
    })
}

fn normalize_unit_descriptor(unit: &str) -> Option<String> {
    let mut s = unit.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }

    if let Some(rest) = s.strip_prefix('/') {
        s = rest.trim_start().to_string();
    } else if let Some(rest) = s.strip_prefix("per")
        && rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '_' || c == '-' || c == '/')
    {
        s = rest
            .trim_start_matches(|c: char| {
                c.is_ascii_whitespace() || c == '_' || c == '-' || c == '/'
            })
            .to_string();
    }

    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    let chars: Vec<char> = s.chars().collect();
    for (idx, ch) in chars.iter().copied().enumerate() {
        if ch == ',' {
            let prev_digit = idx > 0 && chars[idx - 1].is_ascii_digit();
            let next_digit = idx + 1 < chars.len() && chars[idx + 1].is_ascii_digit();
            if prev_digit && next_digit {
                continue;
            }
        }
        if ch.is_ascii_whitespace() || ch == '_' || ch == '-' {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }

    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_scale_prefix(word: &str) -> Option<u64> {
    match word {
        "1" | "one" => Some(1),
        "1k" | "1000" | "thousand" => Some(1_000),
        "1m" | "1000000" | "million" => Some(1_000_000),
        _ => None,
    }
}

fn parse_non_token_unit(words: &[&str]) -> Option<(BillingMeter, PricingModality, BillingScale)> {
    let (denom, rest) = match words {
        [first, rest @ ..] if parse_scale_prefix(first).is_some() && !rest.is_empty() => {
            (parse_scale_prefix(first)?, rest)
        }
        _ => (1, words),
    };

    let (meter, unit_kind) = match rest {
        ["min" | "minute" | "minutes"]
        | ["audio", "min" | "minute" | "minutes"]
        | ["min" | "minute" | "minutes", "audio"]
            if denom == 1 =>
        {
            (BillingMeter::AudioMinutes, BillingUnitKind::AudioMinutes)
        }
        ["sec" | "second" | "seconds"]
        | ["audio", "sec" | "second" | "seconds"]
        | ["sec" | "second" | "seconds", "audio"]
            if denom == 1 =>
        {
            (BillingMeter::AudioSeconds, BillingUnitKind::AudioSeconds)
        }
        ["video", "sec" | "second" | "seconds"] | ["sec" | "second" | "seconds", "video"]
            if denom == 1 =>
        {
            (BillingMeter::VideoSeconds, BillingUnitKind::VideoSeconds)
        }
        ["video", "min" | "minute" | "minutes"] | ["min" | "minute" | "minutes", "video"]
            if denom == 1 =>
        {
            (BillingMeter::VideoSeconds, BillingUnitKind::VideoMinutes)
        }
        ["char" | "chars" | "character" | "characters"] => {
            (BillingMeter::Characters, BillingUnitKind::Characters)
        }
        ["image" | "images" | "img" | "imgs"] => (BillingMeter::Images, BillingUnitKind::Images),
        ["request" | "requests" | "req" | "reqs"] => {
            (BillingMeter::Requests, BillingUnitKind::Requests)
        }
        ["search" | "searches"] | ["search", "op" | "ops" | "operation" | "operations"] => (
            BillingMeter::SearchOperations,
            BillingUnitKind::SearchOperations,
        ),
        ["page" | "pages"] => (BillingMeter::Pages, BillingUnitKind::Pages),
        ["document" | "documents" | "doc" | "docs"] => {
            (BillingMeter::Documents, BillingUnitKind::Documents)
        }
        ["3d", "asset" | "assets"] | ["asset" | "assets", "3d"] => {
            (BillingMeter::Assets3d, BillingUnitKind::Assets3d)
        }
        [
            "3d",
            "gen" | "generation" | "generations" | "op" | "ops" | "operation" | "operations",
        ]
        | ["generation" | "generations", "3d"]
        | ["generation", "operation" | "operations", "3d"] => (
            BillingMeter::GenerationOperations3d,
            BillingUnitKind::GenerationOperations3d,
        ),
        ["decision" | "decisions" | "judgment" | "judgments"]
        | ["typed", "decision" | "decisions" | "judgment" | "judgments"] => (
            BillingMeter::TypedDecisions,
            BillingUnitKind::TypedDecisions,
        ),
        ["credit" | "credits"] => (BillingMeter::Credits, BillingUnitKind::Credits),
        ["token", "hour" | "hours"]
        | ["cache", "token", "hour" | "hours"]
        | ["cache", "storage", "token", "hour" | "hours"]
        | ["storage", "token", "hour" | "hours"] => (
            BillingMeter::CacheStorageTokenHours,
            BillingUnitKind::TokenHours,
        ),
        _ => return None,
    };

    let modality = meter.default_modality();
    let scale = BillingScale::new(denom, unit_kind).ok()?;
    Some((meter, modality, scale))
}

fn parse_token_unit(words: &[&str]) -> Option<(BillingMeter, PricingModality, BillingScale)> {
    match words {
        ["1m" | "1000000" | "million" | "mtok"] | ["m", "tok" | "token" | "tokens"] => {
            return Some((
                BillingMeter::InputTokens,
                PricingModality::Text,
                BillingScale::per_million_tokens(),
            ));
        }
        ["1k" | "1000" | "thousand" | "ktok"] | ["k", "tok" | "token" | "tokens"] => {
            return Some((
                BillingMeter::InputTokens,
                PricingModality::Text,
                BillingScale::per_1k_tokens(),
            ));
        }
        ["tok" | "token" | "tokens"] => {
            return Some((
                BillingMeter::InputTokens,
                PricingModality::Text,
                BillingScale::per_one(BillingUnitKind::Tokens),
            ));
        }
        _ => {}
    }

    let (denom, role_words) = match words {
        [first, rest @ .., "tok" | "token" | "tokens"] if parse_scale_prefix(first).is_some() => {
            (parse_scale_prefix(first)?, rest)
        }
        [role @ .., "mtok"] => (1_000_000, role),
        [role @ .., "ktok"] => (1_000, role),
        [role @ .., "m", "tok" | "token" | "tokens"] => (1_000_000, role),
        [role @ .., "k", "tok" | "token" | "tokens"] => (1_000, role),
        [role @ .., "tok" | "token" | "tokens"] => (1, role),
        [role @ .., first] if parse_scale_prefix(first).is_some() && !role.is_empty() => {
            let denom = parse_scale_prefix(first)?;
            let trimmed_role = match role {
                [r @ .., "tok" | "token" | "tokens"] => r,
                _ => role,
            };
            (denom, trimmed_role)
        }
        _ => return None,
    };

    let meter = match role_words {
        [] | ["input"] => BillingMeter::InputTokens,
        ["output"] => BillingMeter::OutputTokens,
        ["cached"] | ["cached", "input"] | ["cache", "read"] => BillingMeter::CachedInputTokens,
        ["cached", "output"] => BillingMeter::CachedOutputTokens,
        ["cache", "write"] => BillingMeter::CacheWriteTokens,
        ["batch", "input"] => BillingMeter::BatchInputTokens,
        ["batch", "output"] => BillingMeter::BatchOutputTokens,
        ["reasoning"] => BillingMeter::ReasoningTokens,
        ["image", "input"] | ["input", "image"] => {
            BillingMeter::MultimodalInputTokens(TokenModality::Image)
        }
        ["audio", "input"] | ["input", "audio"] => {
            BillingMeter::MultimodalInputTokens(TokenModality::Audio)
        }
        ["video", "input"] | ["input", "video"] => {
            BillingMeter::MultimodalInputTokens(TokenModality::Video)
        }
        ["image", "output"] | ["output", "image"] => {
            BillingMeter::MultimodalOutputTokens(TokenModality::Image)
        }
        ["audio", "output"] | ["output", "audio"] => {
            BillingMeter::MultimodalOutputTokens(TokenModality::Audio)
        }
        ["video", "output"] | ["output", "video"] => {
            BillingMeter::MultimodalOutputTokens(TokenModality::Video)
        }
        _ => return None,
    };

    let modality = meter.default_modality();
    let scale = BillingScale::new(denom, BillingUnitKind::Tokens).ok()?;
    Some((meter, modality, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PER_MIN: RangeInclusive<f64> = 0.001..=0.5;
    const PER_MTOK: RangeInclusive<f64> = 0.0..=10000.0;

    #[test]
    fn unit_price_reads_first_per_minute_rate() {
        let s = "Streaming $0.0077/min. Batch $0.0043/min.";
        assert_eq!(first_unit_price(s, "/min", &PER_MIN), Some(0.0077));
    }

    #[test]
    fn unit_price_tolerates_space_before_unit() {
        assert_eq!(
            first_unit_price("$0.0065 /min", "/min", &PER_MIN),
            Some(0.0065)
        );
    }

    #[test]
    fn unit_price_skips_out_of_range_dollar_amounts() {
        // A $99/mo plan price must not be mistaken for a per-minute rate.
        let s = "Pay $99/mo or $0.0058/min as you go";
        assert_eq!(first_unit_price(s, "/min", &PER_MIN), Some(0.0058));
    }

    #[test]
    fn unit_price_returns_none_when_absent() {
        assert_eq!(first_unit_price("no prices here", "/min", &PER_MIN), None);
    }

    #[test]
    fn all_unit_prices_collects_every_tier_rate() {
        // A model row listing two billing tiers side by side.
        let s = "highest performing model. $0.0048/min $0.0077/min";
        assert_eq!(all_unit_prices(s, "/min", &PER_MIN), vec![0.0048, 0.0077]);
    }

    #[test]
    fn per_million_token_price_matches_common_spellings() {
        assert_eq!(
            first_per_million_token_price("$0.50/1M", &PER_MTOK),
            Some(0.50)
        );
        assert_eq!(
            first_per_million_token_price("$3.00 /MTok", &PER_MTOK),
            Some(3.00)
        );
        assert_eq!(
            first_per_million_token_price("Input: $1.25 per 1M tokens", &PER_MTOK),
            Some(1.25)
        );
        assert_eq!(
            first_per_million_token_price("$2,000 per million", &PER_MTOK),
            Some(2000.0)
        );
    }

    #[test]
    fn per_million_token_price_ignores_bare_dollar_amounts() {
        // "$20 credit" has no per-token unit and must be ignored.
        assert_eq!(
            first_per_million_token_price("Get $20 credit. Output $10.00/1M tokens.", &PER_MTOK),
            Some(10.00)
        );
    }
}

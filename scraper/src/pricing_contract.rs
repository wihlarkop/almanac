//! Canonical modality-aware pricing domain contract (BE-10 / issue #64).
//!
//! Represents exact nonnegative decimal rates, billing meters, directions,
//! modalities, denominations (ISO-4217 currencies and issuer-scoped credits),
//! positive denominator scales, billing qualifiers, explicit component states,
//! seller-scoped pricing offers, exact rational comparison outcomes, and
//! fail-closed legacy catalog projection.

use crate::catalog::{PricingEntry, PricingState};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

/// Validation, parsing, and arithmetic errors for the pricing domain contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PricingContractError {
    InvalidDecimal,
    InvalidFloat,
    ScaleOverflow,
    ArithmeticOverflow,
    DivisionByZero,
    InvalidIsoCurrency,
    InvalidCreditIssuer,
    InvalidScaleDenominator,
    InvalidCustomUnit,
    InvalidPromptBounds,
    AmountNotAllowedForState(ComponentState),
    PositiveAmountOnFreeComponent,
    MissingRateForKnownPrice,
    ZeroRateOnKnownPrice,
    MissingDenominationForKnownPrice,
    MissingScaleForKnownPrice,
    IncompatibleMeterAndScale,
    IncompatibleDimensions(String),
    InvalidOfferSeller,
    EmptyOfferComponents,
    ConflictingOfferBillingModes,
    InvalidEffectiveDate,
    InvalidEffectiveRange,
}

impl fmt::Display for PricingContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDecimal => write!(f, "invalid nonnegative decimal string"),
            Self::InvalidFloat => write!(f, "float must be finite and nonnegative"),
            Self::ScaleOverflow => write!(f, "decimal scale exceeds u8::MAX"),
            Self::ArithmeticOverflow => write!(f, "u128 decimal arithmetic overflow"),
            Self::DivisionByZero => write!(f, "division by zero in rescaled comparison"),
            Self::InvalidIsoCurrency => {
                write!(f, "ISO currency must be exactly 3 uppercase ASCII letters")
            }
            Self::InvalidCreditIssuer => write!(f, "provider credit issuer must not be empty"),
            Self::InvalidScaleDenominator => {
                write!(f, "billing scale denominator must be greater than zero")
            }
            Self::InvalidCustomUnit => write!(f, "custom billing unit must not be empty"),
            Self::InvalidPromptBounds => {
                write!(
                    f,
                    "prompt_min_tokens cannot exceed prompt_max_tokens and prompt_max_tokens must be >= 1"
                )
            }
            Self::AmountNotAllowedForState(state) => {
                write!(f, "amount is prohibited for component state {state:?}")
            }
            Self::PositiveAmountOnFreeComponent => {
                write!(f, "known_free component cannot have a positive rate")
            }
            Self::MissingRateForKnownPrice => {
                write!(f, "known_price component requires a positive rate")
            }
            Self::ZeroRateOnKnownPrice => {
                write!(
                    f,
                    "known_price rate must be positive; use known_free for zero"
                )
            }
            Self::MissingDenominationForKnownPrice => {
                write!(f, "known_price component requires a denomination")
            }
            Self::MissingScaleForKnownPrice => {
                write!(f, "known_price component requires a billing scale")
            }
            Self::IncompatibleMeterAndScale => {
                write!(f, "billing scale unit is incompatible with billing meter")
            }
            Self::IncompatibleDimensions(reason) => write!(f, "incompatible dimensions: {reason}"),
            Self::InvalidOfferSeller => write!(f, "pricing offer seller_id must not be empty"),
            Self::EmptyOfferComponents => {
                write!(f, "pricing offer must contain at least one component")
            }
            Self::ConflictingOfferBillingModes => write!(
                f,
                "pricing offer billing_mode must be declared once at offer level and component modes must not conflict"
            ),
            Self::InvalidEffectiveDate => {
                write!(f, "effective date must be formatted as YYYY-MM-DD")
            }
            Self::InvalidEffectiveRange => {
                write!(f, "effective_from cannot be later than effective_until")
            }
        }
    }
}

impl std::error::Error for PricingContractError {}

/// Exact nonnegative finite decimal represented as `mantissa * 10^(-scale)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExactDecimal {
    pub mantissa: u128,
    pub scale: u8,
}

impl ExactDecimal {
    pub const ZERO: Self = Self {
        mantissa: 0,
        scale: 0,
    };

    pub fn new(mantissa: u128, scale: u8) -> Self {
        Self { mantissa, scale }
    }

    pub fn zero() -> Self {
        Self::ZERO
    }

    pub fn is_zero(&self) -> bool {
        self.mantissa == 0
    }

    /// Returns an equivalent `ExactDecimal` with trailing fractional zeros stripped.
    pub fn normalized(mut self) -> Self {
        if self.mantissa == 0 {
            self.scale = 0;
            return self;
        }
        while self.scale > 0 {
            let quotient = self.mantissa / 10;
            if quotient * 10 != self.mantissa {
                break;
            }
            self.mantissa = quotient;
            self.scale -= 1;
        }
        self
    }

    /// Parses a nonnegative finite decimal string (supporting optional integer/decimal
    /// digits and optional `e`/`E` base-10 exponent). Rejects negatives, NaN, infinities,
    /// whitespace, and malformed strings.
    pub fn parse(input: &str) -> Result<Self, PricingContractError> {
        if input.is_empty() {
            return Err(PricingContractError::InvalidDecimal);
        }

        let (significand, exp) = match input.find(['e', 'E']) {
            Some(idx) => {
                let exp_str = &input[idx + 1..];
                if exp_str.is_empty() || exp_str.bytes().any(|b| b.is_ascii_whitespace()) {
                    return Err(PricingContractError::InvalidDecimal);
                }
                let parsed_exp = exp_str
                    .parse::<i32>()
                    .map_err(|_| PricingContractError::InvalidDecimal)?;
                (&input[..idx], parsed_exp)
            }
            None => (input, 0),
        };

        let (int_part, mut frac_part) = match significand.find('.') {
            Some(dot_idx) => {
                let frac = &significand[dot_idx + 1..];
                if frac.is_empty() || frac.contains('.') {
                    return Err(PricingContractError::InvalidDecimal);
                }
                (&significand[..dot_idx], frac)
            }
            None => (significand, ""),
        };

        if int_part.is_empty()
            || !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(PricingContractError::InvalidDecimal);
        }

        // Trim trailing fractional zeros only if keeping them would exceed u8 scale or u128 digits.
        let int_trimmed = int_part.trim_start_matches('0');
        if frac_part.len() > usize::from(u8::MAX) || int_trimmed.len() + frac_part.len() > 38 {
            frac_part = frac_part.trim_end_matches('0');
        }

        let scale =
            u8::try_from(frac_part.len()).map_err(|_| PricingContractError::ScaleOverflow)?;

        let mut mantissa: u128 = 0;
        for b in int_trimmed.bytes().chain(frac_part.bytes()) {
            let digit = u128::from(b - b'0');
            mantissa = mantissa
                .checked_mul(10)
                .and_then(|v| v.checked_add(digit))
                .ok_or(PricingContractError::ArithmeticOverflow)?;
        }

        let raw = Self { mantissa, scale };
        if exp == 0 {
            Ok(raw)
        } else {
            raw.rescale_by_pow10(exp)
        }
    }

    /// Converts a finite nonnegative `f64` into an `ExactDecimal` using Rust's
    /// shortest round-trip decimal representation. Rejects NaN, infinities, and negatives.
    pub fn from_f64_checked(value: f64) -> Result<Self, PricingContractError> {
        if value.is_nan() || !value.is_finite() || value < 0.0 {
            return Err(PricingContractError::InvalidFloat);
        }
        if value == 0.0 {
            return Ok(Self::ZERO);
        }
        Self::parse(&value.to_string())
    }

    /// Formats the canonical decimal string without trailing fractional zeros.
    pub fn to_canonical_string(&self) -> String {
        let norm = self.normalized();
        if norm.scale == 0 {
            return norm.mantissa.to_string();
        }
        let digits = norm.mantissa.to_string();
        let scale = usize::from(norm.scale);
        if digits.len() <= scale {
            let zeros = "0".repeat(scale - digits.len());
            format!("0.{zeros}{digits}")
        } else {
            let split = digits.len() - scale;
            format!("{}.{}", &digits[..split], &digits[split..])
        }
    }

    /// Multiplies by `10^exp10` using exact integer arithmetic.
    pub fn rescale_by_pow10(&self, exp10: i32) -> Result<Self, PricingContractError> {
        let norm = self.normalized();
        if norm.is_zero() {
            return Ok(Self::ZERO);
        }
        let net_scale = i32::from(norm.scale)
            .checked_sub(exp10)
            .ok_or(PricingContractError::ScaleOverflow)?;
        if net_scale >= 0 {
            let scale = u8::try_from(net_scale).map_err(|_| PricingContractError::ScaleOverflow)?;
            Ok(Self {
                mantissa: norm.mantissa,
                scale,
            }
            .normalized())
        } else {
            let shift =
                u32::try_from(-net_scale).map_err(|_| PricingContractError::ArithmeticOverflow)?;
            let factor = 10u128
                .checked_pow(shift)
                .ok_or(PricingContractError::ArithmeticOverflow)?;
            let mantissa = norm
                .mantissa
                .checked_mul(factor)
                .ok_or(PricingContractError::ArithmeticOverflow)?;
            Ok(Self { mantissa, scale: 0 })
        }
    }

    /// Compares `(self * mul_num / mul_den)` against `other` using exact `u128` checked math.
    pub fn cmp_rescaled(
        &self,
        other: &Self,
        mul_num: u128,
        mul_den: u128,
    ) -> Result<Ordering, PricingContractError> {
        if mul_den == 0 {
            return Err(PricingContractError::DivisionByZero);
        }

        let a = self.normalized();
        let b = other.normalized();

        if a.is_zero() || mul_num == 0 {
            return Ok(if b.is_zero() {
                Ordering::Equal
            } else {
                Ordering::Less
            });
        }
        if b.is_zero() {
            return Ok(Ordering::Greater);
        }

        let g = gcd_u128(mul_num, mul_den);
        let num = mul_num / g;
        let den = mul_den / g;

        let lhs = a
            .mantissa
            .checked_mul(num)
            .ok_or(PricingContractError::ArithmeticOverflow)?;
        let rhs = b
            .mantissa
            .checked_mul(den)
            .ok_or(PricingContractError::ArithmeticOverflow)?;

        match a.scale.cmp(&b.scale) {
            Ordering::Equal => Ok(lhs.cmp(&rhs)),
            Ordering::Greater => {
                // Compare lhs vs rhs * 10^diff. Since u128::MAX < 10^39, diff >= 39 implies
                // rhs * 10^diff > lhs.
                let diff = u32::from(a.scale - b.scale);
                if diff >= 39 {
                    return Ok(Ordering::Less);
                }
                match 10u128.checked_pow(diff).and_then(|p| rhs.checked_mul(p)) {
                    Some(scaled_rhs) => Ok(lhs.cmp(&scaled_rhs)),
                    None => Ok(Ordering::Less),
                }
            }
            Ordering::Less => {
                // Compare lhs * 10^diff vs rhs.
                let diff = u32::from(b.scale - a.scale);
                if diff >= 39 {
                    return Ok(Ordering::Greater);
                }
                match 10u128.checked_pow(diff).and_then(|p| lhs.checked_mul(p)) {
                    Some(scaled_lhs) => Ok(scaled_lhs.cmp(&rhs)),
                    None => Ok(Ordering::Greater),
                }
            }
        }
    }
}

impl PartialEq for ExactDecimal {
    fn eq(&self, other: &Self) -> bool {
        let a = self.normalized();
        let b = other.normalized();
        a.mantissa == b.mantissa && a.scale == b.scale
    }
}

impl Eq for ExactDecimal {}

impl Hash for ExactDecimal {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let norm = self.normalized();
        norm.mantissa.hash(state);
        norm.scale.hash(state);
    }
}

impl PartialOrd for ExactDecimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ExactDecimal {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_rescaled(other, 1, 1)
            .expect("unit scale comparison cannot fail")
    }
}

impl fmt::Display for ExactDecimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_canonical_string())
    }
}

impl FromStr for ExactDecimal {
    type Err = PricingContractError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for ExactDecimal {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_canonical_string())
    }
}

struct ExactDecimalVisitor;

impl<'de> Visitor<'de> for ExactDecimalVisitor {
    type Value = ExactDecimal;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a nonnegative decimal string or number")
    }

    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        ExactDecimal::parse(value).map_err(E::custom)
    }

    fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(ExactDecimal::new(u128::from(value), 0))
    }

    fn visit_u128<E>(self, value: u128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(ExactDecimal::new(value, 0))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        u128::try_from(value)
            .map(|mantissa| ExactDecimal::new(mantissa, 0))
            .map_err(|_| E::custom(PricingContractError::InvalidDecimal))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        ExactDecimal::from_f64_checked(value).map_err(E::custom)
    }
}

impl<'de> Deserialize<'de> for ExactDecimal {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ExactDecimalVisitor)
    }
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Token modality for multimodal token meters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenModality {
    Text,
    Image,
    Audio,
    Video,
    File,
}

/// Canonical resource meter for a charge component.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingMeter {
    InputTokens,
    OutputTokens,
    CachedInputTokens,
    CachedOutputTokens,
    CacheWriteTokens,
    CacheStorageTokenHours,
    BatchInputTokens,
    BatchOutputTokens,
    ReasoningTokens,
    MultimodalInputTokens(TokenModality),
    MultimodalOutputTokens(TokenModality),
    Requests,
    SearchOperations,
    Images,
    AudioSeconds,
    AudioMinutes,
    Characters,
    VideoSeconds,
    Pages,
    Documents,
    Assets3d,
    GenerationOperations3d,
    TypedDecisions,
    Credits,
    Custom(String),
}

impl BillingMeter {
    /// Canonical billing direction associated with this meter.
    pub fn direction(&self) -> BillingDirection {
        match self {
            Self::InputTokens | Self::BatchInputTokens | Self::MultimodalInputTokens(_) => {
                BillingDirection::Input
            }
            Self::OutputTokens
            | Self::BatchOutputTokens
            | Self::ReasoningTokens
            | Self::MultimodalOutputTokens(_) => BillingDirection::Output,
            Self::CachedInputTokens | Self::CachedOutputTokens => BillingDirection::CachedRead,
            Self::CacheWriteTokens => BillingDirection::CachedWrite,
            Self::CacheStorageTokenHours => BillingDirection::Storage,
            Self::Requests => BillingDirection::Request,
            Self::Credits => BillingDirection::Credit,
            Self::SearchOperations
            | Self::Images
            | Self::AudioSeconds
            | Self::AudioMinutes
            | Self::Characters
            | Self::VideoSeconds
            | Self::Pages
            | Self::Documents
            | Self::Assets3d
            | Self::GenerationOperations3d
            | Self::TypedDecisions
            | Self::Custom(_) => BillingDirection::Operation,
        }
    }

    /// Default pricing modality associated with this meter.
    pub fn default_modality(&self) -> PricingModality {
        match self {
            Self::InputTokens
            | Self::OutputTokens
            | Self::CachedInputTokens
            | Self::CachedOutputTokens
            | Self::CacheWriteTokens
            | Self::CacheStorageTokenHours
            | Self::BatchInputTokens
            | Self::BatchOutputTokens
            | Self::ReasoningTokens
            | Self::Characters => PricingModality::Text,
            Self::MultimodalInputTokens(m) | Self::MultimodalOutputTokens(m) => match m {
                TokenModality::Text => PricingModality::Text,
                TokenModality::Image => PricingModality::Image,
                TokenModality::Audio => PricingModality::Audio,
                TokenModality::Video => PricingModality::Video,
                TokenModality::File => PricingModality::Document,
            },
            Self::Images => PricingModality::Image,
            Self::AudioSeconds | Self::AudioMinutes => PricingModality::Audio,
            Self::VideoSeconds => PricingModality::Video,
            Self::Pages | Self::Documents => PricingModality::Document,
            Self::Assets3d | Self::GenerationOperations3d => PricingModality::ThreeD,
            Self::TypedDecisions => PricingModality::Decision,
            Self::Requests | Self::SearchOperations | Self::Credits | Self::Custom(_) => {
                PricingModality::Generic
            }
        }
    }

    /// Returns whether two meters measure the same underlying resource and may be compared
    /// after exact scale conversion (for example, `AudioSeconds` and `AudioMinutes`).
    pub fn is_compatible_with(&self, other: &Self) -> bool {
        self.comparison_key() == other.comparison_key()
    }

    fn comparison_key(&self) -> MeterComparisonKey<'_> {
        match self {
            Self::InputTokens => MeterComparisonKey::InputTokens,
            Self::OutputTokens => MeterComparisonKey::OutputTokens,
            Self::CachedInputTokens => MeterComparisonKey::CachedInputTokens,
            Self::CachedOutputTokens => MeterComparisonKey::CachedOutputTokens,
            Self::CacheWriteTokens => MeterComparisonKey::CacheWriteTokens,
            Self::CacheStorageTokenHours => MeterComparisonKey::CacheStorageTokenHours,
            Self::BatchInputTokens => MeterComparisonKey::BatchInputTokens,
            Self::BatchOutputTokens => MeterComparisonKey::BatchOutputTokens,
            Self::ReasoningTokens => MeterComparisonKey::ReasoningTokens,
            Self::MultimodalInputTokens(m) => MeterComparisonKey::MultimodalInputTokens(*m),
            Self::MultimodalOutputTokens(m) => MeterComparisonKey::MultimodalOutputTokens(*m),
            Self::Requests => MeterComparisonKey::Requests,
            Self::SearchOperations => MeterComparisonKey::SearchOperations,
            Self::Images => MeterComparisonKey::Images,
            Self::AudioSeconds | Self::AudioMinutes => MeterComparisonKey::AudioDuration,
            Self::Characters => MeterComparisonKey::Characters,
            Self::VideoSeconds => MeterComparisonKey::VideoDuration,
            Self::Pages => MeterComparisonKey::Pages,
            Self::Documents => MeterComparisonKey::Documents,
            Self::Assets3d => MeterComparisonKey::Assets3d,
            Self::GenerationOperations3d => MeterComparisonKey::GenerationOperations3d,
            Self::TypedDecisions => MeterComparisonKey::TypedDecisions,
            Self::Credits => MeterComparisonKey::Credits,
            Self::Custom(name) => MeterComparisonKey::Custom(name.as_str()),
        }
    }

    pub(crate) fn is_unit_compatible(&self, unit: &BillingUnitKind) -> bool {
        match self {
            Self::InputTokens
            | Self::OutputTokens
            | Self::CachedInputTokens
            | Self::CachedOutputTokens
            | Self::CacheWriteTokens
            | Self::BatchInputTokens
            | Self::BatchOutputTokens
            | Self::ReasoningTokens
            | Self::MultimodalInputTokens(_)
            | Self::MultimodalOutputTokens(_) => matches!(unit, BillingUnitKind::Tokens),
            Self::CacheStorageTokenHours => matches!(unit, BillingUnitKind::TokenHours),
            Self::Requests => matches!(unit, BillingUnitKind::Requests),
            Self::SearchOperations => matches!(unit, BillingUnitKind::SearchOperations),
            Self::Images => matches!(unit, BillingUnitKind::Images),
            Self::AudioSeconds | Self::AudioMinutes => {
                matches!(
                    unit,
                    BillingUnitKind::AudioSeconds | BillingUnitKind::AudioMinutes
                )
            }
            Self::Characters => matches!(unit, BillingUnitKind::Characters),
            Self::VideoSeconds => {
                matches!(
                    unit,
                    BillingUnitKind::VideoSeconds | BillingUnitKind::VideoMinutes
                )
            }
            Self::Pages => matches!(unit, BillingUnitKind::Pages),
            Self::Documents => matches!(unit, BillingUnitKind::Documents),
            Self::Assets3d => matches!(unit, BillingUnitKind::Assets3d),
            Self::GenerationOperations3d => {
                matches!(unit, BillingUnitKind::GenerationOperations3d)
            }
            Self::TypedDecisions => matches!(unit, BillingUnitKind::TypedDecisions),
            Self::Credits => matches!(unit, BillingUnitKind::Credits),
            Self::Custom(meter_name) => match unit {
                BillingUnitKind::Custom(unit_name) => {
                    !unit_name.trim().is_empty() && unit_name == meter_name
                }
                _ => false,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MeterComparisonKey<'a> {
    InputTokens,
    OutputTokens,
    CachedInputTokens,
    CachedOutputTokens,
    CacheWriteTokens,
    CacheStorageTokenHours,
    BatchInputTokens,
    BatchOutputTokens,
    ReasoningTokens,
    MultimodalInputTokens(TokenModality),
    MultimodalOutputTokens(TokenModality),
    Requests,
    SearchOperations,
    Images,
    AudioDuration,
    Characters,
    VideoDuration,
    Pages,
    Documents,
    Assets3d,
    GenerationOperations3d,
    TypedDecisions,
    Credits,
    Custom(&'a str),
}

/// Flow direction or accounting role of a charge component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingDirection {
    Input,
    Output,
    CachedRead,
    CachedWrite,
    Storage,
    Operation,
    Request,
    Credit,
}

/// Modality scope of a charge component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PricingModality {
    Text,
    Image,
    Audio,
    Video,
    Document,
    #[serde(alias = "3d")]
    ThreeD,
    Decision,
    Multimodal,
    Generic,
}

/// Monetary or issuer-credit denomination. Currencies and credits never auto-convert.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Denomination {
    IsoCurrency(String),
    ProviderCredits { issuer: String },
}

impl Denomination {
    /// Creates a validated 3-letter uppercase ASCII ISO-4217 currency denomination.
    pub fn iso_currency(code: impl Into<String>) -> Result<Self, PricingContractError> {
        let code = code.into();
        let denom = Self::IsoCurrency(code);
        denom.validate()?;
        Ok(denom)
    }

    /// Creates a validated issuer-namespaced credit denomination.
    pub fn provider_credits(issuer: impl Into<String>) -> Result<Self, PricingContractError> {
        let issuer = issuer.into();
        let denom = Self::ProviderCredits { issuer };
        denom.validate()?;
        Ok(denom)
    }

    pub fn validate(&self) -> Result<(), PricingContractError> {
        match self {
            Self::IsoCurrency(code) => {
                if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
                    Ok(())
                } else {
                    Err(PricingContractError::InvalidIsoCurrency)
                }
            }
            Self::ProviderCredits { issuer } => {
                if issuer.trim().is_empty() {
                    Err(PricingContractError::InvalidCreditIssuer)
                } else {
                    Ok(())
                }
            }
        }
    }

    pub fn is_comparable_with(&self, other: &Self) -> bool {
        self == other
    }
}

impl fmt::Display for Denomination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IsoCurrency(code) => f.write_str(code),
            Self::ProviderCredits { issuer } => write!(f, "credits:{issuer}"),
        }
    }
}

/// Unit dimension for a billing scale denominator.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingUnitKind {
    Tokens,
    TokenHours,
    Requests,
    SearchOperations,
    Images,
    AudioSeconds,
    AudioMinutes,
    Characters,
    VideoSeconds,
    VideoMinutes,
    Pages,
    Documents,
    Assets3d,
    GenerationOperations3d,
    TypedDecisions,
    Credits,
    Custom(String),
}

impl BillingUnitKind {
    fn dimension_and_base(&self) -> Result<(UnitDimension<'_>, u64), PricingContractError> {
        match self {
            Self::Tokens => Ok((UnitDimension::Tokens, 1)),
            Self::TokenHours => Ok((UnitDimension::TokenHours, 1)),
            Self::Requests => Ok((UnitDimension::Requests, 1)),
            Self::SearchOperations => Ok((UnitDimension::SearchOperations, 1)),
            Self::Images => Ok((UnitDimension::Images, 1)),
            Self::AudioSeconds => Ok((UnitDimension::AudioDuration, 1)),
            Self::AudioMinutes => Ok((UnitDimension::AudioDuration, 60)),
            Self::Characters => Ok((UnitDimension::Characters, 1)),
            Self::VideoSeconds => Ok((UnitDimension::VideoDuration, 1)),
            Self::VideoMinutes => Ok((UnitDimension::VideoDuration, 60)),
            Self::Pages => Ok((UnitDimension::Pages, 1)),
            Self::Documents => Ok((UnitDimension::Documents, 1)),
            Self::Assets3d => Ok((UnitDimension::Assets3d, 1)),
            Self::GenerationOperations3d => Ok((UnitDimension::GenerationOperations3d, 1)),
            Self::TypedDecisions => Ok((UnitDimension::TypedDecisions, 1)),
            Self::Credits => Ok((UnitDimension::Credits, 1)),
            Self::Custom(name) => {
                if name.trim().is_empty() {
                    Err(PricingContractError::InvalidCustomUnit)
                } else {
                    Ok((UnitDimension::Custom(name.as_str()), 1))
                }
            }
        }
    }
}

impl fmt::Display for BillingUnitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tokens => f.write_str("tokens"),
            Self::TokenHours => f.write_str("token_hours"),
            Self::Requests => f.write_str("requests"),
            Self::SearchOperations => f.write_str("search_operations"),
            Self::Images => f.write_str("images"),
            Self::AudioSeconds => f.write_str("audio_seconds"),
            Self::AudioMinutes => f.write_str("audio_minutes"),
            Self::Characters => f.write_str("characters"),
            Self::VideoSeconds => f.write_str("video_seconds"),
            Self::VideoMinutes => f.write_str("video_minutes"),
            Self::Pages => f.write_str("pages"),
            Self::Documents => f.write_str("documents"),
            Self::Assets3d => f.write_str("assets3d"),
            Self::GenerationOperations3d => f.write_str("generation_operations3d"),
            Self::TypedDecisions => f.write_str("typed_decisions"),
            Self::Credits => f.write_str("credits"),
            Self::Custom(name) => write!(f, "custom:{name}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitDimension<'a> {
    Tokens,
    TokenHours,
    Requests,
    SearchOperations,
    Images,
    AudioDuration,
    Characters,
    VideoDuration,
    Pages,
    Documents,
    Assets3d,
    GenerationOperations3d,
    TypedDecisions,
    Credits,
    Custom(&'a str),
}

/// Positive denominator quantity and unit kind for a quoted rate.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BillingScale {
    pub denominator: u64,
    pub unit: BillingUnitKind,
}

impl BillingScale {
    pub fn new(denominator: u64, unit: BillingUnitKind) -> Result<Self, PricingContractError> {
        let scale = Self { denominator, unit };
        scale.validate()?;
        Ok(scale)
    }

    pub fn per_one(unit: BillingUnitKind) -> Self {
        Self {
            denominator: 1,
            unit,
        }
    }

    pub fn per_1k_tokens() -> Self {
        Self {
            denominator: 1_000,
            unit: BillingUnitKind::Tokens,
        }
    }

    pub fn per_million_tokens() -> Self {
        Self {
            denominator: 1_000_000,
            unit: BillingUnitKind::Tokens,
        }
    }

    pub fn per_million(unit: BillingUnitKind) -> Self {
        Self {
            denominator: 1_000_000,
            unit,
        }
    }

    pub fn validate(&self) -> Result<(), PricingContractError> {
        if self.denominator == 0 {
            return Err(PricingContractError::InvalidScaleDenominator);
        }
        self.unit.dimension_and_base()?;
        Ok(())
    }

    /// Returns whether rates expressed in `self` and `other` share an exact
    /// conversion dimension (without cross-dimension estimates).
    pub fn is_compatible_with(&self, other: &Self) -> bool {
        self.conversion_factor_to(other).is_ok()
    }

    /// Returns the reduced exact rational `(mul_num, mul_den)` such that
    /// `rate_in_self * mul_num / mul_den` expresses the equivalent rate per `target`.
    pub fn conversion_factor_to(
        &self,
        target: &Self,
    ) -> Result<(u128, u128), PricingContractError> {
        if self.denominator == 0 || target.denominator == 0 {
            return Err(PricingContractError::InvalidScaleDenominator);
        }
        let (self_dim, self_base) = self.unit.dimension_and_base()?;
        let (target_dim, target_base) = target.unit.dimension_and_base()?;

        if self_dim != target_dim {
            return Err(PricingContractError::IncompatibleDimensions(format!(
                "cannot convert {} to {}",
                self.unit, target.unit
            )));
        }

        let raw_num = u128::from(target.denominator) * u128::from(target_base);
        let raw_den = u128::from(self.denominator) * u128::from(self_base);
        let g = gcd_u128(raw_num, raw_den);
        Ok((raw_num / g, raw_den / g))
    }
}

impl fmt::Display for BillingScale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "per {} {}", self.denominator, self.unit)
    }
}

/// Execution / billing mode shared by every component in a pricing offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingMode {
    Sync,
    Batch,
    Realtime,
    Streaming,
}

/// Relationship between the offer seller and the first-party model creator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SellerRole {
    Creator,
    FirstPartyHost,
    ThirdPartyHost,
}

/// Market, tier, and execution qualifiers that constrain when a component rate applies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BillingQualifiers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_min_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_max_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_tier: Option<String>,
    /// Observation-time grouping hint; canonical pricing offers store this at offer level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_mode: Option<BillingMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_billable_quantity: Option<ExactDecimal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounding_rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_eligibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl BillingQualifiers {
    pub fn validate(&self) -> Result<(), PricingContractError> {
        if self.prompt_max_tokens == Some(0) {
            return Err(PricingContractError::InvalidPromptBounds);
        }
        if let (Some(min), Some(max)) = (self.prompt_min_tokens, self.prompt_max_tokens)
            && min > max
        {
            return Err(PricingContractError::InvalidPromptBounds);
        }
        Ok(())
    }

    fn without_notes(&self) -> MaterialQualifiersKey<'_> {
        MaterialQualifiersKey {
            region: self.region.as_deref(),
            tier_name: self.tier_name.as_deref(),
            prompt_min_tokens: self.prompt_min_tokens,
            prompt_max_tokens: self.prompt_max_tokens,
            resolution: self.resolution.as_deref(),
            quality: self.quality.as_deref(),
            voice_tier: self.voice_tier.as_deref(),
            billing_mode: self.billing_mode,
            minimum_billable_quantity: self.minimum_billable_quantity.map(|d| d.normalized()),
            rounding_rule: self.rounding_rule.as_deref(),
            plan_eligibility: self.plan_eligibility.as_deref(),
        }
    }

    fn has_tier_fields(&self) -> bool {
        self.tier_name.is_some()
            || self.prompt_min_tokens.is_some()
            || self.prompt_max_tokens.is_some()
            || self.plan_eligibility.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MaterialQualifiersKey<'a> {
    region: Option<&'a str>,
    tier_name: Option<&'a str>,
    prompt_min_tokens: Option<u64>,
    prompt_max_tokens: Option<u64>,
    resolution: Option<&'a str>,
    quality: Option<&'a str>,
    voice_tier: Option<&'a str>,
    billing_mode: Option<BillingMode>,
    minimum_billable_quantity: Option<ExactDecimal>,
    rounding_rule: Option<&'a str>,
    plan_eligibility: Option<&'a str>,
}

/// Scoped pricing state for an individual charge component.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ComponentState {
    KnownPrice,
    KnownFree,
    NotApplicable,
    NotPubliclyPriced,
    #[default]
    Unknown,
}

impl ComponentState {
    pub fn from_legacy_state(state: PricingState) -> Self {
        match state {
            PricingState::Published => Self::KnownPrice,
            PricingState::Free => Self::KnownFree,
            PricingState::NotApplicable => Self::NotApplicable,
            PricingState::NotPublished => Self::NotPubliclyPriced,
            PricingState::Unknown => Self::Unknown,
        }
    }

    pub fn to_legacy_state(self) -> PricingState {
        match self {
            Self::KnownPrice => PricingState::Published,
            Self::KnownFree => PricingState::Free,
            Self::NotApplicable => PricingState::NotApplicable,
            Self::NotPubliclyPriced => PricingState::NotPublished,
            Self::Unknown => PricingState::Unknown,
        }
    }

    pub fn is_priced_or_free(self) -> bool {
        matches!(self, Self::KnownPrice | Self::KnownFree)
    }
}

impl From<PricingState> for ComponentState {
    fn from(value: PricingState) -> Self {
        Self::from_legacy_state(value)
    }
}

impl From<ComponentState> for PricingState {
    fn from(value: ComponentState) -> Self {
        value.to_legacy_state()
    }
}

/// A single metered component within a `PricingOffer`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawChargeComponent")]
pub struct ChargeComponent {
    pub meter: BillingMeter,
    pub direction: BillingDirection,
    pub modality: PricingModality,
    pub state: ComponentState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<ExactDecimal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denomination: Option<Denomination>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<BillingScale>,
    #[serde(default)]
    pub qualifiers: BillingQualifiers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub included_allowance: Option<ExactDecimal>,
    #[serde(default = "default_true")]
    pub additive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Deserialize)]
struct RawChargeComponent {
    meter: BillingMeter,
    direction: BillingDirection,
    modality: PricingModality,
    state: ComponentState,
    #[serde(default)]
    rate: Option<ExactDecimal>,
    #[serde(default)]
    denomination: Option<Denomination>,
    #[serde(default)]
    scale: Option<BillingScale>,
    #[serde(default)]
    qualifiers: BillingQualifiers,
    #[serde(default)]
    included_allowance: Option<ExactDecimal>,
    #[serde(default = "default_true")]
    additive: bool,
    #[serde(default)]
    reason: Option<String>,
}

impl TryFrom<RawChargeComponent> for ChargeComponent {
    type Error = PricingContractError;

    fn try_from(raw: RawChargeComponent) -> Result<Self, Self::Error> {
        let component = Self {
            meter: raw.meter,
            direction: raw.direction,
            modality: raw.modality,
            state: raw.state,
            rate: raw.rate,
            denomination: raw.denomination,
            scale: raw.scale,
            qualifiers: raw.qualifiers,
            included_allowance: raw.included_allowance,
            additive: raw.additive,
            reason: raw.reason,
        };
        component.validate()?;
        Ok(component)
    }
}

fn default_true() -> bool {
    true
}

impl ChargeComponent {
    pub fn known_price(
        meter: BillingMeter,
        direction: BillingDirection,
        modality: PricingModality,
        rate: ExactDecimal,
        denomination: Denomination,
        scale: BillingScale,
    ) -> Result<Self, PricingContractError> {
        let component = Self {
            meter,
            direction,
            modality,
            state: ComponentState::KnownPrice,
            rate: Some(rate),
            denomination: Some(denomination),
            scale: Some(scale),
            qualifiers: BillingQualifiers::default(),
            included_allowance: None,
            additive: true,
            reason: None,
        };
        component.validate()?;
        Ok(component)
    }

    pub fn known_free(
        meter: BillingMeter,
        direction: BillingDirection,
        modality: PricingModality,
    ) -> Self {
        Self {
            meter,
            direction,
            modality,
            state: ComponentState::KnownFree,
            rate: Some(ExactDecimal::ZERO),
            denomination: None,
            scale: None,
            qualifiers: BillingQualifiers::default(),
            included_allowance: None,
            additive: true,
            reason: None,
        }
    }

    pub fn not_applicable(
        meter: BillingMeter,
        direction: BillingDirection,
        modality: PricingModality,
        reason: Option<String>,
    ) -> Self {
        Self {
            meter,
            direction,
            modality,
            state: ComponentState::NotApplicable,
            rate: None,
            denomination: None,
            scale: None,
            qualifiers: BillingQualifiers::default(),
            included_allowance: None,
            additive: true,
            reason,
        }
    }

    pub fn not_publicly_priced(
        meter: BillingMeter,
        direction: BillingDirection,
        modality: PricingModality,
        reason: Option<String>,
    ) -> Self {
        Self {
            meter,
            direction,
            modality,
            state: ComponentState::NotPubliclyPriced,
            rate: None,
            denomination: None,
            scale: None,
            qualifiers: BillingQualifiers::default(),
            included_allowance: None,
            additive: true,
            reason,
        }
    }

    pub fn unknown(
        meter: BillingMeter,
        direction: BillingDirection,
        modality: PricingModality,
        reason: Option<String>,
    ) -> Self {
        Self {
            meter,
            direction,
            modality,
            state: ComponentState::Unknown,
            rate: None,
            denomination: None,
            scale: None,
            qualifiers: BillingQualifiers::default(),
            included_allowance: None,
            additive: true,
            reason,
        }
    }

    pub fn with_qualifiers(mut self, qualifiers: BillingQualifiers) -> Self {
        self.qualifiers = qualifiers;
        self
    }

    pub fn with_scale(mut self, scale: BillingScale) -> Self {
        self.scale = Some(scale);
        self
    }

    pub fn with_denomination(mut self, denomination: Denomination) -> Self {
        self.denomination = Some(denomination);
        self
    }

    pub fn with_included_allowance(mut self, allowance: ExactDecimal) -> Self {
        self.included_allowance = Some(allowance);
        self
    }

    pub fn with_additive(mut self, additive: bool) -> Self {
        self.additive = additive;
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    /// Validates all domain invariants on this component.
    pub fn validate(&self) -> Result<(), PricingContractError> {
        if let BillingMeter::Custom(name) = &self.meter
            && name.trim().is_empty()
        {
            return Err(PricingContractError::InvalidCustomUnit);
        }

        self.qualifiers.validate()?;

        if let Some(denom) = &self.denomination {
            denom.validate()?;
        }
        if let Some(scale) = &self.scale {
            scale.validate()?;
            if !self.meter.is_unit_compatible(&scale.unit) {
                return Err(PricingContractError::IncompatibleMeterAndScale);
            }
        }

        match self.state {
            ComponentState::KnownPrice => {
                let rate = self
                    .rate
                    .ok_or(PricingContractError::MissingRateForKnownPrice)?;
                if rate.is_zero() {
                    return Err(PricingContractError::ZeroRateOnKnownPrice);
                }
                if self.denomination.is_none() {
                    return Err(PricingContractError::MissingDenominationForKnownPrice);
                }
                if self.scale.is_none() {
                    return Err(PricingContractError::MissingScaleForKnownPrice);
                }
            }
            ComponentState::KnownFree => {
                if let Some(rate) = self.rate
                    && !rate.is_zero()
                {
                    return Err(PricingContractError::PositiveAmountOnFreeComponent);
                }
            }
            ComponentState::NotApplicable
            | ComponentState::NotPubliclyPriced
            | ComponentState::Unknown => {
                if self.rate.is_some() {
                    return Err(PricingContractError::AmountNotAllowedForState(self.state));
                }
            }
        }

        Ok(())
    }

    fn effective_rate(&self) -> Option<ExactDecimal> {
        match self.state {
            ComponentState::KnownPrice => self.rate,
            ComponentState::KnownFree => Some(ExactDecimal::ZERO),
            ComponentState::NotApplicable
            | ComponentState::NotPubliclyPriced
            | ComponentState::Unknown => None,
        }
    }
}

/// Evidence class for a pricing offer.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OfferConfidence {
    Official,
    Inferred,
    Community,
    #[default]
    Unknown,
}

/// Seller- and route-scoped pricing offer with one billing mode and one or more metered components.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawPricingOffer")]
pub struct PricingOffer {
    pub seller_id: String,
    pub seller_role: SellerRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    /// Shared by every component; distinct modes require distinct offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_mode: Option<BillingMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_until: Option<String>,
    pub components: Vec<ChargeComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verified: Option<String>,
    #[serde(default)]
    pub confidence: OfferConfidence,
}

#[derive(Deserialize)]
struct RawPricingOffer {
    seller_id: String,
    seller_role: SellerRole,
    #[serde(default)]
    route: Option<String>,
    #[serde(default)]
    operation: Option<String>,
    #[serde(default)]
    billing_mode: Option<BillingMode>,
    #[serde(default)]
    effective_from: Option<String>,
    #[serde(default)]
    effective_until: Option<String>,
    components: Vec<ChargeComponent>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    source_location: Option<String>,
    #[serde(default)]
    observed_at: Option<String>,
    #[serde(default)]
    last_verified: Option<String>,
    #[serde(default)]
    confidence: OfferConfidence,
}

impl TryFrom<RawPricingOffer> for PricingOffer {
    type Error = PricingContractError;

    fn try_from(raw: RawPricingOffer) -> Result<Self, Self::Error> {
        let component_modes: std::collections::BTreeSet<BillingMode> = raw
            .components
            .iter()
            .filter_map(|component| component.qualifiers.billing_mode)
            .collect();
        if component_modes.len() > 1
            || raw.billing_mode.is_some_and(|mode| {
                component_modes
                    .iter()
                    .any(|component_mode| *component_mode != mode)
            })
        {
            return Err(PricingContractError::ConflictingOfferBillingModes);
        }
        let billing_mode = raw
            .billing_mode
            .or_else(|| component_modes.iter().next().copied());
        let mut components = raw.components;
        for component in &mut components {
            component.qualifiers.billing_mode = None;
        }
        let offer = Self {
            seller_id: raw.seller_id,
            seller_role: raw.seller_role,
            route: raw.route,
            operation: raw.operation,
            billing_mode,
            effective_from: raw.effective_from,
            effective_until: raw.effective_until,
            components,
            source_url: raw.source_url,
            source_location: raw.source_location,
            observed_at: raw.observed_at,
            last_verified: raw.last_verified,
            confidence: raw.confidence,
        };
        offer.validate()?;
        Ok(offer)
    }
}

impl PricingOffer {
    pub fn validate(&self) -> Result<(), PricingContractError> {
        if self.seller_id.trim().is_empty() {
            return Err(PricingContractError::InvalidOfferSeller);
        }
        if self.components.is_empty() {
            return Err(PricingContractError::EmptyOfferComponents);
        }
        if let Some(from) = &self.effective_from
            && !crate::catalog_validate::is_valid_ymd(from)
        {
            return Err(PricingContractError::InvalidEffectiveDate);
        }
        if let Some(until) = &self.effective_until
            && !crate::catalog_validate::is_valid_ymd(until)
        {
            return Err(PricingContractError::InvalidEffectiveDate);
        }
        if let (Some(from), Some(until)) = (&self.effective_from, &self.effective_until)
            && from > until
        {
            return Err(PricingContractError::InvalidEffectiveRange);
        }
        for component in &self.components {
            if component.qualifiers.billing_mode.is_some() {
                return Err(PricingContractError::ConflictingOfferBillingModes);
            }
            component.validate()?;
        }
        Ok(())
    }

    /// Uses the canonical offer-level mode, independent of component order.
    pub fn key(&self) -> OfferKey {
        OfferKey {
            seller_id: self.seller_id.clone(),
            seller_role: self.seller_role,
            route: self.route.clone(),
            operation: self.operation.clone(),
            billing_mode: self.billing_mode,
            effective_from: self.effective_from.clone(),
            effective_until: self.effective_until.clone(),
        }
    }

    /// Only `Official` offers are eligible for authoritative coverage and ranking.
    pub fn is_authoritative_for_ranking(&self) -> bool {
        self.confidence == OfferConfidence::Official
    }
}

/// Exact outcome of comparing an observed charge component against a catalog component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PricingComparisonOutcome {
    ComparableChange {
        old_rate: ExactDecimal,
        new_rate: ExactDecimal,
        unit_note: String,
    },
    EquivalentNormalizedPrice,
    MissingObservation,
    IncompatibleDimensions {
        reason: String,
    },
    AmbiguousTier {
        reason: String,
    },
    ConflictingSource {
        reason: String,
    },
    UnknownState {
        reason: String,
    },
}

/// Compares two charge components using exact rational rescaling when dimensions
/// and material qualifiers match.
pub fn compare_components(
    observed: &ChargeComponent,
    catalog: &ChargeComponent,
) -> PricingComparisonOutcome {
    if let Err(err) = observed.validate() {
        return validation_error_to_outcome("observed", err);
    }
    if let Err(err) = catalog.validate() {
        return validation_error_to_outcome("catalog", err);
    }

    if observed.direction != catalog.direction {
        return PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!(
                "billing direction mismatch: observed={:?}, catalog={:?}",
                observed.direction, catalog.direction
            ),
        };
    }

    if observed.modality != catalog.modality {
        return PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!(
                "pricing modality mismatch: observed={:?}, catalog={:?}",
                observed.modality, catalog.modality
            ),
        };
    }

    if !observed.meter.is_compatible_with(&catalog.meter) {
        return PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!(
                "billing meter mismatch: observed={:?}, catalog={:?}",
                observed.meter, catalog.meter
            ),
        };
    }

    if observed.additive != catalog.additive {
        return PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!(
                "component additivity mismatch: observed={}, catalog={}",
                observed.additive, catalog.additive
            ),
        };
    }

    if observed.included_allowance != catalog.included_allowance {
        return PricingComparisonOutcome::IncompatibleDimensions {
            reason: "included allowance differs between observed and catalog components".into(),
        };
    }

    if let Some(outcome) = compare_qualifiers(&observed.qualifiers, &catalog.qualifiers) {
        return outcome;
    }

    if !observed.state.is_priced_or_free() || !catalog.state.is_priced_or_free() {
        return PricingComparisonOutcome::UnknownState {
            reason: format!(
                "cannot compare unpriced states: observed={:?}, catalog={:?}",
                observed.state, catalog.state
            ),
        };
    }

    if let (Some(obs_denom), Some(cat_denom)) = (&observed.denomination, &catalog.denomination)
        && !obs_denom.is_comparable_with(cat_denom)
    {
        return PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!(
                "denomination mismatch ({obs_denom} vs {cat_denom}); never auto-convert currencies or credits"
            ),
        };
    }

    let (mul_num, mul_den) = match (&observed.scale, &catalog.scale) {
        (Some(obs_scale), Some(cat_scale)) => match obs_scale.conversion_factor_to(cat_scale) {
            Ok(factors) => factors,
            Err(err) => {
                return PricingComparisonOutcome::IncompatibleDimensions {
                    reason: err.to_string(),
                };
            }
        },
        _ => (1, 1),
    };

    let obs_rate = observed
        .effective_rate()
        .expect("validated priced-or-free component has effective rate");
    let cat_rate = catalog
        .effective_rate()
        .expect("validated priced-or-free component has effective rate");

    match obs_rate.cmp_rescaled(&cat_rate, mul_num, mul_den) {
        Ok(Ordering::Equal) => PricingComparisonOutcome::EquivalentNormalizedPrice,
        Ok(Ordering::Less | Ordering::Greater) => {
            let unit_note = format_unit_note(observed, catalog);
            PricingComparisonOutcome::ComparableChange {
                old_rate: cat_rate,
                new_rate: obs_rate,
                unit_note,
            }
        }
        Err(err) => PricingComparisonOutcome::IncompatibleDimensions {
            reason: err.to_string(),
        },
    }
}

fn validation_error_to_outcome(side: &str, err: PricingContractError) -> PricingComparisonOutcome {
    match err {
        PricingContractError::AmountNotAllowedForState(_)
        | PricingContractError::PositiveAmountOnFreeComponent
        | PricingContractError::MissingRateForKnownPrice
        | PricingContractError::ZeroRateOnKnownPrice => PricingComparisonOutcome::UnknownState {
            reason: format!("invalid {side} component state: {err}"),
        },
        _ => PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!("invalid {side} component: {err}"),
        },
    }
}

fn compare_qualifiers(
    observed: &BillingQualifiers,
    catalog: &BillingQualifiers,
) -> Option<PricingComparisonOutcome> {
    if observed.tier_name != catalog.tier_name
        || observed.prompt_min_tokens != catalog.prompt_min_tokens
        || observed.prompt_max_tokens != catalog.prompt_max_tokens
        || observed.plan_eligibility != catalog.plan_eligibility
    {
        return Some(PricingComparisonOutcome::AmbiguousTier {
            reason: "tier qualifiers (tier_name, prompt bounds, or plan_eligibility) do not match"
                .into(),
        });
    }

    let mut diffs = Vec::new();
    if observed.region != catalog.region {
        diffs.push("region");
    }
    if observed.resolution != catalog.resolution {
        diffs.push("resolution");
    }
    if observed.quality != catalog.quality {
        diffs.push("quality");
    }
    if observed.voice_tier != catalog.voice_tier {
        diffs.push("voice_tier");
    }
    if observed.billing_mode != catalog.billing_mode {
        diffs.push("billing_mode");
    }
    if observed.minimum_billable_quantity != catalog.minimum_billable_quantity {
        diffs.push("minimum_billable_quantity");
    }
    if observed.rounding_rule != catalog.rounding_rule {
        diffs.push("rounding_rule");
    }

    if diffs.is_empty() {
        None
    } else {
        Some(PricingComparisonOutcome::IncompatibleDimensions {
            reason: format!("material qualifiers differ: {}", diffs.join(", ")),
        })
    }
}

fn format_unit_note(observed: &ChargeComponent, catalog: &ChargeComponent) -> String {
    let cat_denom = catalog
        .denomination
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "free".to_string());
    let obs_denom = observed
        .denomination
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "free".to_string());

    match (&catalog.scale, &observed.scale) {
        (Some(cat_scale), Some(obs_scale)) if cat_scale == obs_scale && cat_denom == obs_denom => {
            format!("{cat_denom} {cat_scale}")
        }
        (Some(cat_scale), Some(obs_scale)) => {
            format!("catalog: {cat_denom} {cat_scale}; observed: {obs_denom} {obs_scale}")
        }
        (Some(cat_scale), None) => {
            format!("catalog: {cat_denom} {cat_scale}; observed: {obs_denom}")
        }
        (None, Some(obs_scale)) => {
            format!("catalog: {cat_denom}; observed: {obs_denom} {obs_scale}")
        }
        (None, None) => format!("catalog: {cat_denom}; observed: {obs_denom}"),
    }
}

/// Identity key matching offers across observed and catalog offer lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct OfferKey {
    pub seller_id: String,
    pub seller_role: SellerRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    /// Distinguishes separately billed execution modes for the same seller operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_mode: Option<BillingMode>,
    /// Temporal rates are separate offers even when their seller and operation match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_until: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferMatchStatus {
    Matched,
    NewObservedOffer,
    MissingObservedOffer,
    ConflictingOffer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentComparison {
    pub meter: BillingMeter,
    pub direction: BillingDirection,
    pub modality: PricingModality,
    pub qualifiers: BillingQualifiers,
    pub outcome: PricingComparisonOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferComparison {
    pub key: OfferKey,
    pub status: OfferMatchStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_confidence: Option<OfferConfidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_confidence: Option<OfferConfidence>,
    pub components: Vec<ComponentComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer_outcome: Option<PricingComparisonOutcome>,
}

/// Compares offers grouped by seller, role, route, operation, billing mode, and effective date window.
pub fn compare_offer_lists(
    observed: &[PricingOffer],
    catalog: &[PricingOffer],
) -> Vec<OfferComparison> {
    let mut obs_by_key: BTreeMap<OfferKey, Vec<&PricingOffer>> = BTreeMap::new();
    let mut cat_by_key: BTreeMap<OfferKey, Vec<&PricingOffer>> = BTreeMap::new();
    let mut invalid_obs: BTreeMap<OfferKey, Vec<String>> = BTreeMap::new();
    let mut invalid_cat: BTreeMap<OfferKey, Vec<String>> = BTreeMap::new();
    let mut all_keys: BTreeMap<OfferKey, ()> = BTreeMap::new();

    for offer in observed {
        let key = offer.key();
        all_keys.insert(key.clone(), ());
        match offer.validate() {
            Ok(()) => obs_by_key.entry(key).or_default().push(offer),
            Err(err) => invalid_obs.entry(key).or_default().push(err.to_string()),
        }
    }
    for offer in catalog {
        let key = offer.key();
        all_keys.insert(key.clone(), ());
        match offer.validate() {
            Ok(()) => cat_by_key.entry(key).or_default().push(offer),
            Err(err) => invalid_cat.entry(key).or_default().push(err.to_string()),
        }
    }

    let mut results = Vec::with_capacity(all_keys.len());
    for key in all_keys.into_keys() {
        let invalid_observed = invalid_obs.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let invalid_catalog = invalid_cat.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        if !invalid_observed.is_empty() || !invalid_catalog.is_empty() {
            let mut reasons = Vec::new();
            if !invalid_observed.is_empty() {
                reasons.push(format!(
                    "invalid observed offer: {}",
                    invalid_observed.join("; ")
                ));
            }
            if !invalid_catalog.is_empty() {
                reasons.push(format!(
                    "invalid catalog offer: {}",
                    invalid_catalog.join("; ")
                ));
            }
            results.push(OfferComparison {
                key,
                status: OfferMatchStatus::ConflictingOffer,
                observed_confidence: None,
                catalog_confidence: None,
                components: Vec::new(),
                offer_outcome: Some(PricingComparisonOutcome::ConflictingSource {
                    reason: reasons.join("; "),
                }),
            });
            continue;
        }
        let obs_list = obs_by_key.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        let cat_list = cat_by_key.get(&key).map(Vec::as_slice).unwrap_or(&[]);

        let obs_unique = match collapse_identical_offers(obs_list) {
            Ok(opt) => opt,
            Err(reason) => {
                results.push(OfferComparison {
                    key,
                    status: OfferMatchStatus::ConflictingOffer,
                    observed_confidence: None,
                    catalog_confidence: cat_list.first().map(|o| o.confidence),
                    components: Vec::new(),
                    offer_outcome: Some(PricingComparisonOutcome::ConflictingSource {
                        reason: format!("conflicting observed offers: {reason}"),
                    }),
                });
                continue;
            }
        };

        let cat_unique = match collapse_identical_offers(cat_list) {
            Ok(opt) => opt,
            Err(reason) => {
                results.push(OfferComparison {
                    key,
                    status: OfferMatchStatus::ConflictingOffer,
                    observed_confidence: obs_unique.map(|o| o.confidence),
                    catalog_confidence: None,
                    components: Vec::new(),
                    offer_outcome: Some(PricingComparisonOutcome::ConflictingSource {
                        reason: format!("conflicting catalog offers: {reason}"),
                    }),
                });
                continue;
            }
        };

        match (obs_unique, cat_unique) {
            (None, Some(cat_offer)) => {
                let components = cat_offer
                    .components
                    .iter()
                    .map(|c| ComponentComparison {
                        meter: c.meter.clone(),
                        direction: c.direction,
                        modality: c.modality,
                        qualifiers: c.qualifiers.clone(),
                        outcome: PricingComparisonOutcome::MissingObservation,
                    })
                    .collect();
                results.push(OfferComparison {
                    key,
                    status: OfferMatchStatus::MissingObservedOffer,
                    observed_confidence: None,
                    catalog_confidence: Some(cat_offer.confidence),
                    components,
                    offer_outcome: Some(PricingComparisonOutcome::MissingObservation),
                });
            }
            (Some(obs_offer), None) => {
                results.push(OfferComparison {
                    key,
                    status: OfferMatchStatus::NewObservedOffer,
                    observed_confidence: Some(obs_offer.confidence),
                    catalog_confidence: None,
                    components: Vec::new(),
                    offer_outcome: None,
                });
            }
            (Some(obs_offer), Some(cat_offer)) => {
                let offer_outcome = if obs_offer.effective_from != cat_offer.effective_from
                    || obs_offer.effective_until != cat_offer.effective_until
                {
                    Some(PricingComparisonOutcome::IncompatibleDimensions {
                        reason: "effective date window differs between observed and catalog offer"
                            .into(),
                    })
                } else {
                    None
                };
                let components =
                    compare_offer_components(&obs_offer.components, &cat_offer.components);
                results.push(OfferComparison {
                    key,
                    status: OfferMatchStatus::Matched,
                    observed_confidence: Some(obs_offer.confidence),
                    catalog_confidence: Some(cat_offer.confidence),
                    components,
                    offer_outcome,
                });
            }
            (None, None) => {}
        }
    }

    results
}

fn collapse_identical_offers<'a>(
    offers: &[&'a PricingOffer],
) -> Result<Option<&'a PricingOffer>, &'static str> {
    let Some((first, rest)) = offers.split_first() else {
        return Ok(None);
    };
    for other in rest {
        if other.components != first.components
            || other.effective_from != first.effective_from
            || other.effective_until != first.effective_until
            || other.confidence != first.confidence
        {
            return Err(
                "multiple conflicting offers share the same seller/route/operation/mode/date key",
            );
        }
    }
    Ok(Some(*first))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ComponentBucketKey<'a> {
    meter: MeterComparisonKey<'a>,
    direction: BillingDirection,
    modality: PricingModality,
    additive: bool,
}

fn component_bucket_key(c: &ChargeComponent) -> ComponentBucketKey<'_> {
    ComponentBucketKey {
        meter: c.meter.comparison_key(),
        direction: c.direction,
        modality: c.modality,
        additive: c.additive,
    }
}

fn compare_offer_components(
    observed: &[ChargeComponent],
    catalog: &[ChargeComponent],
) -> Vec<ComponentComparison> {
    let mut obs_buckets: BTreeMap<ComponentBucketKey<'_>, Vec<&ChargeComponent>> = BTreeMap::new();
    let mut cat_buckets: BTreeMap<ComponentBucketKey<'_>, Vec<&ChargeComponent>> = BTreeMap::new();
    let mut all_buckets: BTreeMap<ComponentBucketKey<'_>, ()> = BTreeMap::new();

    for c in observed {
        let key = component_bucket_key(c);
        all_buckets.insert(key.clone(), ());
        obs_buckets.entry(key).or_default().push(c);
    }
    for c in catalog {
        let key = component_bucket_key(c);
        all_buckets.insert(key.clone(), ());
        cat_buckets.entry(key).or_default().push(c);
    }

    let mut out = Vec::new();
    for bucket in all_buckets.into_keys() {
        let obs_list = obs_buckets.get(&bucket).map(Vec::as_slice).unwrap_or(&[]);
        let cat_list = cat_buckets.get(&bucket).map(Vec::as_slice).unwrap_or(&[]);

        if obs_list.len() == 1 && cat_list.len() == 1 {
            let obs = obs_list[0];
            let cat = cat_list[0];
            out.push(ComponentComparison {
                meter: cat.meter.clone(),
                direction: cat.direction,
                modality: cat.modality,
                qualifiers: cat.qualifiers.clone(),
                outcome: compare_components(obs, cat),
            });
            continue;
        }

        if obs_list.is_empty() {
            for cat in cat_list {
                out.push(ComponentComparison {
                    meter: cat.meter.clone(),
                    direction: cat.direction,
                    modality: cat.modality,
                    qualifiers: cat.qualifiers.clone(),
                    outcome: PricingComparisonOutcome::MissingObservation,
                });
            }
            continue;
        }

        if cat_list.is_empty() {
            for obs in obs_list {
                out.push(ComponentComparison {
                    meter: obs.meter.clone(),
                    direction: obs.direction,
                    modality: obs.modality,
                    qualifiers: obs.qualifiers.clone(),
                    outcome: PricingComparisonOutcome::IncompatibleDimensions {
                        reason: "observed component meter has no counterpart in catalog offer"
                            .into(),
                    },
                });
            }
            continue;
        }

        // Multi-component bucket (e.g., prompt-length tiers or regional variants): match by
        // material qualifiers.
        let mut obs_by_qual: BTreeMap<MaterialQualifiersKey<'_>, Vec<&ChargeComponent>> =
            BTreeMap::new();
        let mut cat_by_qual: BTreeMap<MaterialQualifiersKey<'_>, Vec<&ChargeComponent>> =
            BTreeMap::new();
        let mut qual_keys: BTreeMap<MaterialQualifiersKey<'_>, ()> = BTreeMap::new();

        for obs in obs_list {
            let qk = obs.qualifiers.without_notes();
            qual_keys.insert(qk.clone(), ());
            obs_by_qual.entry(qk).or_default().push(obs);
        }
        for cat in cat_list {
            let qk = cat.qualifiers.without_notes();
            qual_keys.insert(qk.clone(), ());
            cat_by_qual.entry(qk).or_default().push(cat);
        }

        let mut unmatched_obs = Vec::new();
        let mut unmatched_cat = Vec::new();

        for qk in qual_keys.into_keys() {
            let obs_q = obs_by_qual.get(&qk).map(Vec::as_slice).unwrap_or(&[]);
            let cat_q = cat_by_qual.get(&qk).map(Vec::as_slice).unwrap_or(&[]);

            let obs_single = match collapse_identical_components(obs_q) {
                Ok(c) => c,
                Err(first) => {
                    out.push(ComponentComparison {
                        meter: first.meter.clone(),
                        direction: first.direction,
                        modality: first.modality,
                        qualifiers: first.qualifiers.clone(),
                        outcome: PricingComparisonOutcome::ConflictingSource {
                            reason: "conflicting duplicate observed components with identical qualifiers"
                                .into(),
                        },
                    });
                    continue;
                }
            };
            let cat_single = match collapse_identical_components(cat_q) {
                Ok(c) => c,
                Err(first) => {
                    out.push(ComponentComparison {
                        meter: first.meter.clone(),
                        direction: first.direction,
                        modality: first.modality,
                        qualifiers: first.qualifiers.clone(),
                        outcome: PricingComparisonOutcome::ConflictingSource {
                            reason:
                                "conflicting duplicate catalog components with identical qualifiers"
                                    .into(),
                        },
                    });
                    continue;
                }
            };

            match (obs_single, cat_single) {
                (Some(obs), Some(cat)) => {
                    out.push(ComponentComparison {
                        meter: cat.meter.clone(),
                        direction: cat.direction,
                        modality: cat.modality,
                        qualifiers: cat.qualifiers.clone(),
                        outcome: compare_components(obs, cat),
                    });
                }
                (Some(obs), None) => unmatched_obs.push(obs),
                (None, Some(cat)) => unmatched_cat.push(cat),
                (None, None) => {}
            }
        }

        if !unmatched_obs.is_empty() && !unmatched_cat.is_empty() {
            let any_tier = unmatched_obs.iter().any(|c| c.qualifiers.has_tier_fields())
                || unmatched_cat.iter().any(|c| c.qualifiers.has_tier_fields());
            for cat in unmatched_cat {
                let outcome = if any_tier {
                    PricingComparisonOutcome::AmbiguousTier {
                        reason: "unmatched or overlapping tiers for the same billing meter".into(),
                    }
                } else {
                    PricingComparisonOutcome::IncompatibleDimensions {
                        reason: "unmatched material qualifiers for the same billing meter".into(),
                    }
                };
                out.push(ComponentComparison {
                    meter: cat.meter.clone(),
                    direction: cat.direction,
                    modality: cat.modality,
                    qualifiers: cat.qualifiers.clone(),
                    outcome,
                });
            }
        } else {
            for cat in unmatched_cat {
                out.push(ComponentComparison {
                    meter: cat.meter.clone(),
                    direction: cat.direction,
                    modality: cat.modality,
                    qualifiers: cat.qualifiers.clone(),
                    outcome: PricingComparisonOutcome::MissingObservation,
                });
            }
            for obs in unmatched_obs {
                out.push(ComponentComparison {
                    meter: obs.meter.clone(),
                    direction: obs.direction,
                    modality: obs.modality,
                    qualifiers: obs.qualifiers.clone(),
                    outcome: PricingComparisonOutcome::IncompatibleDimensions {
                        reason:
                            "observed component qualifiers have no counterpart in catalog offer"
                                .into(),
                    },
                });
            }
        }
    }

    out
}

fn collapse_identical_components<'a>(
    components: &[&'a ChargeComponent],
) -> Result<Option<&'a ChargeComponent>, &'a ChargeComponent> {
    let Some((first, rest)) = components.split_first() else {
        return Ok(None);
    };
    for other in rest {
        if *other != *first {
            return Err(*first);
        }
    }
    Ok(Some(*first))
}

/// Projects a legacy scraper `PricingEntry` and `PricingState` into typed `ChargeComponent`s
/// while strictly preserving BE-02 data-integrity semantics:
/// - `Unknown`, `NotPublished`, and `NotApplicable` never carry amounts.
/// - Historical all-zero records without explicit `PricingState::Free` remain `Unknown`.
/// - Missing or invalid currency prevents emitting `KnownPrice`.
pub fn legacy_pricing_to_components(
    currency: Option<&str>,
    pricing: Option<&PricingEntry>,
    pricing_state: Option<PricingState>,
) -> Vec<ChargeComponent> {
    let specs = legacy_field_specs(pricing);

    match pricing_state {
        Some(
            state @ (PricingState::Unknown
            | PricingState::NotPublished
            | PricingState::NotApplicable),
        ) => {
            let component_state = ComponentState::from_legacy_state(state);
            let reason = match component_state {
                ComponentState::Unknown => "legacy pricing_state is unknown",
                ComponentState::NotPubliclyPriced => "legacy pricing_state is not_published",
                ComponentState::NotApplicable => "legacy pricing_state is not_applicable",
                _ => unreachable!(),
            };
            if specs.is_empty() {
                vec![unpriced_legacy_placeholder(component_state, reason)]
            } else {
                specs
                    .into_iter()
                    .map(|spec| ChargeComponent {
                        meter: spec.meter,
                        direction: spec.direction,
                        modality: spec.modality,
                        state: component_state,
                        rate: None,
                        denomination: None,
                        scale: Some(spec.scale),
                        qualifiers: spec.qualifiers,
                        included_allowance: None,
                        additive: true,
                        reason: Some(reason.to_string()),
                    })
                    .collect()
            }
        }
        Some(PricingState::Free) => {
            if specs.is_empty() {
                return vec![ChargeComponent::known_free(
                    BillingMeter::Custom("legacy_pricing".to_string()),
                    BillingDirection::Operation,
                    PricingModality::Generic,
                )];
            }
            specs
                .into_iter()
                .map(|spec| {
                    if spec.value == 0.0 {
                        ChargeComponent::known_free(spec.meter, spec.direction, spec.modality)
                            .with_scale(spec.scale)
                            .with_qualifiers(spec.qualifiers)
                    } else {
                        ChargeComponent::unknown(
                            spec.meter,
                            spec.direction,
                            spec.modality,
                            Some(
                                "contradictory legacy pricing: pricing_state=free with non-zero amount"
                                    .to_string(),
                            ),
                        )
                        .with_scale(spec.scale)
                        .with_qualifiers(spec.qualifiers)
                    }
                })
                .collect()
        }
        None | Some(PricingState::Published) => {
            let Some(entry) = pricing else {
                return vec![unpriced_legacy_placeholder(
                    ComponentState::Unknown,
                    "legacy pricing is absent",
                )];
            };
            if specs.is_empty() {
                return vec![unpriced_legacy_placeholder(
                    ComponentState::Unknown,
                    "legacy pricing contains no numeric meters",
                )];
            }

            let all_zero = specs.iter().all(|spec| spec.value == 0.0);
            if all_zero {
                return specs
                    .into_iter()
                    .map(|spec| {
                        ChargeComponent::unknown(
                            spec.meter,
                            spec.direction,
                            spec.modality,
                            Some(
                                "historical all-zero legacy pricing without explicit free state remains unknown"
                                    .to_string(),
                            ),
                        )
                        .with_scale(spec.scale)
                        .with_qualifiers(spec.qualifiers)
                    })
                    .collect();
            }

            let denomination = currency
                .or(entry.currency.as_deref())
                .and_then(|code| Denomination::iso_currency(code).ok());

            specs
                .into_iter()
                .map(|spec| {
                    let Some(denom) = denomination.clone() else {
                        return ChargeComponent::unknown(
                            spec.meter,
                            spec.direction,
                            spec.modality,
                            Some("missing or invalid ISO currency on legacy pricing".to_string()),
                        )
                        .with_scale(spec.scale)
                        .with_qualifiers(spec.qualifiers);
                    };
                    match ExactDecimal::from_f64_checked(spec.value) {
                        Ok(dec) if !dec.is_zero() => ChargeComponent {
                            meter: spec.meter,
                            direction: spec.direction,
                            modality: spec.modality,
                            state: ComponentState::KnownPrice,
                            rate: Some(dec),
                            denomination: Some(denom),
                            scale: Some(spec.scale),
                            qualifiers: spec.qualifiers,
                            included_allowance: None,
                            additive: true,
                            reason: None,
                        },
                        Ok(_) => ChargeComponent::unknown(
                            spec.meter,
                            spec.direction,
                            spec.modality,
                            Some(
                                "zero legacy rate without explicit free state cannot be promoted to known_free"
                                    .to_string(),
                            ),
                        )
                        .with_scale(spec.scale)
                        .with_qualifiers(spec.qualifiers),
                        Err(err) => ChargeComponent::unknown(
                            spec.meter,
                            spec.direction,
                            spec.modality,
                            Some(format!("invalid legacy float amount: {err}")),
                        )
                        .with_scale(spec.scale)
                        .with_qualifiers(spec.qualifiers),
                    }
                })
                .collect()
        }
    }
}

fn unpriced_legacy_placeholder(state: ComponentState, reason: &str) -> ChargeComponent {
    ChargeComponent {
        meter: BillingMeter::Custom("legacy_pricing".to_string()),
        direction: BillingDirection::Operation,
        modality: PricingModality::Generic,
        state,
        rate: None,
        denomination: None,
        scale: None,
        qualifiers: BillingQualifiers::default(),
        included_allowance: None,
        additive: true,
        reason: Some(reason.to_string()),
    }
}

struct LegacyFieldSpec {
    meter: BillingMeter,
    direction: BillingDirection,
    modality: PricingModality,
    scale: BillingScale,
    qualifiers: BillingQualifiers,
    value: f64,
}

fn legacy_field_specs(pricing: Option<&PricingEntry>) -> Vec<LegacyFieldSpec> {
    let Some(p) = pricing else {
        return Vec::new();
    };
    let mut specs = Vec::new();
    let has_tiers = p.tiers.as_ref().is_some_and(|tiers| !tiers.is_empty());
    let has_tiered_cached = p
        .tiers
        .as_ref()
        .is_some_and(|tiers| tiers.iter().any(|t| t.cached_input.is_some()));

    if let Some(tiers) = &p.tiers {
        for tier in tiers {
            let qualifiers = BillingQualifiers {
                prompt_max_tokens: tier.max_prompt_tokens,
                ..Default::default()
            };
            if let Some(v) = tier.input {
                specs.push(LegacyFieldSpec {
                    meter: BillingMeter::InputTokens,
                    direction: BillingDirection::Input,
                    modality: PricingModality::Text,
                    scale: BillingScale::per_million_tokens(),
                    qualifiers: qualifiers.clone(),
                    value: v,
                });
            }
            if let Some(v) = tier.output {
                specs.push(LegacyFieldSpec {
                    meter: BillingMeter::OutputTokens,
                    direction: BillingDirection::Output,
                    modality: PricingModality::Text,
                    scale: BillingScale::per_million_tokens(),
                    qualifiers: qualifiers.clone(),
                    value: v,
                });
            }
            if let Some(v) = tier.cached_input {
                specs.push(LegacyFieldSpec {
                    meter: BillingMeter::CachedInputTokens,
                    direction: BillingDirection::CachedRead,
                    modality: PricingModality::Text,
                    scale: BillingScale::per_million_tokens(),
                    qualifiers,
                    value: v,
                });
            }
        }
    }

    if !has_tiers {
        if let Some(v) = p.input {
            specs.push(LegacyFieldSpec {
                meter: BillingMeter::InputTokens,
                direction: BillingDirection::Input,
                modality: PricingModality::Text,
                scale: BillingScale::per_million_tokens(),
                qualifiers: BillingQualifiers::default(),
                value: v,
            });
        }
        if let Some(v) = p.output {
            specs.push(LegacyFieldSpec {
                meter: BillingMeter::OutputTokens,
                direction: BillingDirection::Output,
                modality: PricingModality::Text,
                scale: BillingScale::per_million_tokens(),
                qualifiers: BillingQualifiers::default(),
                value: v,
            });
        }
    }
    if !has_tiered_cached && let Some(v) = p.cached_input {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::CachedInputTokens,
            direction: BillingDirection::CachedRead,
            modality: PricingModality::Text,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.batch_input {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::BatchInputTokens,
            direction: BillingDirection::Input,
            modality: PricingModality::Text,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.batch_output {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::BatchOutputTokens,
            direction: BillingDirection::Output,
            modality: PricingModality::Text,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.reasoning {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::ReasoningTokens,
            direction: BillingDirection::Output,
            modality: PricingModality::Text,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.request_fee {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::Requests,
            direction: BillingDirection::Request,
            modality: PricingModality::Generic,
            scale: BillingScale::per_one(BillingUnitKind::Requests),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.search_fee {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::SearchOperations,
            direction: BillingDirection::Operation,
            modality: PricingModality::Generic,
            scale: BillingScale::per_one(BillingUnitKind::SearchOperations),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.per_image {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::Images,
            direction: BillingDirection::Operation,
            modality: PricingModality::Image,
            scale: BillingScale::per_one(BillingUnitKind::Images),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.per_second {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::AudioSeconds,
            direction: BillingDirection::Operation,
            modality: PricingModality::Audio,
            scale: BillingScale::per_one(BillingUnitKind::AudioSeconds),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.per_minute {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::AudioMinutes,
            direction: BillingDirection::Operation,
            modality: PricingModality::Audio,
            scale: BillingScale::per_one(BillingUnitKind::AudioMinutes),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.per_million_chars {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::Characters,
            direction: BillingDirection::Operation,
            modality: PricingModality::Text,
            scale: BillingScale::per_million(BillingUnitKind::Characters),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.per_page {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::Pages,
            direction: BillingDirection::Operation,
            modality: PricingModality::Document,
            scale: BillingScale::per_one(BillingUnitKind::Pages),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.input_audio {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::MultimodalInputTokens(TokenModality::Audio),
            direction: BillingDirection::Input,
            modality: PricingModality::Audio,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.input_image {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::MultimodalInputTokens(TokenModality::Image),
            direction: BillingDirection::Input,
            modality: PricingModality::Image,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.input_video {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::MultimodalInputTokens(TokenModality::Video),
            direction: BillingDirection::Input,
            modality: PricingModality::Video,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    if let Some(v) = p.output_audio {
        specs.push(LegacyFieldSpec {
            meter: BillingMeter::MultimodalOutputTokens(TokenModality::Audio),
            direction: BillingDirection::Output,
            modality: PricingModality::Audio,
            scale: BillingScale::per_million_tokens(),
            qualifiers: BillingQualifiers::default(),
            value: v,
        });
    }
    specs
}

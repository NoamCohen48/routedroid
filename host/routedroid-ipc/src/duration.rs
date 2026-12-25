//! Durations as people type them in the clients.

use std::time::Duration;

use anyhow::{Context, Result};
use jiff::{Span, SpanRelativeTo};

/// A duration like `500ms`, `90s`, `1h 30m` or `2d`; a bare `0` is zero.
pub fn duration(text: &str) -> Result<Duration> {
    let text = text.trim();
    if text == "0" {
        return Ok(Duration::ZERO);
    }
    let span: Span = text.parse().context("expected a duration like 90s or 5m")?;
    let signed = span.to_duration(SpanRelativeTo::days_are_24_hours())?;
    Duration::try_from(signed).context("a duration cannot be negative")
}

#[cfg(test)]
mod tests;

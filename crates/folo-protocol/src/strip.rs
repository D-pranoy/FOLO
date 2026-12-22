//! Stretching positions along a strip to another length (ADR-0039).

/// A span stretched from a strip of `old_count` to one of `new_count` so it keeps its share,
/// with the current studio's arithmetic (`scale_segments`): start and end are scaled and rounded
/// half to even, and the end is never before the start. Returns `(start, count)`.
#[must_use]
pub fn scale_span(start: u64, count: u64, old_count: u64, new_count: u64) -> (u64, u64) {
    if old_count == new_count || old_count == 0 || new_count == 0 {
        return (start, count);
    }
    #[allow(clippy::cast_precision_loss)]
    let ratio = new_count as f64 / old_count as f64;
    let scaled = |value: u64| {
        #[allow(clippy::cast_precision_loss)]
        let value = value as f64;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rounded = (value * ratio).round_ties_even() as u64;
        rounded
    };
    let new_start = scaled(start).min(new_count - 1);
    let end = start + count.max(1) - 1;
    let new_end = scaled(end + 1)
        .saturating_sub(1)
        .max(new_start)
        .min(new_count - 1);
    (new_start, new_end - new_start + 1)
}

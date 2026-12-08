//! How deep a source nests, read on the raw text before it is parsed (#103).
//!
//! The parser and every walk over its tree recurse once per level of nesting, so a file
//! nested deep enough overflows any stack, and a stack overflow aborts the process. A
//! file past [`NESTING_LIMIT`] is not parsed at all: it gets one `nesting_too_deep`
//! diagnostic instead.

/// The deepest bracket nesting a parsed file may have. Written code stays far below it;
/// the build's stack holds it many times over, and the per-level costs that grow with
/// depth (a suite path copied into every nested `describe`) stay small up to it.
pub(crate) const NESTING_LIMIT: usize = 1_000;

/// The code of the diagnostic a file past [`NESTING_LIMIT`] gets.
pub(crate) const CODE: &str = "nesting_too_deep";

/// What that diagnostic says about the file at `path`.
pub(crate) fn message(path: &str) -> String {
    format!("{path}: brackets nest deeper than {NESTING_LIMIT}; the file was not parsed")
}

/// Whether `source` opens more than [`NESTING_LIMIT`] brackets (`(`, `[` or `{`) inside one
/// another. Counted on the raw text, so a bracket in a string or a comment counts too; a
/// closing bracket never takes the depth below zero.
pub(crate) fn too_deep(source: &str) -> bool {
    let mut depth = 0_usize;
    for byte in source.bytes() {
        match byte {
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > NESTING_LIMIT {
                    return true;
                }
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

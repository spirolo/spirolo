//! Damaged copies of the valid reports a reader's suite already holds, for the property that a
//! damaged report loses rows only with a diagnostic that says so.
//!
//! A copy is the report cut at any byte, or the report with one byte replaced by any other.
//! These copies are damaged on purpose: no tool writes them. Random bytes rarely look like a
//! report, so a copy of a valid one reaches past the first parse error into the records.

use std::fmt;

use proptest::prelude::*;
use spirolo_model::Diagnostic;

/// How one valid report was damaged.
#[derive(Clone, Copy)]
enum Damage {
    /// Cut short before this byte.
    Cut(usize),
    /// The byte at this index replaced by this one.
    Replace(usize, u8),
}

/// A damaged copy of a valid report, shown as the damage and the bytes around it when a case
/// fails.
#[derive(Clone)]
pub struct Damaged {
    /// The valid report the copy was made from.
    pub intact: String,
    /// The damaged bytes.
    pub bytes: Vec<u8>,
    damage: Damage,
}

impl fmt::Debug for Damaged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let intact = self.intact.as_bytes();
        let around = |at: usize| {
            let start = at.saturating_sub(40);
            let end = (at + 40).min(intact.len());
            (
                intact[start..at].escape_ascii(),
                intact[at..end].escape_ascii(),
            )
        };
        match self.damage {
            Damage::Cut(at) => {
                let (before, after) = around(at);
                write!(f, "cut at byte {at}: b\"{before}\" | cut | b\"{after}\"")
            }
            Damage::Replace(at, byte) => {
                let (before, after) = around(at);
                write!(
                    f,
                    "byte {at} replaced by b'{}': b\"{before}\" | here | b\"{after}\"",
                    [byte].escape_ascii()
                )
            }
        }
    }
}

/// A copy of one of `reports`, cut at any byte, or, three in four, with one byte replaced by
/// any other.
pub fn copies(reports: &[&str]) -> impl Strategy<Value = Damaged> {
    let reports: Vec<String> = reports.iter().map(|report| (*report).to_owned()).collect();
    let damage = prop_oneof![
        1 => any::<prop::sample::Index>().prop_map(|at| (at, None)),
        3 => (any::<prop::sample::Index>(), any::<u8>()).prop_map(|(at, byte)| (at, Some(byte))),
    ];
    (prop::sample::select(reports), damage).prop_map(|(intact, (at, byte))| {
        let mut bytes = intact.as_bytes().to_vec();
        let damage = match byte {
            None => {
                let at = at.index(bytes.len() + 1);
                bytes.truncate(at);
                Damage::Cut(at)
            }
            Some(byte) => {
                let at = at.index(bytes.len());
                bytes[at] = byte;
                Damage::Replace(at, byte)
            }
        };
        Damaged {
            intact,
            bytes,
            damage,
        }
    })
}

/// The diagnostics of the damaged copy that reading the intact report does not give.
pub fn new_diagnostics<'a>(
    intact: &[Diagnostic],
    damaged: &'a [Diagnostic],
) -> Vec<&'a Diagnostic> {
    damaged
        .iter()
        .filter(|diagnostic| !intact.contains(diagnostic))
        .collect()
}

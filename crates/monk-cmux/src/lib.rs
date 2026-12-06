//! Headless cmux adapter boundary. No transport or discovery is implemented yet.
//!
//! Source-contract research is in `docs/cmux-contract.md`; no installed cmux
//! release is currently certified. The adapter will use a background async
//! runtime, typed JSON, and bounded ordered channels, independently of Rune.
#![forbid(unsafe_code)]

/// Inspected source, not a supported-release declaration.
pub const CONTRACT_CANDIDATE: &str = "426550de431b551e5ebd7159722e25b3f979bdad";

#[cfg(test)]
mod tests {
    #[test]
    fn preview_never_claims_complete_coverage() {
        assert_eq!(
            monk_core::PREVIEW_NOTICE,
            "Live preview — existing status may be unknown"
        );
    }
}

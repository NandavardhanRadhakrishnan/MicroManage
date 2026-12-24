//! MicroManage core: discovery, parsing, indexing and metrics.
//!
//! This crate has no UI and no network dependency. Every number it produces
//! can be traced back to the transcript lines it came from.

pub mod attribution;
pub mod breakdown;
pub mod context;
pub mod deltas;
pub mod detect;
pub mod discovery;
pub mod findings;
pub mod handoff;
pub mod history;
pub mod index;
pub mod item_text;
pub mod lifetime;
pub mod lifetime_page;
pub mod line_detail;
pub mod overview;
pub mod page_flags;
pub mod parse;
pub mod prices;
pub mod references;
pub mod run;
pub mod search;
pub mod source;
pub mod time;
pub mod tool_output;
pub mod tool_rollup;
pub mod transcript;
pub mod version;

/// The version of this crate.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_crate_version() {
        assert_eq!(super::version(), env!("CARGO_PKG_VERSION"));
    }
}

//! The tools this server offers: the read-only cut of the build tool table.
//!
//! Pattern: Filter – a start word that bypasses consent and the allow list is not offered; the start of a run goes through `workflow.run` of the
//! workflow module (user order of 30.12.2026) once its door exists. Until then only the state of the queue is readable: `build.result` and `build.list`.

use capnp_compiler::mcpgen::rt::ToolSpec;
use fs_kernel_mcp::serve::build::BUILD_TOOLS;

/// The word of the start tool that is cut away.
const START: &str = "build.run";

/// The table without the start tool. The cut is by name and fails closed: when the shipped table is not as expected (the start tool is not its first
/// entry, or it names the start tool twice) there is no table, so the server does not start with a tool that can start a run.
///
/// # Errors
/// A text when the shipped table has another shape than the cut expects.
pub fn table() -> Result<&'static [ToolSpec], String> {
    match BUILD_TOOLS.split_first() {
        Some((first, rest)) if first.name == START && rest.iter().all(|t| t.name != START) => {
            Ok(rest)
        }
        _ => Err(format!(
            "the build tool table has another shape: `{START}` is not its first and only start tool, so the read-only cut refuses to start"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::table;

    #[test]
    fn the_start_tool_is_not_offered_and_the_two_readers_are() {
        let names: Vec<&str> = table()
            .expect("the shipped table")
            .iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["build.result", "build.list"]);
    }
}

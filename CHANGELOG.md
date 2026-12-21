# Changelog

## Unreleased

- B1a: crate `fs-build` and binary `fs-build` (`run --wait`, `result`, `list`, `serve`): run objects in a folder store, N pipes through the shared `build.lock.N` files, one cargo call per run with `--keep-going` and JSON messages, diagnostics deduplicated and sorted, full log under `.scratch/build-logs/`.
- B1b: crate and binary `fs-build-mcp`: the queue over MCP (`build.run`, `build.result`, `build.list`), off unless a human turns it on; `Queue::wait_for` (wait with a limit).
- B2a: run kind `test`: `cargo nextest` with a JUnit report beside the log of the run, read with `quick-junit`; the answer lists the counts and every failed test with its output.

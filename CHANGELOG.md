# Changelog

## Unreleased

- B1a: crate `fs-build` and binary `fs-build` (`run --wait`, `result`, `list`, `serve`): run objects in a folder store, N pipes through the shared `build.lock.N` files, one cargo call per run with `--keep-going` and JSON messages, diagnostics deduplicated and sorted, full log under `.scratch/build-logs/`.

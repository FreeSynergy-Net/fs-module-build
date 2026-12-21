# fs-module-build: checklist

What is left to complete this repo. Design: the build-queue cut (`.scratch/ideas/CUT-build-queue-and-mcp.md`).

- [x] B1a: build service and command line: one queue, N pipes from the setting `build.pipes`, full log (all errors and warnings, sorted by file and line) (21.12.2026, on `unreviewed/b1a-build-queue`, review open)
- [x] B1b: the same over MCP (`build.run`, `build.result`, `build.list`; `fs-build-mcp` + `serve::build` in fs-kernel-interfaces) (21.12.2026, on `unreviewed/b1b-build-mcp`, review open)
- [ ] Pin `fs-build-mcp` to the registry version of fs-kernel-mcp at the tag of the interfaces line that carries `serve::build` (today a git rev, DEV-ONLY)
- [ ] Generate the build tool table from the build module's command catalog (today hand-written data in fs-kernel-interfaces)
- [ ] Settings `fs.mcp.enabled` and the key of the connection from the settings module / key store (today environment variables)
- [ ] Store the runs as objects through `ObjectRepository` (kind `BuildRun`, index field `state`) instead of the folder store, once the object host serves the kind (object-layer step 1)
- [ ] Serve the setting `build.pipes` through the settings module (today: shipped defaults + override file)
- [ ] Run kind `test` (nextest with JUnit output, read with `quick-junit`) and the library crate / service split of a module (service, commands catalog, kit rows)
- [ ] Stream the log while cargo runs (today the log is written when cargo ends)
- [ ] Put a memory limit around cargo as `limited.sh` does (profile value, B2)
- [ ] Windows: first CI run of the `windows` job (the crate builds on Windows by design, the pipes use `fs4`)
- [ ] Add the semver baseline job at the first tag
- [ ] Platform objects: Linux, Windows, wasm32, wasip2, with an old-stock list that only shrinks
- [ ] Full review before V1
- [ ] Replace the dev-only git pin of fs-kernel-mcp by the released fs-kernel-interfaces version (after the tag that carries `serve::build`); CI green at exactly the head (review rows 21.12., K4 / K3)
- [ ] Kit row: no connection key in any run object, log or answer
- [ ] Dead-worker check also for Windows and macOS; store the worker's start time (PID reuse)
- [ ] Answer `ping` and cancel while `build.result` waits (wait off the executor)
- [ ] Port the machine guard of build-slot.sh (RAM floor, load ceiling, llama probe, disk steps); until then `pipes` stays at 2 or less
- [ ] The wrapper is Linux data (timeout, sh, limited.sh): take it from the OS family object so Windows runs have limits too; check that rustc children die with the timeout (stop the systemd scope as a whole)

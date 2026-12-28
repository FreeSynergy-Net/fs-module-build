# fs-module-build: checklist

What is left to complete this repo. Design: the build-queue cut (`.scratch/ideas/CUT-build-queue-and-mcp.md`).

- [x] B1a: build service and command line: one queue, N pipes from the setting `build.pipes`, full log (all errors and warnings, sorted by file and line) (21.12.2026, on `unreviewed/b1a-build-queue`, review open)
- [x] B1b: the same over MCP (`build.run`, `build.result`, `build.list`; `fs-build-mcp` + `serve::build` in fs-kernel-interfaces) (21.12.2026, on `unreviewed/b1b-build-mcp`, review open)
- [ ] Pin `fs-build-mcp` to the registry version of fs-kernel-mcp at the tag of the interfaces line that carries `serve::build` (today a git rev, DEV-ONLY)
- [ ] Generate the build tool table from the build module's command catalog (today hand-written data in fs-kernel-interfaces)
- [ ] Settings `fs.mcp.enabled` and the key of the connection from the settings module / key store (today environment variables)
- [ ] Store the runs as objects through `ObjectRepository` (kind `BuildRun`, index field `state`) instead of the folder store, once the object host serves the kind (object-layer step 1)
- [ ] Serve the setting `build.pipes` through the settings module (today: shipped defaults + override file)
- [x] Run kind `test` (nextest, JUnit report read with `quick-junit`, failed tests with their output in the answer) (21.12.2026, B2a)
- [ ] The library crate / service split of a module (service, commands catalog, kit rows)
- [ ] Stream the log while cargo runs (today the log is written when cargo ends)
- [ ] Put a memory limit around cargo as `limited.sh` does (profile value, B2)
- [ ] Windows: first CI run of the `windows` job (the crate builds on Windows by design, the pipes use `fs4`)
- [ ] Add the semver baseline job at the first tag
- [ ] Platform objects: Linux, Windows, wasm32, wasip2, with an old-stock list that only shrinks
- [ ] Full review before V1
- [x] The dev-only git rev of fs-kernel-mcp is replaced by the tag v0.7.11 of fs-kernel-interfaces (21.12.2026); the registry version follows when fs-kernel-mcp is published (`publish = false` today)
- [ ] Kit row: no connection key in any run object, log or answer
- [ ] Dead-worker check also for Windows and macOS; store the worker's start time (PID reuse)
- [ ] Answer `ping` and cancel while `build.result` waits (wait off the executor)
- [ ] Port the machine guard of build-slot.sh (RAM floor, load ceiling, llama probe, disk steps); until then `pipes` stays at 2 or less
- [ ] The wrapper is Linux data (timeout, sh, limited.sh): take it from the OS family object so Windows runs have limits too; check that rustc children die with the timeout (stop the systemd scope as a whole)
- [ ] 21.12. Make the run kind an object (command, after-run reader, rendering) behind one trait · `What::Test` is now decided in three places; before more kinds come, one object per kind (design rule: objects instead of growing `match` chains)
- [ ] 21.12. `TestFailure` fields are bare strings in a public type · give them meaningful objects (for example a `TestName`) instead of `String`

- [ ] Card (25.12.2026, design review of the restructuring wave, modules without a module trait): this module implements no module trait (no `ModuleCore` or `ModuleRead` impl on origin/main; the MCP crate only depends on the interfaces). Decide and record: either the module gets the trait (as a sheet on the object host where its data is objects, or a native `ModuleCore` if it must stay native), or a line in the design says why it is not a module. The same check is owed for the vault, guard, message, place and text modules by their owners.

- [ ] 28.12.2026 B1 PART 1 DONE LOCALLY: the sheet `commands.toml` (kinds `build-run` and `build-diagnostic`; reads only, written by the module's own service; the diagnostics are a kind of their own that follows its run, because a part holds at most 1024 rows and a run can have more messages: this differs from the card text "diagnostic parts", for the advisors to confirm). STILL TO DO for B1: the adapter crate (the `RunStore` over the object host, async host behind the sync trait), the form `runs`, the sheet row on the kit host, CI branch. B1 (fs-code V1, ideas/CUT-coding-studio-2026-12-23.md section 9): the object-host adapter for the run store: kind `build-run` (singular) with diagnostic parts (file, line, column, level, code, text), and a form `runs` (list and one result) so a pane can show them. Covers the existing card "store the runs as objects". Waits for the host sheet path (C5/C2).
- [ ] 28.12.2026 B2 (fs-code V1, SECURITY, rows from two advisors): the door command `build.run` is `human_only` (a build runs build.rs = code of the project) and the flow `build.check-clippy-test.confirmed` ships in this module's own `workflows/` folder (three `call build.run`: check, clippy, test; the touched crate is a `with` input); only the CONFIRMED variant exists (a person's consent proof bound to the word and the digest of the arguments), no AI or bot can start it. The run environment is named for the security rows: its own target directory, no secrets in the environment (an allow list of variables), a memory and time limit. C9 reviews the flow. Waits for B1.
- [ ] 28.12. Card (user answer Q69, 28.12.): the module is the building environment of an author WITHOUT the fs-code program. 1. A project profile by kind: module repo (full gates, the same as the CI runs: one `check` that equals the CI), foreign project (plain build, check, fmt, diagnostics sorted by file and line; our rules off unless the project asks). 2. It runs on a folder with no knowledge of our work folders, patch tables or build slots; the unreleased-crate table is the uncommitted local patch of the workflow `module-patch-local`. 3. The machine guard (RAM floor, load ceiling) stays on, so an author's laptop is not overrun. 4. The setup starts with a CHOOSER (user clarification of Q69, 28.12.): the developer chooses the existing modules and object kinds they need, each shown with what it gives and what it needs; only the chosen ones plus their dependencies are fetched and set up; the data comes from the catalog and the installer library. 5. `fs-build run --wait <folder> check` is the documented author command; its answer is the full result of every target at once. Prepared with the help of an AI assistant (Claude).

# fs-module-builds

The build queue. Every build or check is a run object you can see. One queue runs N pipes (a setting), and every run returns the full result: all errors and warnings at once, sorted by file and line, the same message from two targets listed once. Releases are still built only by the CI.

```
fs-build run --wait /srv/FreeSynergy/fs-kernel-types check -p fs-types   # ask, wait, get every diagnostic
fs-build list                                                             # every run: state, who asked, counts
fs-build result <run>                                                     # the answer of one run again
fs-build serve                                                            # a standing consumer (optional)
```

Start it in the BACKGROUND from a session (the session keeps working and is woken when it ends). While a client waits for its own run it also drives the queue (takes a free pipe, runs the oldest waiting run). The pipes are the same `build.lock.N` files `build-slot.sh` uses, so old and new callers share one slot budget.

## Over MCP (B1b)

`fs-build-mcp` is the MCP server on stdio with the tools `build.run` (returns at once with the run id), `build.result` (waits for the end, up to the limit of the seat, drives the queue meanwhile, returns the whole sorted answer in one result) and `build.list`. It is OFF unless a human sets `FS_BUILD_MCP=on` and gives it a key in `FS_BUILD_MCP_KEY` (stand-ins for the settings `fs.mcp.enabled` and the key store). The seat is the permit profile `seat.ai.builder` of fs-mcp: check, clippy and build below `/srv/FreeSynergy` only; no release builds, no change of `build.pipes`, none of the cargo calls the user denies. Who asked is the seat name, never the key. While sessions run as the same OS user the seat is attribution, not a wall.

Limits: every run starts through the wrapper of the settings (no core dump, a memory limit of its own, a time limit); `build.result` never runs a build, it only looks at the run until it is over or its limit has passed (the runs are driven by waiting command lines, `fs-build serve`, and a driver thread of `fs-build-mcp`); a claim of a process that is gone is given back. The check of a dead worker looks at `/proc` and therefore works on Linux only (elsewhere a worker counts as alive). Keep `pipes` at 2 or less until the machine guard of `build-slot.sh` is ported.

State of B1a: the queue, the pipes, cargo with JSON messages (parsed by `cargo_metadata`), the command line. The store is a folder of run files behind the `RunStore` trait (interim; the object host adapter is a card). Settings are the shipped defaults plus an optional override file (`--settings` / `FS_BUILD_SETTINGS`); the setting `build.pipes` moves to the settings module later.

This repository is built with AI assistance (Claude), reviewed by the FreeSynergy sessions.

License: MIT OR Apache-2.0.

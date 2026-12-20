# fs-module-build

The build queue. Every build or check is a run object you can see. One queue runs N pipes (a setting), and every run returns the full result: all errors and warnings at once, sorted by file and line, the same message from two targets listed once. Releases are still built only by the CI.

```
fs-build run --wait /srv/FreeSynergy/fs-kernel-types check -p fs-types   # ask, wait, get every diagnostic
fs-build list                                                             # every run: state, who asked, counts
fs-build result <run>                                                     # the answer of one run again
fs-build serve                                                            # a standing consumer (optional)
```

Start it in the BACKGROUND from a session (the session keeps working and is woken when it ends). While a client waits for its own run it also drives the queue (takes a free pipe, runs the oldest waiting run). The pipes are the same `build.lock.N` files `build-slot.sh` uses, so old and new callers share one slot budget.

State of B1a: the queue, the pipes, cargo with JSON messages (parsed by `cargo_metadata`), the command line. The store is a folder of run files behind the `RunStore` trait (interim; the object host adapter is a card). Settings are the shipped defaults plus an optional override file (`--settings` / `FS_BUILD_SETTINGS`); the setting `build.pipes` moves to the settings module later.

This repository is built with AI assistance (Claude), reviewed by the FreeSynergy sessions.

License: MIT OR Apache-2.0.

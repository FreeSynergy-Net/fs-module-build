# fs-module-build: checklist

What is left to complete this repo. Design: the build-queue cut.

- [ ] B1a: build service and command line: one queue, N pipes from the setting `build.pipes`, full log (all errors and warnings, sorted by file and line)
- [ ] B1b: the same over MCP (`build.run`, `build.result`), a second session can see the run
- [ ] Platform objects: Linux, Windows, wasm32, wasip2, with an old-stock list that only shrinks
- [ ] Full review before V1

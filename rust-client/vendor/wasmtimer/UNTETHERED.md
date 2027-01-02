# wasmtimer 0.4.5, patched

The browser client's clock: every timer in Iced, matrix-sdk and our calls runs on it. It is
[wasmtimer](https://crates.io/crates/wasmtimer) 0.4.5 (MIT, see [LICENSE](LICENSE)) without
its tests, and with one change in `src/timer/global.rs`:

- **A cleared timeout frees its callback at once.** The library keeps one `setTimeout` for
  the next deadline, and clears it when an earlier one turns up. It left the cleared
  callback to the browser's garbage collector, holding a reference to the timer. After
  about twenty of those, the library's own guard against leaks stopped scheduling, and no
  timer in the page ever fired again.

`scripts/qa_web_calls.py --devices` fails without it. Drop this copy when a release of
wasmtimer no longer has the problem.

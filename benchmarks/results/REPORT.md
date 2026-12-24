# Benchmark report

## v0.3.1 warm measurements — 2026-12-24

Fresh 20-trial warm runs against the `v0.3.1` release executable (built from `99bd7e3`) on `tests/corpus/office.pdf`. This is the first release where the software renderer is the default, and the first to include the startup changes (immediate engine-event wakeup, document open overlapped with window creation). All 60 trials completed with no failures.

| Run | N | Window request p50 / p95 ms | First tile p50 / p95 ms | Tile render p50 / p95 ms | Peak working set p50 MiB |
|---|---:|---:|---:|---:|---:|
| [warm-office-v0.3.1.json](warm-office-v0.3.1.json) (default, software) | 20 | 24.3 / 40.4 | 113.0 / 157.2 | 1.0 / 5.9 | 96.8 |
| [warm-empty-v0.3.1.json](warm-empty-v0.3.1.json) (default, empty window) | 20 | 30.2 / 63.2 | — | — | 36.5 |
| [warm-office-femtovg-v0.3.1.json](warm-office-femtovg-v0.3.1.json) (`SLINT_BACKEND=winit-femtovg`) | 20 | 265.0 / 345.1 | 477.0 / 766.3 | 1.0 / 4.8 | 174.2 |

- **Default vs. v0.3.0 default (FemtoVG)**: first-tile p50 went from 255.0 ms to 113.0 ms and the p95 from 890.4 ms to 157.2 ms. Peak working set fell from 167.7 MiB to 96.8 MiB, and an empty window now needs 36.5 MiB instead of 88.4 MiB.
- **Software vs. FemtoVG on this build**: software publishes the first tile about 4x sooner (113 ms vs. 477 ms) with roughly 45% less memory. FemtoVG remains available with `SLINT_BACKEND=winit-femtovg`.
- **Tile rasterization** is still about 1 ms median on both renderers; the remaining startup time is window and graphics initialization.
- **Limitations are unchanged**: warm runs only, hidden startup window, and image publication rather than verified physical presentation. `first_pixels_from_main_ms` is the apples-to-apples startup figure because the open now begins before the window exists.

---

## v0.3.0 warm measurements — 2026-12-23

Fresh 20-trial warm runs against the `v0.3.0` release executable (`target/release/pdfree.exe`, built from `5a07161`) using `tests/corpus/office.pdf`, 125% DPI, hidden startup window, and the same navigation/zoom schedule as prior runs. See [summary-table.md](summary-table.md) and [summary.json](summary.json).

| Run | N | Window request p50 / p95 ms | First tile p50 / p95 ms | Tile render p50 / p95 ms | Peak working set p50 MiB |
|---|---:|---:|---:|---:|---:|
| [warm-office-v0.3.0.json](warm-office-v0.3.0.json) (FemtoVG) | 20 | 329.4 / 589.9 | 255.0 / 890.4 | 1.0 / 1.7 | 167.7 |
| [warm-empty-v0.3.0.json](warm-empty-v0.3.0.json) (FemtoVG, empty) | 20 | 257.0 / 347.0 | — | — | 88.4 |
| [warm-office-software-v0.3.0.json](warm-office-software-v0.3.0.json) (Software) | 20 | 22.5 / 59.2 | 80.1 / 105.1 | 0.9 / 1.4 | 93.9 |

- **Default FemtoVG vs. prior samples**: First-tile publication p50 improved from **1,027.6 ms** (Oct 9 baseline) and **355.5 ms** (Oct 25 Forms) to **255.0 ms**, though p95 (**890.4 ms**) remained higher than Oct 25 (**434.1 ms**). Peak working set rose to **167.7 MiB** (vs. **133.5 MiB** Oct 9, **152.9 MiB** Oct 25).
- **Software renderer (`SLINT_BACKEND=winit-software`)**: First-tile publication p50/p95 dropped to **80.1 / 105.1 ms** with **22.5 / 59.2 ms** window-show requests and **93.9 MiB** peak working set (vs. **117.2 / 272.5 ms** and **75.2 MiB** on Oct 9).
- **Tile rasterization**: Remains **~0.9–1.0 ms** median across both renderers; graphics/window initialization still dominates startup time.
- **Limitations**: Warm runs only (no post-reboot cold trials), hidden startup window, and image publication rather than verified physical display presentation.

---

# Prototype qualification report — 2026-10-09

The Windows x64 portable prototype builds, launches, and renders real PDF content. It is **not yet a fully qualified viewer release**. The native engine remains provisional, with the 64 MiB native-store target unmet and physical presentation/manual interaction qualification outstanding.

## Recorded evidence

- Formatting, strict Clippy, and 16 tests passed: eight viewport/cache/queue contracts, one clipped-pixel reference comparison, and seven native integration tests. See [validation output](validation.txt).
- The optimized default and optional WGPU configurations built. Native upstream compiler/linker warnings are retained in [release build output](release-build.txt), rather than silently suppressed.
- The packaged executable launched successfully. [Imported DLLs](portable-dependencies.txt) include Windows system libraries and the packaged release VC runtime; libclang/Python are build-only dependencies. A clean second-machine installation has not been tested.
- Seven actual app smoke runs produced before/after navigation/zoom captures: independent W3C and Mozilla documents, transparency, dense vectors, raster images, mixed sizes, and 1,000 pages. See [smoke manifest](corpus-ui-smoke.json), [fixture hashes/provenance](../../tests/corpus/manifest.json), and [manual boundaries](../../docs/manual-validation.md). The raster fixture is synthetic, not a scanned real-world document.

## Warm measurements

See the reproducible [aggregate table](summary-table.md) and [full aggregate values](summary.json). Each renderer run uses 20 fresh processes with filesystem/driver caches left warm, identical office.pdf bytes, 125% DPI, and the same navigation/zoom schedule. The runner requests a **hidden startup window**, which may affect compositor/driver scheduling. This is not a visible-window responsiveness qualification. Raw per-trial data and machine/executable/document hashes are included in each JSON report; local monotonic traces are retained under benchmarks/runs.

The original default build recorded median open-to-first-tile publication of **1,027.6 ms with FemtoVG** and **117.2 ms with software**. Native tile render medians were approximately 1 ms. FemtoVG window-show requests took a median 1,266.4 ms for office.pdf and 1,000.6 ms for the empty window; software's office-window request median was 45.2 ms.

These measurements suggest that graphics/window initialization and UI event delivery dominate native tile rasterization in this environment. Hidden startup and instrumented trace flushing are potential confounders. The measured FemtoVG publication time already exceeds the 250 ms small-PDF goal; software's lower publication time does **not** prove first usable presentation meets that goal. Cold-window performance is unmeasured. No advantage over another reader is claimed.

The separate WGPU-enabled build recorded median first-tile publication of **1,446.0 ms**, p95 2,560.1 ms, and median peak working set 185.1 MiB. It did not improve the publication result in this setup. Its empty-window request median was 1,180.4 ms. WGPU uses a separately hashed executable and the same document/interactions; the 20 fresh processes include first-use pipeline initialization rather than discarding the first run.

For a reproducible software experiment, set `SLINT_BACKEND=winit-software` before launching. The portable default keeps the requested Winit/FemtoVG baseline with software fallback. Renderer selection should be revisited after visible-window frame/presentation profiling.

## Memory and cancellation

Application raster-cache accounting is hard-bounded at 128 MiB; observed raster accounting in the office schedule stayed near 40.1 MiB. Process working set/private memory are sampled separately and include more than that cache. Neither those counters nor the raster counter isolate native-store, Slint-image, or GPU residency. MuPDF 0.8.0's safe API fixes its shared native-store threshold at **256 MiB**, not the requested 64 MiB; it is not a total native-memory cap.

The replacement probe records acknowledgement after vector display-list preparation and shutdown join duration. Worker start is not observed, and active native calls finish. This measures command replacement/cleanup, not a hard native abort or user-visible cancellation presentation.

Across [20 release probe trials](cancellation.json), replacement acknowledgement p50/p95 was **1.16/10.43 ms**, and shutdown join p50/p95 was **0.64/18.46 ms**. See [the generated summary](cancellation-summary.json).

## Unavailable qualification

| Evidence | Status |
|---|---|
| Cold trial reboot-01 | Pending a separate fresh reboot |
| Cold trial reboot-02 | Pending a separate fresh reboot |
| Cold trial reboot-03 | Pending a separate fresh reboot |
| Cold trial reboot-04 | Pending a separate fresh reboot |
| Cold trial reboot-05 | Pending a separate fresh reboot |
| Edge comparison | Edge 154.0.4258.62 installed; comparable presentation/interaction timing unavailable |
| SumatraPDF comparison | Not found on PATH or standard install locations; comparison unavailable |
| Physical presentation / first usable page | Unverified; pixel publication and render callbacks are different milestones |
| Sustained scrolling frame-time percentiles | Unavailable; recorded frame gaps include idle periods |
| Full pointer/keyboard/multi-monitor DPI qualification | Pending manual checks |
| Broad real-world scan fidelity | Synthetic raster fixture exercised; independent scan corpus still needed |

No reboots were performed, and no warm run was relabeled cold. Next qualification work should address visible-window graphics overhead, presentation/frame timing, independent-reader comparisons, and native allocation accounting before adding editing. PDFium remains the next adapter comparison if MuPDF's unresolved limits prevent acceptance.

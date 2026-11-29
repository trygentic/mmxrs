# Snes9x core and widescreen trial

> Historical trial. The `corebench` command and the comparison scripts it
> mentions were removed with the jgenesis core on 2026-11-17.

Snes9x is now the native macOS/Linux default, including multiplayer and the
existing game mods. See [backend/mod compatibility](snes9x-mods.md) for the
integration, build requirements, saved states and jgenesis fallback.

The measurements below describe the earlier independent **solo widescreen**
trial. They do not measure the complete multiplayer/frontend integration.
The standalone trial remains available as a rendering regression tool.

## Results, 2026-10-25

Local macOS arm64, USA Rev 1 ROM, 15,000-frame Unrest clean-reset replay,
1,200 warmup + 13,800 timed frames, CPU overclock off, wide gameplay off.
Both cores produce video and 32,040 Hz float stereo audio. jgenesis uses the
shipping `dist` profile (fat LTO); Snes9x uses upstream `-O3` and LTO.

| Renderer | Output | jgenesis mean / p99 ms | Snes9x mean / p99 ms | Mean speedup |
|---|---:|---:|---:|---:|
| 16:9 | 400x224 | 3.425 / 3.917 | 0.802 / 0.966 | 4.27x |
| 21:9 | 528x224 | 3.780 / 4.311 | 0.826 / 0.969 | 4.58x |
| Original solo, widescreen off (earlier run) | 256x224 | 2.841 / 3.242 | 0.360 / 0.437 | 7.88x |

Each widescreen replay matched Unrest's recorded mode/X/Y on all 13,800
checked frames and ended with the recorded HP 16. The stream traverses the
Highway and enters Chill Penguin's stage. One main-loop lag-counter reading
at frame 13,905 differs between cores (154 vs 155 lag frames), as it did
before the widescreen port. No other measured workload field differs.
Cross-core determinism and mixed-core netplay are not established.

Picture checks: all six 16:9 captures and all ten 21:9 captures match the
jgenesis reference within **two RGB levels per channel at every pixel**,
including the margins and relocated HUD. Samples include boot/menu,
beam-in, Highway pits and objects, boss/cinematic frames, a menu transition,
and Chill Penguin. This small color difference is consistent with the
cores' native palette expansion; the validator allows three levels and
reports the actual maximum. These are sampled images, not exhaustive
per-frame visual equivalence.

The 16:9 run invoked 12,397 display hooks and 14,894 isolated emitter calls,
with zero failed calls and 30,916 emitted margin sprite pieces. The 21:9
run emitted 34,372 pieces. Final Snes9x WRAM is identical to its off run;
the **entire serialized Snes9x machine state** after 15,000 frames of the
21:9 replay is also byte-identical to the widescreen-off run.

Evidence lives under `target/corebench-snes-wide16/` and
`target/corebench-snes-wide21/` (CSV, PPM captures, WRAM, hook counters,
`unrest-smoke.json`, `wide-validation.json`), with console logs next to the
folders. `target/corebench-snes-stock/` contains the same-core stock state.
These files are generated locally and are not committed ROM fixtures.

An AddressSanitizer/UBSan build also replayed 10,200 frames of the USA v1.0
TAS input stream: 13,466 isolated emitter calls, zero failed calls, zero
AddressSanitizer errors, and final WRAM equal to stock. The off control
reported the same six upstream UBSan locations (unaligned fast memory
accesses, a DSP signed shift, and invalid candidate-header exponent).
No new UBSan location appeared with widescreen on. This is not a claim of
a UBSan-clean upstream core. The trial bounds the header-score comparison
to avoid its invalid shift; other upstream findings remain outside this port.
Evidence: `target/corebench-sanitize-recover.log` and
`target/corebench-sanitize-stock-recover.log`. The final hardened release
replay and reference validation are under
`target/corebench-snes-wide21-hardened/` and its adjacent log.

## Build and reproduce

Requires Make, Python 3, a C++17 compiler and the Rust toolchain. The pinned
source is vendored, so the normal build does not fetch Snes9x.
The build script supports macOS and Linux; macOS arm64 was tested here.

```sh
sh tools/snes9x-trial/build.sh
cargo build -p xtask --profile dist
python3 tools/snes9x-trial/unrest-smoke.py \
  /path/to/unrest/runs/mmx-clean-reset-20261023-r12 \
  --rom '/path/to/Mega Man X (USA) (Rev 1).sfc' \
  --xtask /path/to/cargo-target/dist/xtask \
  --frames 15000 --warmup 1200 --widescreen 16:9 \
  --capture-frames 1500,3000,6000,9000,12000,15000 \
  --out target/corebench-snes-wide16
python3 tools/snes9x-trial/verify_wide.py target/corebench-snes-wide16
```

Repeat with `--widescreen 21:9` and another output folder. Use
`--capture-frames 180,500,1000,1500,3000,6000,9000,12000,13905,15000`
for the longer picture set. `cargo metadata --no-deps --format-version 1`
reports `target_directory` when Cargo redirects builds to a shared cache.
The smoke script refuses save-state starts, verifies ROM SHA-256 and frame
continuity, and replays the recorded inputs without inference calls or
changes to the Unrest checkout.

For a movie or a controller script without an Unrest recording:

```sh
export MMX_ROM='/path/to/Mega Man X (U) (V1.0) [!].smc'
cargo run -p xtask --profile dist -- corebench \
  --widescreen 16:9 --frames 9000 --warmup 1200 \
  --movie movies/hetfield90v3-megamanx-100p.bk2 \
  --capture-frames 1500,3000,6000,9000 \
  --out target/corebench-movie-wide
```

`--inputs-bin PATH` accepts raw little-endian `u16 P1, u16 P2` pairs from
power-on. `--tap`, `--hold`, `--p1tap` and the existing script flags may be
overlaid. `--snes9x PATH` selects a different trial executable.
`--jgenesis-only` is retained for current-backend measurements.
`--overclock off|1.5|2` requires that mode: stock Snes9x's overclock options
are not equivalent to our timing profiles. The native launcher normally
uses 2x CPU; these comparisons deliberately use off on both cores. An
earlier jgenesis 16:9 + 2x run measured 4.724 ms mean / 5.227 ms p99.

The two cores run sequentially. Frame timing includes emulation, the
widescreen provider/display work, native RGB conversion and float audio;
jgenesis includes `Game::step` and `take_audio`. CSV formatting, snapshot
serialization and capture writes are outside the timing. There is no
window/GPU presentation, audio device, pacing, lighting, co-op or rollback
in this benchmark. The measurements are one-machine samples, not browser
or target-hardware guarantees.

## Port implementation

Upstream Snes9x is pinned to
[`1bcc369e89f08243e0a462882fb1f3e42e51de3a`](https://github.com/snes9xgit/snes9x/tree/1bcc369e89f08243e0a462882fb1f3e42e51de3a),
version 1.63. `build.sh` uses the pinned source in `vendor/snes9x` and
creates a separate reproducible `patched/` build tree. An existing
clean checkout at that revision can be supplied with `SNES9X_SOURCE`.
It leaves that checkout untouched. The binary reports `1bcc369+mmx-wide`.
`revision.txt` records the base commit and `patch-sha256.txt` fingerprints
the patch script and adapter sources used to create the build tree.
`SNES9X_TRIAL_OUT` selects a separate build folder, including for sanitizers.
No ROM is fetched or copied.

The patch adapter is in `tools/snes9x-trial/`:

- `patch_core.py`: checked source edits for the pinned core, adding an
  instruction-entry hook, OAM-write latch, end-of-frame provider and a
  render-batch callback. A source-pattern mismatch fails the build.
  It also replaces an undefined shift in upstream's candidate ROM-header
  size scoring with the equivalent bounded comparison for valid headers.
- `mmx_wide.cpp`: decode BG1/BG2 stage tiles, gate them by >=90% agreement
  with the visible VRAM map, black out off-stage/menu margins, shift HUD
  slots, retain streamed sprite residency, and run the ROM emitter at the
  addresses resolved by the existing Rust hook scanner.
- `mmx_wide_gfx.inc`: reuses Snes9x's own tile/sprite renderer for temporary
  center/left/right viewports. It retains per-batch palettes, per-line
  scroll, native color math/priority and the nearest edge's windows. Stage
  tile overrides are intercepted at tilemap reads, so VRAM is never changed.
  Extra objects are drawn behind real OAM without the hardware sprite/tile
  limits in the margins. Temporary OBJ/clip/line/render state is restored.
- `harness.cpp`: request the widened frame through a small exported API,
  retain captures and hook counters, and write a native serialized state
  after the run. The state dump permits same-core on/off isolation checks.

The isolated call deliberately admits only the known WRAM-only sprite
emitter, restores CPU/register/cached-status/clock/open-bus state, and
restores the first 8 KiB of WRAM around the entire display pass. It is not
the general nested, DMA-aware co-op API. Extra sprites and HUD masks go
live on the next OAM upload, matching the existing mod's buffering.

The original limitations are retained: hires/interlaced/pseudo-hires frames
use native output; margin BG mode 7 is not expanded; margin mosaic and
offset-per-tile use plain scroll. The standalone harness omits the full multiplayer host. The integrated
`mmx_host.cpp` adds P2/P3/P4 tile pages, palettes and general isolated calls;
see [mod compatibility](snes9x-mods.md). Wider viewport rendering is a straightforward first
port, not an optimized new rasterizer.

The adapter/harness/scripts carry the local MIT license. Patched upstream
files retain their Snes9x license. Snes9x's
[non-commercial terms](https://github.com/snes9xgit/snes9x/blob/1bcc369e89f08243e0a462882fb1f3e42e51de3a/LICENSE)
and component notices remain in force. The standalone trial is a separate executable. The native game now also
embeds the compiled Snes9x library, which retains these terms. Resolve combined-distribution terms before shipping
a replacement backend.

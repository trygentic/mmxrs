# Snes9x backend and mod compatibility

Snes9x is the only emulator core, on every platform. There is no backend
setting. The existing
Rust `Game` and mod implementations run over the backend interface in
`crates/mmx-core/src/backend`; the native adapter is in `crates/mmx-snes9x`.
`mmx-core` retains `forbid(unsafe_code)`.

| Feature | Snes9x integration |
|---|---|
| Widescreen scenery, HUD and off-screen objects | Native scanline rendering, stage-map overrides, edge windows, HUD translation and isolated sprite emission; 16:9 and 21:9 supported |
| Local co-op, 2–4 players | Existing Rust update/contact/display traps; nested isolated CPU calls with synchronous DMA; six independent shadow tile pages and three palettes, latched with OAM uploads |
| Playable Zero and boss characters | Existing ROM art extraction, per-player graphics, combat, saber/wave and ownership rules |
| Bone animation, sprite packs and static sprites | Existing Rust loaders and compositing; native OAM ownership/occlusion and frame interfaces |
| Local VS | Existing round, damage, arena loading and fighter rules over the same co-op hooks |
| Wide gameplay | Existing spawn/queue/despawn register traps; independent of display width |
| CPU overclock | Off, 1.5x and 2x CPU bus profiles; DMA stays at the hardware bus clock; included in net compatibility |
| Online rollback and lockstep | Native deterministic snapshots plus all existing mod-state tails; isolated emulator instances; backend/build identity included in handshake |
| Dynamic lighting and charge halos/sparks | Existing native `effects::apply` presentation pass; used by windowed and headless output |
| Controls, audio, scaling, fullscreen and overlays | Existing frontend code and settings |

The cartridge still contains one player. Co-op swaps each additional player
into the native object slot and runs the ROM routines, then restores the
original player. The Snes9x host supports the nested Rust trap dispatcher
and restores CPU timing after isolated calls, including calls that upload
VRAM through DMA. Additional player art is fetched from shadow tile pages
inside the PPU, with independent per-player palettes.

Lighting remains a CPU presentation pass. It reads player/shot state and
changes the displayed pixels without advancing simulation or changing
rollback state. Its cost is additional to the emulator-only benchmark in
[snes9x-trial.md](snes9x-trial.md).

## Saved states

Saves start with `SNX1`, followed by the Snes9x snapshot and the existing
co-op, tile-page, combat and VS tails. Saves and fixtures from builds that
still used the jgenesis core do not load.

Net compatibility includes the backend and exact native patch fingerprint,
plus the existing ROM/mod/art/timing identity. Mixed builds refuse to connect. Native instances load separate embedded library images so globals
are isolated even when both peers run inside one process. The library is
embedded in the binary, extracted with owner-only permissions and removed
when the instance is dropped; no separately installed Snes9x is required.

## Build

The pinned source is vendored at `vendor/snes9x`, with its upstream license
and provenance. Cargo builds it offline using Make, Python 3 and a C++17
compiler. Local hooks are applied into Cargo's output directory, never to
the vendored source. See `tools/snes9x-trial/patch_core.py` and
`tools/snes9x-trial/mmx_host.cpp` for the host/PPU bridge.

Snes9x retains its own license and component notices. It is not relicensed
as MIT by this integration; see [LEGAL.md](../LEGAL.md).

## Validation

Use absolute ROM paths: tests that load existing PAL snapshots require the
PAL ROM; cold-boot native tests also run with USA Rev 1. Set `MMX_X3_ROM` to
exercise X3 sprite/audio extraction.

Native-specific checks cover independent instances, isolated DMA with
unchanged PPU/master time, four-player save/replay with default overclock
and wide gameplay, and four-character widescreen pictures against jgenesis.
The broader suite covers independent P2/P3/P4 movement and art pages,
all VS arenas, nested traps, overclock, synthetic and real-ROM networking,
and rollback/lockstep over simulated loss and latency.

`xtask bench` accepts `--players 4`, character flags, `--wide`,
`--wide-gameplay` and `--overclock`, and prints the core identity.

## Local verification, 2026-10-25

These checks predate the removal of the jgenesis core on 2026-11-17.

macOS arm64, USA Rev 1 for native cold boots; PAL ROM for legacy fixtures:

- Native four-character 21:9 output matches jgenesis within three RGB levels
  at every pixel. The characters are separated on screen so each shadow
  page and palette is exercised. Four-player 2x/wide-gameplay save/replay
  reproduces the full snapshot and picture exactly.
- All 140 core unit tests passed with PAL/X3; the final synthetic suite
  passed 17 tests, including replacing the entire trap table. Frontend,
  launcher, protocol and verification tests passed. Workspace and WASM
  builds passed; the new adapter passes strict clippy.
- Native 2,400-frame four-player bot smoke: 21:9, wide gameplay, 2x CPU,
  Zero/Sigma/Vile, dynamic lighting and charge effects. Lit/unlit runs end
  with identical WRAM SHA-256. Captures: `target/snes9x-native-four-lit.png`
  and `target/snes9x-native-four-unlit.png`.
- Real-ROM moving-player rollback and lockstep at 100 ms RTT, 40 ms jitter
  and 5% loss: both peers match the plain replay on all 2,400 settled frames,
  with no desync. Reports: `target/snes9x-real-rollback-moving.json` and
  `target/snes9x-real-lockstep-moving.json`.
- The integrated bridge replays 15,000 clean-reset Unrest inputs;
  mode/X/Y/HP match on frames 2–15,000, ending with HP 16. Frame 1 has the
  native core's `$55` power-on mode bytes before the ROM clears them, while
  jgenesis starts them at zero. Report: `target/snes9x-bridge-unrest-report.json`.
- Independent P2/P3/P4 movement, art-page switching and all nine VS arenas
  pass on native. Existing wide-gameplay tests pass. One pre-existing
  `decoder_matches_vram_on_screen` assertion reports 53% at `octopus-start`
  BG1, identically when forced to jgenesis; the other seven widescreen tests
  pass. Full-workspace strict clippy also reports existing style warnings
  outside the new adapter/boundary. These checks are not claimed clean.
- The private full-roster bone-sheet pack is absent from this checkout;
  bone rendering/loader unit tests pass, but the native VS frontend's full
  external pack was not visually smoke-tested. The native arena/core tests
  do not require that pack.

Four-player quiet-Highway benchmark, 1,800 warmup + 1,200 timed frames,
X/Zero/Sigma/Vile, wide gameplay, 2x CPU, 48 kHz audio, release builds:

| Output | jgenesis mean / p99 ms | Snes9x mean / p99 ms | Mean speedup |
|---|---:|---:|---:|
| 16:9 | 5.566 / 5.794 | 1.005 / 1.091 | 5.54x |
| 21:9 | 5.969 / 6.198 | 1.038 / 1.147 | 5.75x |

These runs time `Game::step` plus drained audio, with no concurrent test or
build workload. They exclude frontend lighting, window presentation and
network save/replay overhead. Players are idle and there are no frames
with three or more enemies, so these are not combat stress measurements.
Logs: `target/snes9x-four-bench-{16,21}-{snes9x,jgenesis}.log`.

A second 21:9 run moves P1/P2 right and jumps every 90 frames after the
warmup, retaining four characters, wide gameplay and 2x CPU. It measures
**1.089 / 1.453 ms mean/p99** on Snes9x versus **5.858 / 6.461 ms** on
jgenesis, a **5.38x** mean speedup. All 1,200 per-frame enemy counts and
lag flags match (22 emulated lag frames each). This run also has no 3+
enemy frames. CSV/logs: `target/snes9x-four-active-{snes9x,jgenesis}.*`.
All six final timing rows are in `target/snes9x-four-benchmarks.json`.

For the complete CPU/GPU path with four live controllers and all presentation
effects enabled, see [the full-game benchmark](full-game-benchmark.md).

## Trailing local characters in widescreen

The Snes9x margin pass now draws P3/P4 as well as P2, including their X1/X3
boss art. Their normal OAM pass clips at the original 256px screen boundary;
the margin pass supplies the missing pieces using each player's body page
and palette. Player sprites reserve overlay capacity before enemy overflow
is discarded. The pass preserves simulation/save-state bytes and avoids
redrawing the pieces already present in the center viewport.

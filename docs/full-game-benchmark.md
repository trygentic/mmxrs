# Four live controllers: full native rendering benchmark

Corrected combat run, 2026-10-26, Apple M4 Max / Metal / release build.
This supersedes the original 2026-10-25 live run, whose controller adapter
under-exercised the follower characters' attacks. Emulator-only measurements
remain in [snes9x-mods.md](snes9x-mods.md).

Zero was requesting his locked saber, Sigma lacked fresh sword presses and
visible attack poses, and Vile spent cooldown on refused shots. The adapter
now preserves Zero's available buster, approaches enemies with Sigma and
sends released sword presses, and retries refused Vile fire until a native
projectile spawn acknowledges it. Sigma's ROM attack poses follow his real
saber timer. The ROM has a shared per-frame firing guard, so a delivered fire
press alone is not proof of a successful shot.

## Configuration

- Four independent live Unrest geometry/combat controllers, calling the
  actual `geoDecide`, `execute`, `combat` and combat-outcome functions from
  the user's Unrest checkout. Each has separate session, planner caches,
  movement/combat state and current per-player observations. The driver
  imports the policy into four isolated module instances without editing
  Unrest. Initial reaction delays are 0/12/24/36 frames to separate spawns.
- X, Zero, Sigma and Vile, using their ROM sprites. No external HD sheet
  pack, input movie, route replay, RAM pokes, health refill or survival assist.
- 21:9, 528×224 game frame, wide gameplay, 2x emulated CPU, dynamic lighting
  and charge effects enabled. Audio generation and conversion at 48 kHz.
- Every frame uses the window's shared RGBA copy, lighting/charge-effects
  pass and UI composition. The actual window scaler shader then uploads
  and renders on Metal to a 1920×1080 target. The benchmark waits for GPU
  completion; it does not just time asynchronous command submission.
- Includes live-controller observations, IPC, decisions and logging in the
  full-frame timing, with that cost also reported separately.
- Excludes OS compositor/vsync waits, audio-device playback waits, initial
  policy imports and video encoding. This measures unpaced frame workload,
  not a claim about an observed display refresh rate. GPU submission is
  serialized for a conservative complete-frame measurement.

## Results

Two runs per core, alternating Snes9x/jgenesis, 4,200 frames each, with
1,800 warmup and 2,400 timed frames. Recording and our tests/builds were
finished before timing. **Another project's compiler ran concurrently**,
so these are shared-machine measurements, not an isolated comparison or a
clean tail-latency limit. No timing outliers have been removed.

The comparison selects all-four-present-and-alive frames: 3,800 samples per
core. P1 dies at frame 3,202 and the party naturally restarts; death/loading/
beam-in frames remain in the raw reports. This is an early Highway workload,
not a complete game playthrough or a no-death Highway clear.

| Complete frame, including four live controllers | Mean | p99 | Max | Above 16.64 ms |
|---|---:|---:|---:|---:|
| Snes9x | 7.056 ms | 36.312 ms | 113.258 ms | 101 / 3,800 |
| jgenesis | 10.696 ms | 12.898 ms | 22.684 ms | 6 / 3,800 |

Snes9x has the lower mean, but its controller/IPC and GPU timing includes
large scheduling stalls during compiler contention. Do not interpret this
as evidence that the emulator caused those stalls, or claim the original
zero-over-budget result for this corrected workload.

| Mean phase, four active players | Snes9x | jgenesis |
|---|---:|---:|
| Four controllers, sensors, IPC and logging | 3.219 ms | 2.442 ms |
| Game simulation and audio | 1.570 ms | 6.320 ms |
| Lighting and charge effects | 0.471 ms | 0.436 ms |
| GPU upload/scaling/completion wait | 1.724 ms | 1.435 ms |

The live decisions and player positions/health match exactly across cores:
2,644 controller steps per run. Charge effects are exercised for both X and
Zero (1,367 / 1,508 measured frames per run); Sigma/Vile use different attacks.

## Evidence and clip

The benchmark and stage-clear recordings below predate the Vile art correction.
Their P4 used an incorrect enemy graphics/layout mapping. The runtime now
extracts the actual on-foot X1 Vile from layout `0xA8`, graphics `0x9B` and
palette `0x7A`. Player order stays X, Zero, Sigma, Vile. The later synthetic
walk/boost previews were rejected and are superseded: normal movement now
holds his ROM standing pose and dashing holds native pose 8. No external
sprite reference or character PNG is bundled or loaded automatically.
These art follow-ups are not new performance measurements.

Corrected evidence is in `target/full-game-benchmark/combat-fixed/` (ignored):

- `summary.json`: combined statistics, cross-core equality and combat events.
- `live-{snes9x,jgenesis}-{1,2}/report.json`, `frames.csv`: raw phases and players.
- Each run's `controllers/decisions.jsonl` and `delivered.jsonl` distinguish
  policy intent from delivered buttons, active sword timers, owned projectile
  slots and confirmed shadow-player projectile creation frames.
- `controllers.json` pins Unrest's source SHA and records `replay: false`.
- `highway/highway-four-player.mp4`: replacement 31.615-second Highway clip,
  frames 1,201–3,100, H.264 at 1584×672 with original 48 kHz stereo AAC audio.
  The captured run's 2,018 controller steps exactly match the measured native
  run's prefix. No replay, RAM initialization or health assist is used.

The captured run confirms 17 Zero projectile spawns (16 within the clip),
6 Sigma sword starts and 5 Vile shoulder-blast spawns. X owns live projectile
slots in 470 controller frames; Zero in 322 and Vile in 171. These are actual
native projectile/saber events, not counts of attempted fire-button presses.
Sigma's first swing is around 10.2 seconds into the clip; Vile's first blast
is around 1.7 seconds. The older `highway-live/` clip and root-level benchmark
summaries are retained as pre-fix evidence and are superseded here.

## Reproduce

Requires the pinned normal game build, Deno, the Unrest checkout, and a
Metal/Vulkan-capable GPU. FFmpeg is required only for recording. The normal
window also supports `MMX_LIVE_UNREST` and `MMX_LIVE_LOG` for live bots.

```sh
cargo build --release -p mmx-native
MMX_LIVE_UNREST=/path/to/unrest \
MMX_LIVE_LOG=target/full-game-benchmark/run/controllers \
MMX_FULL_BENCH=target/full-game-benchmark/run \
MMX_BENCH_WARMUP=1800 \
cargo run --release -p mmx-native -- \
  --rom '/path/to/Mega Man X (USA) (Rev 1).sfc' \
  --headless --frames 4200 --players 4 \
  --p3-character sigma --p4-character vile \
  --widescreen 21:9 --wide-gameplay --overclock 2 \
  --dynamic-lighting --charge-effects
```

Optional `MMX_BENCH_WIDTH`/`MMX_BENCH_HEIGHT` change the GPU target size.

To record, run separately with `MMX_FULL_BENCH` unset and
`MMX_CAPTURE=target/full-game-benchmark/combat-fixed/highway`,
`MMX_CAPTURE_FROM=1201`, `MMX_CAPTURE_THROUGH=3100`, `--frames 3100`.
The runner rejects simultaneous recording and benchmarking so encoder
contention cannot silently enter the measured results.

## Validation

The native unit suite passes 89 tests without unrelated ROM-route fixtures.
The ROM-backed character-combat test confirms enemy HP damage from Zero,
Sigma and Vile. Focused regressions cover locked Zero saber capability,
repeated real Sigma swings, Sigma ROM attack poses and refused Vile retries.
The new ROM-backed sensor test confirms that followers receive their own
position, health and ground flags and that collecting observations leaves
emulator WRAM unchanged. Existing script/movie traversal tests fail with
this USA Rev 1 fixture setup; the scripted four-bot gap assertion also
fails under forced jgenesis. Those scripts are not used for these live runs.

## Full-stage live party driver

The subsequent stage-clear driver adds rotating travelling roles: a leader,
two middle positions approximately 44/88 pixels behind, and a rear position
approximately 140 pixels behind. Roles rotate every 900 simulation frames
(about 15 seconds). A front player yields when the same-height rear is over
180 pixels behind. Jumps, nearby hazards and combat take priority over spacing.

All four isolated policies receive terrain updates even before their actors
spawn. The adapter uses the actual fixed widescreen width for targeting,
loads Unrest's declared Penguin climb geometry, enables its full engagement
responses with more conservative heavy-enemy spacing, and resets stale
movement state after native respawns or prolonged lack of exploration.
Terrain checks add nearby-wall ascents and late catches of deep safe walls.
The latter was checked against isolated real-ROM input branches; an early
jump and walking off failed where a late wall catch survived. Probe state
is not used to initialize the final recording.

Campaign control advances ordinary dialogue, selects Chill Penguin through
the native stage menu, and stops only after observing Shotgun Ice ownership
and a return to stage select. The runner uses controller inputs throughout;
it does not enable the demo survival helper. Ride Armor keeps its native
punch input, and the sword controller excludes harmless capsule actors.

For a full recording, use the command above with `--frames 65000`, unset
`MMX_FULL_BENCH`, and set `MMX_CAPTURE` and `MMX_LIVE_LOG` to a fresh output
folder. `MMX_CAPTURE_FROM=1083` skips the boot screens. Completion can end
before the maximum frame count. Verify the result with:

```sh
python3 tools/verify-live-party.py /path/to/output/controllers
```

The verifier requires a Highway menu transition, natural entry into level 8,
an observed living Penguin, his reward plus return to the menu, and actual
leading time for every character. `campaign.jsonl` records modes, lives and
reward ownership; per-frame decisions and delivered inputs remain alongside
it. `controllers.json` pins both the upstream policy and adapter source hashes.

### Verified full clear and recording

The final Snes9x run in `target/party-stage-clear-clean/` boots normally,
clears Highway, selects Penguin, defeats him and returns with Shotgun Ice.
Highway reaches its menu at frame 20,376; Penguin gameplay starts at 21,255;
the reward and return to stage select are verified at frame 38,286.
P1 loses no life. All four players are alive at the end of the fight
(X/Zero/Sigma/Vile HP 2/8/2/2). Median four-alive horizontal spread is 109 px;
every player physically leads and receives every assigned travelling rank.

Unrest's generic unprofiled-boss fallback had overridden its existing
Penguin slide/ice responses. The adapter restores those dedicated responses.
Terrain size is cached between map updates, preserving the checked input
prefix while avoiding repeated full-map enumeration for four policies.

Full-stage QA also exposed stale follower OAM after victory. Effect cleanup
now preserves pending sprite ranges until the native OAM-build boundary,
where the sprites are hidden before their shadow mapping is released.
Menus retain their own OAM. The exact previously corrupted frame was checked
before/after from an isolated diagnostic checkpoint, followed by a fresh live
recording from boot. Network revision is 10 for the changed simulation OAM.

The output includes `highway-and-chill-penguin.mp4` (10:19),
`highway-clear.mp4` (5:32), `chill-penguin-clear.mp4` (4:49), and
`penguin-fight-and-victory.mp4` (1:18). All retain original stereo game audio.
`verification.json`, `recording-manifest.json`, controller logs and copied
adapter sources accompany the clips. The final adapter source hash is
validated against the recording metadata.

Validation: 89 native unit tests, 13 co-op tests with the original PAL
fixture, and 3 party-policy tests pass. The new victory/menu regression also
passes with USA Rev 1. Two existing co-op tests load PAL checkpoints and fail
if supplied the USA Rev 1 ROM instead; they pass with their matching ROM.
Temporary input probes were moved out of the source tree into ignored
`target/` diagnostics. The delivered recording uses no snapshot initialization
or input replay and keeps widescreen, lighting and charge effects enabled.

### Four-player boss HUD follow-up

The player HUD now reserves the original boss-meter column: P3/P4 shift
36 native pixels inward while `$1F0E` names a boss. Both the game-frame HUD
and the post-effects HUD use this placement. Regression coverage checks that
player pixels leave the full boss column untouched at 256px, 528px and 4x
presentation sizes. A recorded Penguin checkpoint was checked visually.

The two shutters in Penguin's approach corridor are the real entrance and
exit, 256 world pixels apart. The same checkpoint with widescreen disabled
shows the shutters at opposite edges of the original 256px viewport. The
wide renderer reveals both in full; no stage geometry was changed.
Diagnostic frames and checkpoints are under `target/ui-probe/` (ignored).

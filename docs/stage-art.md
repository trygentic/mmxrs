# Private HD stage art

The native frontend loads `stage_pack.json` beside an enabled `--bone-sheets`
pack. The core replaces individual live BG1/BG2 characters at four presentation
pixels per game pixel. The ROM keeps its original maps, collision, camera,
priority, palette changes, destructible terrain and sprite objects.

An entry identifies a stage, native 8x8 character, palette and FNV1a64 hash of
the original 32-byte 4bpp pattern. A graphics DMA that changes the pattern does
not accidentally select the old texture. Unknown patterns retain native art and
appear in `Game::stage_art_report().missing_pattern_pixels`.

`mmx-native/src/stage_art.rs` validates every PNG file checksum and cropped RGBA
checksum, source pattern hash, and the exact original color-zero mask over every
HD pixel. It refuses incomplete manifests and installs only after the entire
pack passes validation. No art is compiled into the binary.

The compositor uses recorded per-line scroll and brightness, the native tile
map, and the PPU's visible OAM ownership. Native 2bpp BG3 text is preserved.
Pixels whose original background color does not match the native composition
remain untouched, protecting palette timing, windows and unusual effects.
Widescreen uses the original layout decoder for terrain beyond streamed VRAM.

Optional `background_bosses` entries handle a boss torso that the cartridge
draws as background tiles. The final form uses the verified enemy 65, layout
3E, main-states 16 and 18 controller. Only 144 exact BG2 character/palette/pattern keys
are suppressed; BG1 terrain, BG3 text and native OAM remain in front. The torso
uses a complete, frontal Blender idle at 60 FPS and four render pixels per
game pixel. Moving head and claw meshes are excluded and rendered through the
ordinary NPC path. The native palette reveal remains in the introductory
transition before the active final form.

The torso keeps its verified world origin when the head detaches and falls in
the native death sequence. The active native palette is recorded for the body,
so the final palette dimming also dims the independent painted render. The
native fixed-color addition is applied only where the completed PPU pixel
verifies that operation; foreground terrain, native objects and other color
math cases keep their original composition.

The frontend verifies the referenced complete Blender render manifest, every
frame PNG and pivot, native frame count, scale and FPS. Sparse probe renders
cannot be installed as background bosses. The generic
`tools/mhx_stage_pack_boss.py` attaches the complete private render and its
verified native stencil to an existing stage pack without installing it.

Optional `background_props` entries handle an actor that the cartridge converts
into persistent terrain. Bee Blader's settled wreck is selected by all 21 native
BG1 metatiles and their 75 nonempty live character/palette/pattern signatures.
Its position comes from the current stage layout; no remembered host event or
deleted enemy object is required. The compositor waits for actual completed-frame
tilemap pixels, clears only the exact wreck stamp to the underlying BG2, and
places the unchanged final Blender death frame at its original scale and pivot.
Other BG1 terrain and visible OAM stay in front. The native fixed-color subtraction
is admitted only when the original composed pixel verifies it.

`tools/mhx_stage_pack_bee_wreck.py` validates the native stamp data and the complete
source clip before attaching its final pose. The loader rejects resized frames,
altered pivots, sparse or probe source clips, and unregistered source patterns.
The private normal/16:10 verification retains the native collision and compares
all guest memory and clocks through the actor-to-terrain handoff.

## Rebuilding private assets

Keep all sources and outputs under ignored `mhx/stage_expansion/`. The generic
`tools/mhx_stage_snapshot.rs` runs the cartridge's normal loaders for stage IDs
00, 08 and 09–0C, saves complete map-table entries and eight VRAM/CGRAM phases,
and captures source game frames. Compile it in an ignored scratch crate with
`mmx-core` and `png = "0.18"` dependencies. Supply the ROM through `MMX_ROM`.

The environment reference banks are read from the existing private PSP ISO
extraction. `tools/mhx_stage_assets.py prepare` decodes indexed T4/T8 texture
banks and assembles registered native metatile guides. `generate` uses the
reserved ComfyUI worker, with the guide as img2img input and a separate PSP
environment texture bank as the reference. It uses the tmfpx and nrcpx LoRAs
at 0.6 each and records workflow graphs, prompts, seeds and receipts. Existing
queue jobs finish before submission. Matching successful jobs resume only when
source and output provenance still match.

```
python3 tools/mhx_stage_assets.py prepare
python3 tools/mhx_stage_assets.py generate --server http://127.0.0.1:18001
python3 tools/mhx_stage_assets.py pack
```

The example endpoint is an SSH bridge to the user's reserved remote ComfyUI
worker. Use the endpoint established for the current session. Do not submit
direct jobs while another pool daemon owns that worker.

Packing keeps each original source pixel's hue and mean shade, adds bounded
fine surface clusters from the generated painting, and smoothly anchors tile
seams. Broad generated objects cannot drift between tiles. Original alpha and
flipped-tile orientation remain exact. The result is a tiled texture replacement
that follows the native stage; it is not a full-screen background overlay.

`MMX_ROM` and `MMX_STAGE_PACK` with absolute paths enable the native integration
test `private_stage_pack_preserves_rom_simulation`. The private normal/16:10
verification harness compares WRAM, VRAM and OAM against native twins while
capturing actual `Game::frame()` outputs and coverage reports. These are game
frame captures, not an OBS recording.

`tools/mhx_stage_movie_fixture.rs` replays a supplied power-on `.bk2` input
recording without memory edits and compares an audited console against a native
twin every frame. It saves native OAM cutouts and exact state/VRAM/CGRAM/OAM
checkpoints. A loaded checkpoint can resume with `--start-frame`; `--dense`
records every frame around an attachment or ejection transition.

`tools/mhx_stage_emitter_probe.rs` records the actual common emitter entry and
return for an existing state with read-only Observe traps. It exposes exact
temporary object fields and OAM ownership and verifies unchanged guest twins.
The controlled final death fixture explicitly records its HP, weapon and player
placement probes, then lets the ROM's real shot collision and death routines
drive the final controller. Fixture controls never enter the pack or runtime.

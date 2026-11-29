# Private NPC and stage art

The optional `--bone-sheets DIR` pack can also provide `enemy_pack.json` and
`stage_pack.json`. The native frontend validates and installs them automatically.
NPC replacements use the cartridge's enemy, object, projectile, and effect pools;
they do not add enemies to the playable character roster.
The narrow `player_machine` pool observes the reserved stage-eight Ride Armor
chassis. Its occupied and empty forms preserve the separately emitted pilot.

All decoded ROM/ISO data, Blender scenes, texture paint, rendered frames, atlas
pages, backups, and receipts stay in ignored `mhx/` or `roms/` directories. The
generic pipeline tools and this documentation contain no game art.

## NPC selection

An `mmx-npc-pack` version 1 entry identifies an object by stage, pool, native ID,
and optional layout set and subtype. The field `graphics_sets` means the native
object's `+$16` **layout set**, not the compressed graphics directory ID. The
two values are recorded separately in native extraction metadata.

Motion rules match the native state bytes and/or `+$17 & $7F` frame number. They
select explicitly named clips in a `bae-sheet` file. An unknown action retains
its original sprite; it does not silently select another character's idle.
Clip frames retain native pixels, fixed object-origin pivots, declared source
facing, loop flags, and emulated-time FPS. Crop offsets update pivots together.
Optional motion `native_bounds` erase only the selected body region in native
object coordinates, preserving attached aura or rider pixels outside it.

The renderer observes the actual OAM emitter and its return boundaries to
record sprite ownership. It uses the completed PPU frame's matching OAM build,
preserves sprite and background priorities, and handles panorama ownership.
Native OAM, VRAM, palettes, collision, and object state remain untouched. For
shared tile names, exact slot ownership restores the replaced actor's pixels
while preserving other native sprites that use those tiles. Unsupported
background composition retains the original actor.
Display-only return hooks are excluded from the gameplay netplay identity.
An online session rebuild retains the optional art through shared references.

`MMX_NPC_AUDIT=/absolute/path/audit.json` enables native emitter/draw diagnostics
in the desktop binary; a headless run saves the audit at completion. The core
also exposes completed-frame native actor crops for identity and pivot review.

## Terrain and the final boss

Stage tiles are selected by stage, character number, palette row, and a hash of
the exact resident 4bpp pattern. They retain the original transparency mask,
tile flips, scroll, and tile-map geometry. Fine generated detail is registered
to each original surface. Animated palettes use live CGRAM. Text, sprites,
foreground geometry, and unsupported color-math/window combinations retain
their native composition.

Final Sigma's body is a separate background replacement. Its activation uses
the verified final controller state/layout and exact BG2 patterns. The body
render excludes separately animated head and claw meshes; NPC entries render
those parts at their actual cartridge origins. BG1 platforms and HUD/text
remain above the body. A review probe or incomplete manifest cannot be loaded
as a background boss.
An optional fixed `world_origin` keeps the background torso anchored during
death while the separately emitted head follows its native fall and whiteout.

## Reproduction and verification

`tools/mhx_enemy_inventory.py` and `tools/mhx_enemy_scene.py` build private
source inventories and isolated Blender libraries. `tools/mhx_pool_paint.py`
consumes registered atlas-paint jobs with one worker per ComfyUI machine. Its
receipts preserve source checksums, alpha, recipe, server, and output hashes;
atomic job claims permit additional pool workers without duplicate renders.

`tools/mhx_enemy_render.py` exports native motions in isolated Blender at the
planned FPS. `tools/mhx_enemy_pack.py` packs complete, checked renders without
resampling; private entries can select a separate `render_root` for an immutable
variant library. `tools/mhx_validate_expansion.py` independently checks raw and
cropped PNG hashes, visible source pixels, timing, clipping, and origin pivots.
`tools/mhx_stage_assets.py` creates registered stage tile pages,
and `tools/mhx_stage_pack_boss.py` adds complete background-boss renders.

`tools/mhx_runtime_audit.py` builds an isolated verifier in `mhx/`. It loads the
real ROM, compares original and HD emulator memory and master clocks each
frame, and saves actual game images and original actor crops. Optional recorded
position/input fixtures help inspect difficult scripted encounters. These are
verification fixtures, not changes to installed game physics.

`tools/mhx_expansion_install.py stage` copies the existing character pack intact
and adds the two expansions. `install` requires an actual-ROM readiness receipt
for that exact staged tree, rejects changed live work, and preserves a verified
rollback directory. The existing character files and launcher preferences are
preserved. Private delivery receipts contain coverage counts, editable scene
paths, installed checksums, and representative gameplay captures.

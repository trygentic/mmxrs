# Private Blender character sprite replacements

The optional generated-character pack now supports high-resolution Blender
frames alongside the earlier 2D bone sheets. Derived art remains under ignored
`mhx/` and `roms/` directories; source geometry, textures, rendered pages and
ROMs are not part of the repository.

## Export pipeline

`tools/mhx_runtime_motion.py` maps the game's poses to extracted PSP clips,
anatomical retargeting, and explicitly authored transitions. Sigma's missing
locomotion uses X's movement skeleton. Vile uses his verified native run and
shoulder-cannon clips. Root movement stays in place; game physics supplies
travel. Grounded poses use a common foot plane, and airborne poses use one
fixed per-character standing reference. Zero's original hair rig has secondary
motion that hangs behind him at rest and trails behind him while moving.

`tools/mhx_render_runtime_sprites.py` renders an isolated copy of the approved
scene at 60 FPS. Tight camera windows retain its orthographic world pixel grid,
four native sprite pixels per game pixel, Closest texture sampling, stepped
lighting, and refined shadow-map sampling. The approved scene and original
PSP action curves are never saved or changed.

`tools/mhx_finish_runtime_sprites.py` adds the selected colored silhouette
outline and crops each frame. The pivot remains the fixed world foot origin
relative to that crop, including airborne offsets. It checks clipping, binary
alpha, and unchanged visible source pixels.

`tools/mhx_pack_runtime_sprites.py` stages lossless `bae-sheet` pages, verifies
every crop and pivot, and replaces only the four target directories after the
render/runtime gates pass. Pages stay within 4096×4096. The existing non-target
characters, source parts and editor rigs remain preserved; all prior 2D assets
were copied into a separately verified private backup before replacement.

## Runtime

The sheet fields `render_scale: 4`, `source_facing: "right"`, and per-clip
`looped` keep the original game size, correct facing, 60 FPS playback and held
endpoints for one-shot clips. The frontend presents the completed PPU frame at
the corresponding scale with nearest sampling and composites the native sprite
pixels directly. ROM physics and input timing remain unchanged. The generated
sprite checkbox and pack folder in the launcher select this pack.

See [bone-sheets.md](bone-sheets.md) for the decoder contract and exact selected
states. The four characters cover idle, locomotion, airborne, ladder, wall,
firing during movement, damage/death, landing and scripted transitions. The
export receipts distinguish native clips, retargets, and authored poses.

## Reproduce

Run from the repository root with Blender available:

```sh
/Applications/Blender.app/Contents/MacOS/Blender -b mhx/MHX_X1_chunky_pixel_detail4x_trial.blend -t 4 --python tools/mhx_render_runtime_sprites.py -- --output mhx/runtime_sprites/raw --fps 60
python3 tools/mhx_finish_runtime_sprites.py --input mhx/runtime_sprites/raw --output mhx/runtime_sprites/render
python3 tools/mhx_pack_runtime_sprites.py stage --render-root mhx/runtime_sprites/render --out mhx/runtime_sprites/staged_pack
python3 tools/mhx_pack_runtime_sprites.py validate --render-root mhx/runtime_sprites/render --out mhx/runtime_sprites/staged_pack
```

Installation uses the separately verified backup and a readiness receipt from
the render/runtime checks. Private receipts contain file hashes, frame counts,
source motion provenance, backup paths and the completed installation result.

# Private enemy and boss sprite packs

`--bone-sheets DIR` also loads `DIR/enemy_pack.json` when present. The NPC
pack is independent of the playable character roster. Enemies retain their
cartridge AI, collision, health, projectiles and boss sequences.

A pack declares `format: "mmx-npc-pack"`, `version: 1`, `complete: true`
and an `entries` array. Each entry contains:

```json
{
  "id": "bee_blader",
  "stages": [0],
  "pool": "enemy",
  "object_ids": [34],
  "graphics_sets": [47],
  "subtypes": [],
  "native_facing": "left",
  "origin_offset": [0, 0],
  "sheet": "npc/bee_blader/bee_blader.sheet.json",
  "motions": [
    {"states": [2, 4, null], "frames": [0, 1, 2], "clip": "fly"}
  ]
}
```

Sheets use the existing `bae-sheet` decoder, with explicit `source_facing`
and source-pixel pivots. `graphics_sets` is the object's **layout** byte
`+$16`, rather than its compressed graphics directory ID. `native_facing`
is the direction of the unmirrored cartridge layout (`+$11` bit 6 clear).
`origin_offset` is measured in game pixels from the exact native emitter
origin: `(+05 - camera X, +08 + signed(+19) - camera Y)`. A crop pivot may
lie outside the crop, including airborne frames.

Pool names are `enemy`, `projectile`, `object`, and `effect`. Stage IDs are
0 (Central Highway), 8 (Chill Penguin), and 9–12 (Sigma stages). Bindings
must identify native object IDs; a player character name does not select an
NPC. Optional `subtypes` matches `+$0B`; final Sigma's right hand uses 0 and
left hand uses 128, allowing their distinct PSP meshes to retain chirality.
Two entries may share a native identity when their state/pose selectors are
disjoint. Overlapping selectable domains are rejected.

The reserved `player_machine` pool is limited to Penguin's occupied Ride
Armor object `$0E18`, layout `$4A`. Initial boarding `$40` and occupied `$48`
require P1 action `$2C`; empty IDs `$00` and `$08` stay eligible before boarding
and after the pilot leaves.
Only the chassis emitter's OAM slots are replaced. The separate native pilot
remains visible, and ordinary on-foot hero sheets pause while mounted. This
does not add a playable character or change controls.

Motion mappings match native state bytes `+$01`, `+$02`, `+$03` and pose
`+$17 & $7F`. Null states and an empty frames list are wildcards. Put narrow
mappings before wider ones. Without a matching mapping, the runtime looks
for the exact clip `frame_XX`, with the raw pose expressed in hexadecimal.
An unverified or absent pose remains native. A reference `idle` animation
is required by the sheet decoder but is never an implicit NPC fallback.
Each motion may override the entry's `origin_offset` in game pixels. This
preserves one exported face/core pivot when native effect states use distinct
anchors: final Sigma effect43 frame00 uses Y39 while frame08 uses Y62, so
frame08's offset subtracts23 to remain in the same forehead panel.

An optional motion `native_bounds: [left, top, right, bottom]` limits native
erasure to a rectangle relative to the original emitter's game-pixel origin.
Right and bottom are exclusive. This replaces a final Sigma claw while
preserving the native energy stars above and below it in the same OAM emitter.
Partly intersecting pieces use pixel ownership restoration rather than hiding
the whole tile. Margin pieces use the same bound.

The actual final Sigma head (enemy `$65`, layout `$3E`, frame `$05`) follows
the cartridge's falling origin through death state `$12` (decimal 18).
That verified script's fixed-color addition is applied during its whiteout.

The renderer observes the native per-object OAM emitter and its actual
return addresses. It matches the completed OAM build against the PPU's live
OAM before selecting positions and clips. Host rendering masks native tile
names without changing WRAM, VRAM, CGRAM, OAM or save-state contents. Shared
tile names remain in the PPU. The compositor erases only pixels whose exact
native color and frontmost OAM slot prove they belong to the target, restoring
the native/HD background and any other sprite underneath. Other objects using
the same tile remain visible. Unsupported composition keeps native art.
PPU coverage preserves foreground background layers,
windows, OBJ priority and native OAM ordering. High-resolution pixels retain
their source density and the ordinary game size.

Panorama ownership comes from the native margin pass, including the correct
16-object, 48-byte helper pool. Supported background pixels use the same
native map and priority resolver as stage art. Only accepted target pieces
are removed from the margin list; edge OAM pixels are restored only when
their exact native color proves ownership. Unsupported composition keeps
native panorama art. The completed PPU frame and stage/hero/NPC sheets share
one nearest-neighbour output scale. Private art survives a netplay power-on
rebuild without duplicating its image buffers.

## Auditing actual gameplay

Set `MMX_NPC_AUDIT` to a private JSON output path for a headless run:

```sh
MMX_NPC_AUDIT=mhx/enemy_expansion/runtime-audit.json \
  target/release/mmxrs --rom roms/mega-man-x.smc --headless \
  --movie movies/run.bk2 --frames 4000 --bone-sheets roms/derived/bone_sheets \
  --dump-at 3000=mhx/enemy_expansion/gameplay.png
```

The audit records real native selections, not predicted animation labels.
`Game::npc_live_objects` exposes the objects in the completed PPU frame;
`Game::npc_native_frame` reconstructs their original sprite crops and exact
pivots from that frame's OAM/VRAM/CGRAM. Historical `npc_observations` are
for inventory, while `npc_draw_info` reports selected clips, shared-tile
restoration and unsupported shared-tile rejection. The audit counts restored
native pixels. `clear_npc_pack` restores the original host mask immediately.

ROMs, PSP sources, texture views, Blender scenes, rendered pages, native
reference captures and private installation receipts stay in ignored asset
directories. Generic runtime and exporter code may be shared.

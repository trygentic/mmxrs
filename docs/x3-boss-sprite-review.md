# X3 Vile and Sigma sprite review

Inspected the local original Mega Man X3 (USA) ROM on 2026-10-26. This is
the original extraction/review; runtime support was added afterward (below). All pixels are decoded from
the supplied ROM; no external sprite image is used or included in source.
Generated images remain under ignored `target/x3-boss-poses/`.

## Findings

- **Vile MK-II:** on-foot set `$77` has 16 layouts and 13 native animation
  programs. Poses 0–3 are upright standing/transition variants; 4–10 are
  leaning air/boost poses with leg changes. The remaining layouts include
  collapse/reaction poses and a jet effect. There is no conventional upright
  walking cycle in this set. X3 provides more native leg variations to inspect
  for boosting, but still angles his helmet downward; it does not resolve the
  requested forward-looking walk. Do not cycle arbitrary poses as a walk.
- **Sigma:** humanoid set `$B1` has 45 layouts and 19 native animation
  programs. The first 20 are body/attack variants; the remainder are fire and
  shield graphics. His native sequences cover held movement/air stances,
  directional cannon bursts and shield attacks. They do not provide an
  alternating grounded walk or a dedicated dash cycle. This version also
  carries an arm cannon and shield rather than X1's saber, so changing art
  alone would not match the current melee character.

These are conclusions from the decoded layouts and native animation programs,
not an in-game X3 playtest. Native animation programs may end in long held
poses that gameplay code interrupts; the diagnostic GIFs play one pass and
preserve those holds rather than inventing continuous locomotion loops.
The review itself did not change the runtime.

## Extraction and provenance

Run with a Python environment containing Pillow:

```sh
python3 tools/x3_boss_poses.py --rom 'roms/Mega Man X3 (USA).sfc'
```

The tool validates CRC32 `FA0FE671`, accepts a 512-byte copier header, and
writes all pose PNGs, contact sheets, selected native-timing previews and
`manifest.json`. The manifest records the ROM hash, layout/graphics/palette
identities, streamed tile addresses, animation commands, frame durations and
loop targets. It contains no ROM bytes.

- Vile: compressed graphics `$74`, palette-table byte offset `$120`, plus
  per-pose raw graphics from the DMA lists at `$85:F1D7`. Native code at
  `$85:A4C2` assigns that list. The streamed `$7000` tile bank is normalized
  to tile zero for standalone rendering; static body pieces use tiles `$80+`.
  Reading only the compressed graphics leaves the boost/collapse poses
  incomplete. The extractor resolves both sources before rendering.
- Sigma: compressed graphics `$CE`, palette-table byte offset `$1DC`.
- Layout directory: `$8D:8000`; animation directory: `$3F:8000`, selected by
  the native routine at `$84:B967`. Vile's animation directory is `$3F:BEE2`;
  Sigma's is `$3F:C88D`.

Table locations were cross-checked against the
[MegaED X source](https://github.com/rbrummett/megaedx_v1.3/blob/43626341dae4eedd0a90fcb82a9e3d1138c32c39/MegaEdX-master-v1.2/MegaED%20X/MMXCore.cpp)
and then checked against the local ROM. No third-party artwork was downloaded
for this review. The extractor checks layout counts, decoded graphics sizes,
tile bounds and all native animation pose references.

## Runtime integration

Supplying `--x3-rom` now selects the X3 sets for Vile and Sigma as well as
Zero. Omitting it retains the X1 sets, with no separate character-art toggle.
The selected source is printed at startup. All extraction happens in memory
from the supplied ROM, not from the diagnostic PNGs.

| Art | Moving | Jump / fall | Dash | Attack / reaction |
|---|---|---|---|---|
| X1 Vile | Standing 0 | 5 / 6 | 8 | Cannon 1; hurt 20–22 |
| X3 Vile | Standing 0 | 4 / 7 | Boost stance 8 | Standing cannon; hurt 11–13 |
| X1 Sigma | Existing 12–14 lunge adaptation | 17 / 18 | Existing movement mapping | Saber 15,16,19,20,4 |
| X3 Sigma | Held stance 1 | 2 / 6 | Held stance 1 | Native 13–16 on the existing melee window; hurt 19 |

This supports each ROM's movement *poses*, not a claim that either X3 boss
has a conventional walking animation. Combat mechanics remain the same.
The X3 cannon/shield presentation does not add a new ranged Sigma weapon.

X3 layouts are composited in native OAM order and losslessly re-tiled into
48-tile shadow pages. This preserves all body pixels despite the original
layouts' use of more than eight large hardware sprites. Four-player Sigma
and Vile each reserve 20 art entries. Tests compare every packed X3 pose to
the original ROM pixels (with grounded stances aligned to standing soles),
check the four-player limits, and exercise both X1/X3 frontend selection in
real four-player gameplay. Network revision is 14 for the changed OAM writes.

# Legal posture

- mmxrs's own code is licensed MIT (see LICENSE).
- `vendor/snes9x` contains Snes9x core and build sources at the revision
  recorded in `UPSTREAM_REVISION`, under the Snes9x license and its component
  notices (see `vendor/snes9x/LICENSE` and `PROVENANCE.md`). The game embeds
  the compiled core; this does not relicense Snes9x as MIT. The Snes9x license
  permits free, non-commercial use and distribution, so binaries that include
  it must be distributed free of charge, with its license text, and not used
  commercially.
- No Capcom-owned bytes are in this repository: no ROM, no graphics, no music,
  no text, no test fixtures derived from them. Bring your own Mega Man X (USA)
  cartridge dump and point `MMX_ROM` at it. Tools refuse to copy it into the tree.
- `vendor/matchbox_socket` is MIT OR Apache-2.0. `crates/mmx-net` and
  `tools/mmx-signal` are copied from z2rs (MIT).
- snesrecomp and MegaManXSNESRecomp are PolyForm Noncommercial; nothing from
  them is copied. The MMX1-Disassembly repo has no licence; we use it only to
  read addresses, never to copy text.

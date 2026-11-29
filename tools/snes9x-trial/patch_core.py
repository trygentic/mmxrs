#!/usr/bin/env python3
"""Create a reproducible patched build tree; never edit the upstream checkout."""
import hashlib
from pathlib import Path
import shutil
import sys

source, dest = map(Path, sys.argv[1:])
here = Path(__file__).resolve().parent
files = [Path(__file__)] + [here / name for name in ("mmx_wide.h", "mmx_wide.cpp", "mmx_wide_gfx.inc", "mmx_host.h", "mmx_host.cpp")]
fingerprint = hashlib.sha256(b"".join(p.read_bytes() for p in files)).hexdigest()
stamp = dest / ".mmx-patch-sha256"
if stamp.exists() and stamp.read_text() == fingerprint:
    raise SystemExit(0)
if dest.exists():
    shutil.rmtree(dest)
shutil.copytree(source, dest, ignore=shutil.ignore_patterns(".git", "*.o", "*.so", "*.dylib", "*.dll"))


def edit(name, old, new, count=1):
    path = dest / name
    text = path.read_text()
    if text.count(old) != count:
        raise RuntimeError(f"{name}: expected {count} occurrences of {old!r}, got {text.count(old)}")
    path.write_text(text.replace(old, new))


for name in ("gfx.cpp", "cpuexec.cpp", "ppu.h", "libretro/libretro.cpp", "tileimpl.h", "tileimpl-n1x1.cpp", "apu/apu.cpp"):
    path = dest / name
    path.write_text('#include "mmx_wide.h"\n#include "mmx_host.h"\n' + path.read_text())
edit("dma.cpp", '#define ADD_CYCLES(n)', '#undef SLOW_ONE_CYCLE\n#define SLOW_ONE_CYCLE 8 // DMA runs at the hardware bus clock, independent of CPU overclock\n#define ADD_CYCLES(n)')
edit("libretro/Makefile", 'GIT_VERSION := " $(shell git rev-parse --short HEAD || echo unknown)"', 'GIT_VERSION := " 1bcc369+mmx-wide"')
# Header scoring probes arbitrary bytes at candidate offsets. For valid
# exponents the old shift comparison is exactly >12; invalid exponents must
# not trigger C++ undefined behavior before the real header is selected.
edit("memmap.cpp", "if ((1 << (buf[0xd7] - 7)) > 48)", "if (buf[0xd7] > 12) // MMX trial: bound the candidate header exponent")
edit("cpuexec.cpp", "\t\t\tuint8\t\t\t\tOp;", "\t\t\tif(MmxHostActive && MmxHostStop())break;\n\t\t\tif (MmxWideMargin && Registers.PBPC == MmxWideDisplayPc) MmxWideDisplay();\n\t\t\tuint8\t\t\t\tOp;")
edit("cpuexec.cpp", "CPU.Cycles -= Timings.H_Max;", "if(!MmxHostIsolated)MmxHostMaster+=Timings.H_Max;\n\t\t\tCPU.Cycles -= Timings.H_Max;")
edit("ppu.h", "static inline void REGISTER_2104 (uint8 Byte)\n{", "static inline void REGISTER_2104 (uint8 Byte)\n{\n\tif (MmxWideMargin || MmxHostActive) MmxWideOamWrite();")
edit("libretro/libretro.cpp", "    S9xMainLoop();", "    S9xMainLoop();\n    if (MmxWideMargin) MmxWideFrameEnd();")
# Upstream probes BS-X headers past the end of ROMs under 64 KiB (the tests' 32 KiB image).
edit("libretro/libretro.cpp",
     "if ((is_bsx((uint8 *) game->data + 0x7fc0)==1) | (is_bsx((uint8 *) game->data + 0xffc0)==1)) {",
     "if ((game->size >= 0x8000 && is_bsx((uint8 *) game->data + 0x7fc0)==1) | (game->size >= 0x10000 && is_bsx((uint8 *) game->data + 0xffc0)==1)) {")
edit("gfx.cpp", "\tGFX.StartY = IPPU.PreviousLine;", "\tMmxHostBeginBatch();\n\tGFX.StartY = IPPU.PreviousLine;")
edit("gfx.cpp", "\tIPPU.PreviousLine = IPPU.CurrentLine;\n}", "\tif (MmxWideMargin) MmxWideRenderBatch();\n\tMmxHostEndBatch();\n\tIPPU.PreviousLine = IPPU.CurrentLine;\n}")
edit("gfx.cpp", "\t\tDrawOBJS(D + 4);", "\t\tDrawOBJS(D + 4);\n\t\tif (MmxWidePanel && !MmxWideSprites.empty()) MmxWideDrawExtra(D + 4);\n\t\tMmxHostSelectSprite(-1);")
edit("gfx.cpp", "\t\t\ttiles += GFX.OBJVisibleTiles[S];", "\t\t\tMmxHostSelectSprite(S);\n\t\t\ttiles += GFX.OBJVisibleTiles[S];")
edit("tileimpl.h", "\t\t\tTileAddr = BG.TileAddress", "\t\t\tif(MmxHostSpritePage>=0){pCache=MmxHostTile(Tile);return;}\n\t\t\tTileAddr = BG.TileAddress")
edit("tileimpl.h", "\t\t\treturn ((Tile & H_FLIP)", "\t\t\tif(MmxHostSpritePage>=0)return false;\n\t\t\treturn ((Tile & H_FLIP)")
edit("tileimpl.h", "\t\t\tGFX.ScreenColors = GFX.ClipColors ? BlackColourMap : GFX.RealScreenColors;", "\t\t\tif(MmxHostSpritePalette>=0)GFX.RealScreenColors=MmxHostPalette();\n\t\t\tGFX.ScreenColors = GFX.ClipColors ? BlackColourMap : GFX.RealScreenColors;", 4)
edit("tileimpl-n1x1.cpp", "\t\t\tGFX.S[Offset + N] =", "\t\t\tMmxHostRecordPixel(Offset+N);\n\t\t\tGFX.S[Offset + N] =")
edit("apu/apu.cpp", "    S9xAPUExecute();\n    return ((uint8)SNES::smp.port_read", "    if(!MmxHostIsolated)S9xAPUExecute();\n    return ((uint8)SNES::smp.port_read")
edit("apu/apu.cpp", "    S9xAPUExecute();\n    SNES::cpu.port_write", "    if(!MmxHostIsolated)S9xAPUExecute();\n    SNES::cpu.port_write")
with (dest / "apu/apu.cpp").open("a") as stream:
    stream.write('''\nextern "C" uint64_t MmxHostApu(unsigned op,unsigned value){
if(op==0)return uintptr_t(SNES::smp.apuram);
if(op==1)return SNES::dsp.spc_dsp.read(value&127);
if(op==2){Settings.SoundPlaybackRate=value;UpdatePlaybackRate();return 1;}
return 0;
}\n''')
memmap=dest/"memmap.cpp"
import re
memmap.write_text(re.sub(r'(?<![A-Za-z_])printf\(', 'fprintf(stderr, ', memmap.read_text()))
edit("gfx.cpp", "if (offset) \\", "if (offset && !MmxWidePanel) \\")
edit("gfx.cpp", "int sprite_limit = (Settings.MaxSpriteTilesPerLine == 128) ? 128 : 32;", "int sprite_limit = MmxWidePanel ? 128 : ((Settings.MaxSpriteTilesPerLine == 128) ? 128 : 32);", 2)
edit("gfx.cpp", "GFX.OBJLines[i].Tiles = Settings.MaxSpriteTilesPerLine;", "GFX.OBJLines[i].Tiles = MmxWidePanel ? 1024 : Settings.MaxSpriteTilesPerLine;")
edit("gfx.cpp", "GFX.OBJLines[Y].Tiles = Settings.MaxSpriteTilesPerLine;", "GFX.OBJLines[Y].Tiles = MmxWidePanel ? 1024 : Settings.MaxSpriteTilesPerLine;")
# Avoid upstream's OBJ[128] lookahead when the 128-object display path is full.
edit("gfx.cpp", "for (int S = GFX.OBJLines[Y].OBJ[I].Sprite; S >= 0 && I < sprite_limit; S = GFX.OBJLines[Y].OBJ[++I].Sprite)", "for (int S; I < sprite_limit && (S = GFX.OBJLines[Y].OBJ[I].Sprite) >= 0; ++I)")
gfx = dest / "gfx.cpp"
text = gfx.read_text()
begin = text.index("static void DrawBackground (int bg, uint8 Zh, uint8 Zl)\n{")
end = text.index("static void DrawBackgroundMosaic (", begin)
part = text[begin:end]
assert part.count("Tile = READ_WORD(t);") == 3
part = part.replace("Tile = READ_WORD(t);", "Tile = MmxWideTile(bg, t, int(HOffset) + (int32(Offset) - int32(Y * GFX.PPL)) / PixWidth, VOffset + Y2);")
gfx.write_text(text[:begin] + part + text[end:] + '\n#include <memory>\n#include "mmx_wide_gfx.inc"\n')
for file in files[1:]:
    shutil.copy2(file, dest / file.name)
with (dest / "libretro/Makefile.common").open("a") as stream:
    stream.write("\nSOURCES_CXX += $(CORE_DIR)/mmx_wide.cpp $(CORE_DIR)/mmx_host.cpp\n")
stamp.write_text(fingerprint)

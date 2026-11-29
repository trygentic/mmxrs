// SPDX-License-Identifier: MIT
// Included in gfx.cpp so the display adapter can reuse private tile renderers.
// Each side is a temporary 256-pixel viewport; only its required strip is kept.
#include <algorithm>
#include <array>
#include <cstring>

namespace {
struct MmxObjSnapshot {
    SOBJ objects[128];
    decltype(GFX.OBJLines) lines;
    decltype(GFX.OBJWidths) widths;
    decltype(GFX.OBJVisibleTiles) visible;
    bool8 changed;
    MmxObjSnapshot() : changed(IPPU.OBJChanged) {
        std::memcpy(objects, PPU.OBJ, sizeof(objects));
        std::memcpy(lines, GFX.OBJLines, sizeof(lines));
        std::memcpy(widths, GFX.OBJWidths, sizeof(widths));
        std::memcpy(visible, GFX.OBJVisibleTiles, sizeof(visible));
    }
    void restore() const {
        std::memcpy(PPU.OBJ, objects, sizeof(objects));
        std::memcpy(GFX.OBJLines, lines, sizeof(lines));
        std::memcpy(GFX.OBJWidths, widths, sizeof(widths));
        std::memcpy(GFX.OBJVisibleTiles, visible, sizeof(visible));
        IPPU.OBJChanged = changed;
    }
};

static std::vector<uint16> mmx_screen, mmx_sub;
static std::vector<uint8> mmx_depth, mmx_sub_depth;
static std::unique_ptr<MmxObjSnapshot> mmx_host_objects;

static int mmx_position(int x) { return x < -64 || x >= 256 ? -1024 : x; }

static void mmx_edge_windows(int edge) {
    for (int screen = 0; screen < 2; ++screen) {
        for (int layer = 0; layer < 6; ++layer) {
            auto &clip = IPPU.Clip[screen][layer];
            unsigned mode = 0;
            for (unsigned i = 0; i < clip.Count; ++i)
                if (clip.Left[i] <= edge && clip.Right[i] > edge) mode = clip.DrawMode[i];
            clip.Count = mode ? 1 : 0;
            clip.Left[0] = 0; clip.Right[0] = 256; clip.DrawMode[0] = mode;
        }
    }
}

static void mmx_render_native() {
    // Main/sub depth and math flags follow Snes9x's own normal rendering path.
    if ((Memory.FillRAM[0x2130] & 0x30) != 0x30 && (Memory.FillRAM[0x2130] & 2)
        && (Memory.FillRAM[0x2131] & 0x3f) && (Memory.FillRAM[0x212d] & 0x1f))
        RenderScreen(TRUE);
    RenderScreen(FALSE);
}
}

void MmxHostBeginBatch() {
    if(!MmxHostActive)return;
    MmxHostClearCoverage();
    mmx_host_objects.reset(new MmxObjSnapshot());
    for(unsigned i=0;i<128;++i){PPU.OBJ[i].HPos+=MmxHostOffset(i,0);PPU.OBJ[i].VPos=uint8_t(PPU.OBJ[i].VPos+MmxHostOffset(i,1));}
    SetupOBJ();
}
void MmxHostEndBatch(){MmxHostCaptureLines();if(mmx_host_objects){mmx_host_objects->restore();mmx_host_objects.reset();}}

void MmxWideDrawExtra(int depth) {
    const MmxObjSnapshot saved;
    std::memset(PPU.OBJ, 0, sizeof(PPU.OBJ));
    for (auto &o : PPU.OBJ) o.HPos = -1024;
    unsigned slot = 0;
    MmxHostDrawingExtras=true;
    for (const auto &sprite : MmxWideSprites) {
        if (slot == 128) break;
        MmxHostExtra(slot,sprite.page,sprite.extra_palette);
        auto &obj = PPU.OBJ[slot++];
        obj.HPos = mmx_position(sprite.x - MmxWidePanelShift);
        obj.VPos = sprite.y;
        obj.Name = sprite.tile | ((sprite.attr & 1) << 8);
        obj.Palette = (sprite.attr >> 1) & 7;
        obj.Priority = (sprite.attr >> 4) & 3;
        obj.HFlip = (sprite.attr >> 6) & 1;
        obj.VFlip = sprite.attr >> 7;
        obj.Size = sprite.large;
    }
    SetupOBJ();
    // Real OAM was drawn first. Its depth rejects these additional pixels,
    // independently of the extras' BG priority, as the original mod requires.
    DrawOBJS(depth);
    MmxHostDrawingExtras=false;
    saved.restore();
}

void MmxWideRenderBatch() {
    if (IPPU.DoubleWidthPixels || IPPU.DoubleHeightPixels || IPPU.Interlace
        || IPPU.PseudoHires || GFX.EndY >= 239 || GFX.StartY > GFX.EndY) return;
    const unsigned wide = 256 + 2 * MmxWideMargin;
    const unsigned first = GFX.StartY, last = GFX.EndY;
    if (PPU.ForcedBlanking) {
        for (unsigned y = first; y <= last; ++y)
            std::fill_n(MmxWidePixels.data() + y * wide, wide, uint16(0));
        return;
    }
    const MmxObjSnapshot objects;
    MmxHostRenderingTemporary=true;
    const auto saved_bg = BG;
    decltype(IPPU.Clip) clips;
    std::memcpy(clips, IPPU.Clip, sizeof(clips));
    decltype(LineData) line_data;
    std::memcpy(line_data, LineData, sizeof(line_data));
    auto *screen = GFX.Screen, *sub = GFX.SubScreen, *s = GFX.S;
    auto *z = GFX.ZBuffer, *sz = GFX.SubZBuffer, *db = GFX.DB;
    auto *clip = GFX.Clip;
    auto *colors = GFX.ScreenColors, *real_colors = GFX.RealScreenColors;
    const uint8 saved_forced = Settings.BG_Forced;
    const auto saved_mosaic0 = PPU.BGMosaic[0], saved_mosaic1 = PPU.BGMosaic[1];
    const auto saved_mosaic2 = PPU.BGMosaic[2], saved_mosaic3 = PPU.BGMosaic[3];
    mmx_screen.resize(GFX.ScreenSize); mmx_sub.resize(GFX.ScreenSize);
    mmx_depth.resize(GFX.ScreenSize); mmx_sub_depth.resize(GFX.ScreenSize);
    GFX.Screen = mmx_screen.data(); GFX.SubScreen = mmx_sub.data();
    GFX.ZBuffer = mmx_depth.data(); GFX.SubZBuffer = mmx_sub_depth.data();
    const unsigned begin = first * GFX.PPL, count = (last - first + 1) * GFX.PPL;
    // Re-render the center with HUD slots translated, then both side viewports.
    for (int shift : {0, -256, 256}) {
        MmxWidePanelShift = shift;
        MmxWidePanel = shift != 0;
        std::fill_n(GFX.ZBuffer + begin, count, uint8(0));
        std::fill_n(GFX.SubZBuffer + begin, count, uint8(0));
        std::fill_n(GFX.Screen + begin, count, uint16(0));
        std::fill_n(GFX.SubScreen + begin, count, uint16(0));
        objects.restore();
        std::memcpy(IPPU.Clip, clips, sizeof(clips));
        std::memcpy(LineData, line_data, sizeof(line_data));
        for (unsigned i = 0; i < 128; ++i) {
            int x = objects.objects[i].HPos;
            // The 9-bit right-side representation is also visible beyond x255.
            if (shift > 0 && x < 0) x += 512;
            if (MmxWideHudLeft[i]) x -= MmxWideMargin;
            if (MmxWideHudRight[i]) x += MmxWideMargin;
            PPU.OBJ[i].HPos = mmx_position(x - shift);
        }
        if (shift) {
            for (unsigned y = first; y <= last; ++y)
                for (int bg = 0; bg < 4; ++bg)
                    LineData[y].BG[bg].HOffset += shift;
            mmx_edge_windows(shift < 0 ? 0 : 255);
            PPU.BGMosaic[0] = PPU.BGMosaic[1] = PPU.BGMosaic[2] = PPU.BGMosaic[3] = FALSE;
            if (PPU.BGMode == 7) Settings.BG_Forced |= 15;
        }
        SetupOBJ();
        mmx_render_native();
        for (unsigned y = first; y <= last; ++y) {
            auto *dest = MmxWidePixels.data() + y * wide;
            const auto *src = GFX.Screen + y * GFX.PPL;
            if (shift == 0) std::copy_n(src, 256, dest + MmxWideMargin);
            else if (shift < 0) std::copy_n(src + 256 - MmxWideMargin, MmxWideMargin, dest);
            else std::copy_n(src, MmxWideMargin, dest + MmxWideMargin + 256);
        }
        Settings.BG_Forced = saved_forced;
        PPU.BGMosaic[0] = saved_mosaic0; PPU.BGMosaic[1] = saved_mosaic1;
        PPU.BGMosaic[2] = saved_mosaic2; PPU.BGMosaic[3] = saved_mosaic3;
    }
    MmxWidePanel = false;
    objects.restore();
    std::memcpy(IPPU.Clip, clips, sizeof(clips));
    std::memcpy(LineData, line_data, sizeof(line_data));
    GFX.Screen = screen; GFX.SubScreen = sub; GFX.ZBuffer = z; GFX.SubZBuffer = sz;
    GFX.S = s; GFX.DB = db; GFX.Clip = clip;
    GFX.ScreenColors = colors; GFX.RealScreenColors = real_colors;
    BG = saved_bg;
    MmxHostRenderingTemporary=false;
}

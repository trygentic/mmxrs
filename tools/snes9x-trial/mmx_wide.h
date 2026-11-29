// SPDX-License-Identifier: MIT
#pragma once
#include <cstddef>
#include <cstdint>
#include <vector>

struct MmxMarginSprite {
    int x;
    uint8_t y, tile, attr;
    bool large;
    int page = -1;
    bool extra_palette = false;
};
extern unsigned MmxWideMargin;
extern uint32_t MmxWideDisplayPc;
extern bool MmxWidePanel;
extern int MmxWidePanelShift;
extern uint32_t MmxWideMaps[2][128 * 128];
extern std::vector<MmxMarginSprite> MmxWideSprites;
extern bool MmxWideHudLeft[128], MmxWideHudRight[128];
extern std::vector<uint16_t> MmxWidePixels;
void MmxWideDisplay();
void MmxWideOamWrite();
void MmxWideFrameEnd();
void MmxWideRenderBatch();
void MmxWideDrawExtra(int depth);
uint16_t MmxWideTile(int bg, const uint16_t *native, int x, int y);
extern "C" {
void retro_mmx_wide_configure(unsigned margin, uint32_t display_pc, uint32_t emitter_pc);
const void *retro_mmx_wide_frame(const void *data, unsigned *width, unsigned height, size_t *pitch);
void retro_mmx_wide_stats(uint64_t *display, uint64_t *isolated, uint64_t *failed, uint64_t *sprites);
}

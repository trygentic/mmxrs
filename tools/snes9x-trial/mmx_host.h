// SPDX-License-Identifier: MIT
#pragma once
#include <cstdint>
#include <cstddef>
#include "libretro.h"
extern bool MmxHostActive, MmxHostIsolated, MmxHostDrawingExtras, MmxHostRenderingTemporary;
extern int MmxHostSpritePage, MmxHostSpritePalette, MmxHostSpriteSlot;
extern uint64_t MmxHostMaster;
bool MmxHostStop();
bool MmxHostFetchReady();
void MmxHostOamWrite();
void MmxHostSelectSprite(int slot);
uint8_t *MmxHostTile(unsigned tile);
uint16_t *MmxHostPalette();
void MmxHostRecordPixel(unsigned offset);
void MmxHostClearCoverage();
void MmxHostBeginBatch();
void MmxHostEndBatch();
int MmxHostOffset(unsigned slot,unsigned axis);
void MmxHostExtra(unsigned slot,int page,bool palette);
void MmxHostCaptureLines();
// Exported like the libretro entry points (dllexport on Windows).
extern "C" RETRO_API uint64_t retro_mmx_host(unsigned op, uint64_t a, uint64_t b, void *ptr, size_t len);
extern "C" uint64_t MmxHostApu(unsigned op, unsigned value);
struct MmxHostRegs { uint16_t a,x,y,s,d,pc; uint8_t dbr,pbr,p,emulation; };
struct MmxHostShadow {
    const uint16_t *live, *next;
    uint64_t masks[14];
    uint16_t palettes[48];
    uint32_t pending, restore;
};

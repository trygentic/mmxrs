// SPDX-License-Identifier: MIT
// One dynamically loaded image owns one emulator. All game rules stay in Rust.
#include "snes9x.h"
#include "memmap.h"
#include "cpuexec.h"
#include "dma.h"
#include "gfx.h"
#include "apu/apu.h"
#include "libretro/libretro.h"
#include "mmx_wide.h"
#include "mmx_host.h"
#include <algorithm>
#include <array>
#include <climits>
#include <cstring>
#include <vector>

bool MmxHostActive, MmxHostIsolated, MmxHostDrawingExtras, MmxHostRenderingTemporary;
int MmxHostSpritePage = -1, MmxHostSpritePalette = -1, MmxHostSpriteSlot = -1;
uint64_t MmxHostMaster;
static bool skip_first, single_step, frame_ready, initialized, shadow_pending, shadow_latched, coverage;
static uint16_t pads[2];
static unsigned force_region, video_width=256, video_height=224;
static std::vector<uint32_t> video_pixels;
static std::vector<float> audio_samples;
static std::array<uint8_t, 1 << 21> traps;
static uint16_t live_pages[4608], next_pages[4608], palettes[3][16], pending_palettes[3][16];
static uint64_t masks[14], pending_masks[14];
static uint8_t decoded[6][48][64], front[256*239], visible[256*239];
static int16_t offsets[128][2];
static int extra_pages[128], extra_palettes[128];
static std::vector<MmxMarginSprite> host_pending_sprites;
struct HostLine {uint8_t mode,main,sub,blank,brightness,math;uint16_t h[4],v[4],fixed,backdrop;};
static HostLine recorded_lines[239];
static bool record_lines;
extern SLineData LineData[240];
static bool host_sprites_pending, host_hud_pending;
static bool host_next_left[128], host_next_right[128];
static bool bit(const uint64_t *m, unsigned slot) { return (m[slot/64] >> (slot%64)) & 1; }
void MmxHostCaptureLines(){
    if(!MmxHostActive||!record_lines)return;
    for(unsigned y=GFX.StartY;y<=GFX.EndY&&y<239;++y){
        auto&r=recorded_lines[y];r.mode=PPU.BGMode;r.main=Memory.FillRAM[0x212c];r.sub=Memory.FillRAM[0x212d];
        r.blank=PPU.ForcedBlanking;r.brightness=PPU.Brightness;
        r.math=(Memory.FillRAM[0x2130]&0x30)==0x30?0:Memory.FillRAM[0x2131]&63;
        for(unsigned b=0;b<4;++b){r.h[b]=LineData[y].BG[b].HOffset;r.v[b]=LineData[y].BG[b].VOffset-1;}
        r.fixed=PPU.FixedColourRed|(PPU.FixedColourGreen<<5)|(PPU.FixedColourBlue<<10);r.backdrop=PPU.CGDATA[0];
    }
}
static void decode_pages() {
    for (unsigned page=0;page<6;++page) for(unsigned tile=0;tile<48;++tile)
        for(unsigned y=0;y<8;++y) for(unsigned x=0;x<8;++x) {
            const uint16_t *data=live_pages+page*768+tile*16;
            unsigned p=0;
            for(unsigned plane=0;plane<4;plane+=2) {
                uint16_t v=data[y+plane*4];
                p|=((v>>(7-x))&1)<<plane;
                p|=((v>>(15-x))&1)<<(plane+1);
            }
            decoded[page][tile][y*8+x]=uint8_t(p);
        }
}

bool MmxHostFetchReady() {
    return !CPU.WaitingForInterrupt
        && !(CPU.NMIPending && Timings.NMITriggerPos <= CPU.Cycles)
        && !((CPU.IRQLine || CPU.IRQExternal || CPU.Cycles >= Timings.NextIRQTimer) && !CheckFlag(IRQ));
}
bool MmxHostStop() {
    if (skip_first) { skip_first=false; return false; }
    const unsigned pc=Registers.PBPC&0xffffff;
    return single_step || ((traps[pc>>3]>>(pc&7))&1);
}

void MmxHostOamWrite() {
    if (!MmxHostActive) return;
    if (shadow_pending) {
        std::memcpy(live_pages,next_pages,sizeof(live_pages));
        std::memcpy(masks,pending_masks,sizeof(masks));
        std::memcpy(palettes,pending_palettes,sizeof(palettes));
        decode_pages(); shadow_pending=false; shadow_latched=true;
    }
    if(host_sprites_pending) { MmxWideSprites.swap(host_pending_sprites);host_sprites_pending=false; }
    if(host_hud_pending) {
        std::memcpy(MmxWideHudLeft,host_next_left,sizeof(host_next_left));
        std::memcpy(MmxWideHudRight,host_next_right,sizeof(host_next_right));host_hud_pending=false;
    }
}
void MmxHostSelectSprite(int slot) {
    MmxHostSpriteSlot=slot; MmxHostSpritePage=-1;MmxHostSpritePalette=-1;
    if (!MmxHostActive || slot<0 || slot>=128) return;
    if(MmxHostDrawingExtras) { MmxHostSpritePage=extra_pages[slot];MmxHostSpritePalette=extra_palettes[slot];return; }
    if(bit(masks,slot)) {
        unsigned p1=bit(masks+2,slot), p2=bit(masks+4,slot), p4=bit(masks+6,slot);
        MmxHostSpritePage=p4?4+p1:p1+2*p2;
    }
    for(int p=0;p<3;++p) if(bit(masks+8+p*2,slot)) MmxHostSpritePalette=p;
}
uint8_t *MmxHostTile(unsigned tile) { return decoded[MmxHostSpritePage][(tile&63)%48]; }
uint16_t *MmxHostPalette() {
    static uint16_t colors[16];
    for(unsigned i=0;i<16;++i) {
        unsigned c=palettes[MmxHostSpritePalette][i];
        colors[i]=BUILD_PIXEL(IPPU.XB[c&31],IPPU.XB[(c>>5)&31],IPPU.XB[(c>>10)&31]);
    }
    return colors;
}
void MmxHostClearCoverage() {
    if(!coverage)return;
    const unsigned first=std::min(239u,unsigned(IPPU.PreviousLine));
    const unsigned end=std::min(239u,unsigned(IPPU.CurrentLine));
    if(first<end)std::fill(front+first*256,front+end*256,255);
}
void MmxHostRecordPixel(unsigned offset) {
    if(!MmxHostActive || !coverage || MmxHostRenderingTemporary || GFX.S!=GFX.Screen) return;
    unsigned y=offset/GFX.PPL,x=offset%GFX.PPL;
    if(x>=256 || y>=239)return;
    front[y*256+x]=MmxHostSpriteSlot>=0?uint8_t(MmxHostSpriteSlot):255;
}

static bool environment(unsigned command,void* data) {
    switch(command) {
        case RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:return *static_cast<retro_pixel_format*>(data)==RETRO_PIXEL_FORMAT_RGB565;
        case RETRO_ENVIRONMENT_GET_VARIABLE:{
            auto *v=static_cast<retro_variable*>(data);v->value=nullptr;
            if(!std::strcmp(v->key,"snes9x_region"))v->value=force_region==1?"ntsc":force_region==2?"pal":"auto";
            if(!std::strcmp(v->key,"snes9x_overscan"))v->value="enabled";
            return v->value!=nullptr;
        }
        case RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:*static_cast<bool*>(data)=false;return true;
        case RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE:*static_cast<int*>(data)=3;return true;
        case RETRO_ENVIRONMENT_GET_CAN_DUPE:*static_cast<bool*>(data)=true;return true;
        default:return false;
    }
}
static void video(const void*data,unsigned w,unsigned h,size_t pitch) {
    if(!data)return;
    data=retro_mmx_wide_frame(data,&w,h,&pitch);
    video_width=w;video_height=h;video_pixels.resize(size_t(w)*h);
    for(unsigned y=0;y<h;++y) {
        auto *row=reinterpret_cast<const uint16_t*>(static_cast<const uint8_t*>(data)+y*pitch);
        for(unsigned x=0;x<w;++x) {
            unsigned p=row[x],r=(p>>11)&31,g=(p>>5)&63,b=p&31;
            video_pixels[y*w+x]=((r<<3)|(r>>2))|(((g<<2)|(g>>4))<<8)|(((b<<3)|(b>>2))<<16)|0xff000000;
        }
    }
    if(coverage) for(unsigned y=0;y<std::min(239u,h);++y) for(unsigned x=0;x<256;++x) {
        unsigned z=GFX.ZBuffer[y*GFX.PPL+x],bits=0;
        for(unsigned p=0;p<4;++p) if(36+p*4>=z)bits|=1<<p;
        if(Memory.FillRAM[0x2131]&16)bits|=128;
        visible[y*256+x]=uint8_t(bits);
    }
    frame_ready=true;
    if(coverage&&PPU.ForcedBlanking){std::fill(front,front+sizeof(front),255);std::fill(visible,visible+sizeof(visible),0);}
}
static size_t sound(const int16_t*data,size_t frames) {
    for(size_t i=0;i<frames*2;++i)audio_samples.push_back(data[i]/32768.0f);return frames;
}
static void sound_one(int16_t l,int16_t r){int16_t values[]={l,r};sound(values,1);}
static void poll(){}
static int16_t input(unsigned port,unsigned device,unsigned,unsigned id) {
    return port<2 && device==RETRO_DEVICE_JOYPAD && id<12?(pads[port]>>(15-id))&1:0;
}

struct CpuSnapshot {
    decltype(CPU) cpu;decltype(ICPU) icpu;decltype(Registers) regs;decltype(Timings) timings;
    decltype(DMA) dma;uint8_t bus;std::array<uint8_t,0x180> io;
};
static CpuSnapshot cpu_snapshot(){
    CpuSnapshot s{CPU,ICPU,Registers,Timings,{},OpenBus,{}};
    std::memcpy(s.dma,DMA,sizeof(DMA));std::memcpy(s.io.data(),Memory.FillRAM+0x4200,s.io.size());return s;
}
static void restore_cpu(const CpuSnapshot&s){
    CPU=s.cpu;ICPU=s.icpu;Registers=s.regs;Timings=s.timings;OpenBus=s.bus;
    std::memcpy(DMA,s.dma,sizeof(DMA));std::memcpy(Memory.FillRAM+0x4200,s.io.data(),s.io.size());
}

extern "C" uint64_t retro_mmx_host(unsigned op,uint64_t a,uint64_t b,void*ptr,size_t len) {
    switch(op) {
    case 0:{
        MmxHostActive=true;force_region=unsigned(a);MmxHostMaster=0;
        retro_set_environment(environment);retro_set_video_refresh(video);
        retro_set_audio_sample(sound_one);retro_set_audio_sample_batch(sound);
        retro_set_input_poll(poll);retro_set_input_state(input);retro_init();initialized=true;
        retro_game_info game={"mmx.sfc",ptr,len,nullptr};
        if(!retro_load_game(&game))return 0;
        retro_mmx_wide_configure(0,0,0);std::fill(front,front+sizeof(front),255);return 1;
    }
    case 1:if(initialized){retro_unload_game();retro_deinit();initialized=false;}return 1;
    case 2:{
        pads[0]=uint16_t(a);pads[1]=uint16_t(a>>16);single_step=b;skip_first=true;frame_ready=false;
        retro_run();return frame_ready?1:0;
    }
    case 3:{
        if(Registers.PBPC==a)return 1;
        const auto cpu=CPU;const auto timings=Timings;const unsigned saved_frame=ICPU.Frame;
        CPU.NextEvent=INT_MAX;CPU.Cycles=0;Timings.NextIRQTimer=INT_MAX;MmxHostIsolated=true;
        uint8_t opcode=S9xGetByte(Registers.PBPC);++Registers.PCw;S9xOpcodesSlow[opcode].S9xOpcode();
        MmxHostIsolated=false;CPU=cpu;Timings=timings;ICPU.Frame=saved_frame;S9xSetPCBase(Registers.PBPC);
        return Registers.PBPC==a;
    }
    case 4:{
        S9xPackStatus();auto*r=static_cast<MmxHostRegs*>(ptr);
        *r={Registers.A.W,Registers.X.W,Registers.Y.W,Registers.S.W,Registers.D.W,Registers.PCw,
            Registers.DB,Registers.PB,Registers.PL,uint8_t(bool(CheckEmulation()))};return 1;
    }
    case 5:{
        const auto&r=*static_cast<MmxHostRegs*>(ptr);
        Registers.A.W=r.a;Registers.X.W=r.x;Registers.Y.W=r.y;Registers.S.W=r.s;Registers.D.W=r.d;
        Registers.DB=r.dbr;ICPU.ShiftedDB=uint32_t(r.dbr)<<16;Registers.PL=r.p;Registers.PH=r.emulation;
        S9xUnpackStatus();S9xFixCycles();S9xSetPCBase((uint32_t(r.pbr)<<16)|r.pc);return 1;
    }
    case 6:{
        traps.fill(0);auto *p=static_cast<const uint32_t*>(ptr);
        for(size_t i=0;i<len;++i){unsigned pc=p[i]&0xffffff;traps[pc>>3]|=1<<(pc&7);}return 1;
    }
    case 7:switch(a){
        case 0:return uintptr_t(Memory.RAM);case 1:return uintptr_t(Memory.VRAM);
        case 2:return uintptr_t(PPU.CGDATA);case 3:return uintptr_t(PPU.OAMData);
        case 4:return MmxHostApu(0,0);case 5:return uintptr_t(visible);case 6:return uintptr_t(front);
        default:return 0;
    }
    case 8:return MmxHostMaster+CPU.Cycles;
    case 9:return(uint64_t(uint32_t(CPU.V_Counter))<<32)|uint32_t(CPU.Cycles);
    case 10:switch(a){
        case 0:return MmxHostApu(2,unsigned(b));
        case 1:Settings.UpAndDown=b;return 1;
        case 2:Settings.OneClockCycle=b==2?3:b==1?4:6;Settings.OneSlowClockCycle=b==2?4:b==1?5:8;
            Settings.TwoClockCycles=b==2?6:b==1?8:12;
            CPU.FastROMSpeed=(Memory.FillRAM[0x420d]&1)?Settings.OneClockCycle:Settings.OneSlowClockCycle;
            S9xSetPCBase(Registers.PBPC);return 1;
        case 3:S9xSetSoundControl(uint8_t(~b));return 1;
        case 4:coverage=b;return 1;
        default:return 0;
    }
    case 11:return audio_samples.size()/2;
    case 12:return uintptr_t(audio_samples.data());
    case 13:audio_samples.clear();return 1;
    case 14:if(ptr){auto*p=static_cast<uint32_t*>(ptr);p[0]=video_width;p[1]=video_height;}return uintptr_t(video_pixels.data());
    case 15:return retro_serialize_size()+16;
    case 16:{
        if(len<retro_serialize_size()+16)return 0;
        auto*p=static_cast<uint8_t*>(ptr);std::memcpy(p,"MHB1",4);std::memset(p+4,0,4);
        std::memcpy(p+8,&MmxHostMaster,8);return retro_serialize(p+16,len-16);
    }
    case 17:{
        auto*p=static_cast<const uint8_t*>(ptr);if(len<16||std::memcmp(p,"MHB1",4))return 0;
        if(!retro_unserialize(p+16,len-16))return 0;std::memcpy(&MmxHostMaster,p+8,8);
        audio_samples.clear();frame_ready=false;MmxHostSpriteSlot=MmxHostSpritePage=MmxHostSpritePalette=-1;
        std::memset(offsets,0,sizeof(offsets));return 1;
    }
    case 18:if(ptr&&len>=sizeof(CpuSnapshot)){auto s=cpu_snapshot();std::memcpy(ptr,&s,sizeof(s));}return sizeof(CpuSnapshot);
    case 19:if(len!=sizeof(CpuSnapshot))return 0;{CpuSnapshot s;std::memcpy(&s,ptr,sizeof(s));restore_cpu(s);}return 1;
    case 20:MmxWideMargin=std::min(unsigned(a),192u);MmxWidePixels.resize((256+2*MmxWideMargin)*239);return 1;
    case 21:if(a<2){if(ptr&&len==128*128)std::memcpy(MmxWideMaps[a],ptr,sizeof(MmxWideMaps[a]));else std::memset(MmxWideMaps[a],0,sizeof(MmxWideMaps[a]));}return 1;
    case 22:{
        host_pending_sprites.clear();const auto*p=static_cast<const int32_t*>(ptr);
        struct Sprite {int32_t x;uint8_t y,tile,attr,large;int32_t page,extra;};
        const auto*s=reinterpret_cast<const Sprite*>(p);
        for(size_t i=0;i<len;++i)host_pending_sprites.push_back({s[i].x,s[i].y,s[i].tile,s[i].attr,bool(s[i].large),s[i].page,bool(s[i].extra)});
        host_sprites_pending=true;return 1;
    }
    case 23:{auto*p=static_cast<const uint64_t*>(ptr);for(unsigned i=0;i<128;++i){host_next_left[i]=bit(p,i);host_next_right[i]=bit(p+2,i);}host_hud_pending=true;return 1;}
    case 24:{auto*p=static_cast<const uint64_t*>(ptr);for(unsigned i=0;i<128;++i){offsets[i][0]=bit(p,i)?int16_t(a):0;offsets[i][1]=bit(p,i)?int16_t(a>>16):0;}return 1;}
    case 25:{const auto&s=*static_cast<const MmxHostShadow*>(ptr);
        std::memcpy(next_pages,s.next,sizeof(next_pages));std::memcpy(pending_masks,s.masks,sizeof(pending_masks));
        std::memcpy(pending_palettes,s.palettes,sizeof(pending_palettes));shadow_pending=s.pending;
        if(s.restore){std::memcpy(live_pages,s.live,sizeof(live_pages));std::memcpy(masks,s.masks,sizeof(masks));std::memcpy(palettes,s.palettes,sizeof(palettes));decode_pages();}
        return 1;
    }
    case 26:{bool value=shadow_latched;shadow_latched=false;return value;}
    case 27:if(ptr){auto*p=static_cast<uint64_t*>(ptr);std::fill(p,p+4,0);for(unsigned i=0;i<128;++i){p[i/64]|=uint64_t(MmxWideHudLeft[i])<<(i%64);p[2+i/64]|=uint64_t(MmxWideHudRight[i])<<(i%64);}}return 1;
    case 28:return MmxHostFetchReady();
    case 29:return (PPU.OBJNameBase/2)|(uint64_t(PPU.OBJNameSelect/2)<<32);
    case 30:return MmxHostApu(1,unsigned(a));
    case 31:return PPU.Brightness|(uint64_t(PPU.ForcedBlanking)<<8);
    case 32:{ // Current raw BG tilemap entry (word coordinates are wrapped exactly as the PPU).
        unsigned bg=unsigned(a)&3,x=unsigned(b)&0xffff,y=unsigned(b>>16);
        unsigned size=PPU.BG[bg].BGSize?16:8,tx=(x/size)&63,ty=(y/size)&63;
        unsigned at=(ty&31)*32+(tx&31);
        if((tx&32)&&(PPU.BG[bg].SCSize&1))at+=1024;
        if((ty&32)&&(PPU.BG[bg].SCSize&2))at+=(PPU.BG[bg].SCSize&1)?2048:1024;
        at=((PPU.BG[bg].SCBase+at)&0x7fff)*2;return Memory.VRAM[at]|(Memory.VRAM[at+1]<<8);
    }
    case 33:return Settings.PAL?1:0;
    case 34:single_step=a;return 1;
    case 35:{retro_system_av_info info{};retro_get_system_av_info(&info);uint64_t bits;std::memcpy(&bits,&info.timing.fps,8);return bits;}
    case 36:if(a){record_lines=b;return 1;}return uintptr_t(recorded_lines);
    default:return 0;
    }
}

// Render-only accessors consumed inside gfx.cpp.
int MmxHostOffset(unsigned slot,unsigned axis){return MmxHostActive?offsets[slot][axis]:0;}
void MmxHostExtra(unsigned slot,int page,bool palette){extra_pages[slot]=page;extra_palettes[slot]=palette?(page==4?1:page==5?2:0):-1;}

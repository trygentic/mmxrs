//! Record real native gameplay fixtures with installed presentation assets.
//! Private scene plans, states and resulting media stay outside tracked source.
#[path = "../crates/mmx-native/src/bone_sheets.rs"] mod bone_sheets;
#[path = "../crates/mmx-native/src/npc_art.rs"] mod npc_art;
#[path = "../crates/mmx-native/src/stage_art.rs"] mod stage_art;
#[path = "../crates/mmx-native/src/effects.rs"] mod effects;
#[path = "../crates/mmx-native/src/character_attacks.rs"] mod character_attacks;
#[path = "../crates/mmx-native/src/vs_bots.rs"] mod vs_bots;
#[path = "../crates/mmx-native/src/vs_select.rs"] mod vs_select;
mod headless { pub fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b|format!("{b:02x}")).collect() } }
use mmx_core::{Game, Pads, Character};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::{Write, BufWriter}, path::{Path,PathBuf}, process::{Command,Stdio}};

fn main() -> Result<(),Box<dyn std::error::Error>> {
    let plan_path=std::env::args().nth(1).ok_or("scene plan required")?;
    let plan:Value=serde_json::from_slice(&std::fs::read(plan_path)?)?;
    let rom=std::fs::read(plan["rom"].as_str().ok_or("rom required")?)?;
    let pack=Path::new(plan["pack"].as_str().ok_or("pack required")?);
    let out=PathBuf::from(plan["out"].as_str().ok_or("out required")?);
    std::fs::create_dir_all(&out)?;
    let movie=mmx_verify::movie_bk2::parse_bk2(&std::fs::read(plan["movie"].as_str().ok_or("movie required")?)?)?;
    let mut receipt=json!({"complete":false,"format":"mmxrs-gameplay-scene-recording-v1","pack":pack,"microphone":false,"lighting":true,"charge_effects":true,"scenes":[]});
    for scene in plan["scenes"].as_array().ok_or("scenes required")? {
        let name=scene["id"].as_str().ok_or("id required")?;
        let frames=scene["frames"].as_u64().ok_or("frames required")?;
        let mut game=Game::from_rom(rom.clone())?;
        if let Some(state)=scene["state"].as_str() { game.load_state(&std::fs::read(state)?)?; }
        else {
            let stage=scene["stage"].as_u64().ok_or("stage required")? as u8;
            let arena=mmx_core::vs_stages::Arena{id:"scene-recording",name:"Scene recording",stage,spawn_offsets:[0,24,-24,48]};
            mmx_core::vs_stages::start_stage(&mut game,&arena)?;
        }
        let vs_players=scene["vs_players"].as_u64().unwrap_or(0) as usize;
        let coop=scene["coop"].as_bool()==Some(true);
        let coop_players=scene["coop_players"].as_u64().unwrap_or(4) as usize;
        let vanilla=scene["vanilla"].as_bool()==Some(true);
        let x3_zero=scene["x3_zero"].as_bool()==Some(true);
        let roster=[Character::X,Character::Zero,Character::Sigma,Character::Vile];
        if x3_zero {
            let bytes=std::fs::read(plan["x3_rom"].as_str().ok_or("X3 ROM required")?)?;
            let bytes=if bytes.len()%0x8000==512 {&bytes[512..]}else{&bytes[..]};
            game.set_zero_set(Some(mmx_core::zero_data::extract_x3(bytes)?));
        }
        if coop || vs_players>0 {
            game.coop.enabled=true;
            game.set_local_players(if coop {coop_players}else{vs_players});
            mmx_core::coop::register_coop_traps(&mut game)?;
            for (slot,c) in roster.into_iter().enumerate().take(if coop {coop_players}else{vs_players}) {
                game.set_player_character(slot,c);
                if c!=Character::X && !(c==Character::Zero && x3_zero) {game.set_boss_set(c,mmx_core::boss_data::extract_x1(&rom,c)?);}
            }
            if vs_players>0 {
                let arena=mmx_core::vs_stages::ARENAS.iter().find(|a|u64::from(a.stage)==scene["stage"].as_u64().unwrap()).ok_or("VS arena")?;
                game.enable_vs(vs_players)?;game.set_vs_arena(*arena);
                for _ in 0..240 {
                    game.step(Pads::default());
                    if mmx_core::coop_stages::p2_anchor_ok(game.wram()) && (1..vs_players).all(|slot| if slot==1 {game.visible_p2_object().is_some()}else {game.visible_extra_player_object(slot-2).is_some()}) {break;}
                }
            }
        }
        game.set_widescreen(mmx_core::Widescreen::parse("16:9").ok_or("wide preset")?);
        // A native TAS must keep its original spawning/collision viewport.
        // Widescreen here expands presentation without changing movie timing.
        game.set_wide_gameplay(!coop && vs_players==0 && start_is_fixture(scene));
        game.set_audio_rate(48000);
        game.set_allow_opposing_directions(true);
        let mut presentation_twin=if scene["verify_presentation"].as_bool()==Some(true) {
            assert!(vanilla && !coop && vs_players==0,"comparison audit requires native solo source");
            let mut twin=Game::from_rom(rom.clone())?;twin.load_state(&game.save_state())?;
            twin.set_widescreen(mmx_core::Widescreen::parse("16:9").unwrap());
            twin.set_wide_gameplay(start_is_fixture(scene));twin.set_audio_rate(48000);twin.set_allow_opposing_directions(true);
            bone_sheets::install(&mut twin,pack,&[Character::X])?;npc_art::install(&mut twin,pack)?;stage_art::install(&mut twin,pack)?;
            twin.take_audio();Some(twin)
        }else{None};
        if !vanilla {
            bone_sheets::install(&mut game,pack,if coop {&roster[..coop_players]}else if vs_players>0 {&roster[..vs_players]}else{&[Character::X][..]})?;
            npc_art::install(&mut game,pack)?;stage_art::install(&mut game,pack)?;
        }
        game.set_npc_audit(true)?;
        let _=game.take_audio();
        let fps=game.fps();
        let mut ffmpeg=Command::new("/opt/homebrew/bin/ffmpeg").args(["-hide_banner","-loglevel","warning","-nostdin","-y","-f","rawvideo","-pixel_format","rgba","-video_size","1600x896","-framerate"]).arg(format!("{fps:.12}"))
            .args(["-i","pipe:0","-an","-vf","scale=1920:1076:flags=neighbor,pad=1920:1080:0:2:black","-r","60","-c:v","h264_videotoolbox","-allow_sw","1","-b:v","18M"])
            .arg(out.join(format!("{name}-video.mp4"))).stdin(Stdio::piped()).stderr(Stdio::from(std::fs::File::create(out.join(format!("{name}-ffmpeg.log")))?)).spawn()?;
        let mut pipe=ffmpeg.stdin.take().ok_or("ffmpeg pipe")?;
        let audio_path=out.join(format!("{name}-audio.f32le"));
        let mut audio=BufWriter::new(std::fs::File::create(&audio_path)?);
        let mut coverage:BTreeMap<String,(u64,u64,u64)>=BTreeMap::new();
        let start=scene["movie_start"].as_u64();
        let mut previous=[0u16;4];let mut cooldown=[0u64;4];let mut history=Vec::new();
        let mut all_four_visible=0u64;
        let mut jump_until=[0u64;4];let mut jump_after=[0u64;4];
        let mut vs_bot=vs_bots::VsBots::default();let mut result_hold=0u64;let mut rounds=Vec::new();let mut damage_events=0u64;let mut last_hp=[32u16;4];
        for f in 0..frames {
            // Explicitly staged art-review fixtures may keep the camera actor
            // alive to film full boss animation cycles. Never used for TASs.
            if scene["refill"].as_bool()==Some(true) && start.is_none() {
                game.wram_mut()[mmx_core::ram::wram_index(mmx_core::ram::X_HP)]=32;
            }
            let pads=if let Some(start)=start { *movie.pads.get((start+f) as usize).ok_or("movie bounds")? }
                else if scene["wall_climb"].as_bool()==Some(true) {Pads{p1:mmx_core::BTN_RIGHT | if f%20<8 {mmx_core::BTN_B}else{0},p2:0}}
                else if scene["walk"].as_bool()==Some(true) { Pads{p1:mmx_core::BTN_RIGHT | if f%90>=60 {mmx_core::BTN_B}else{0},p2:0} }
                else if scene["fight"].as_bool()==Some(true) {Pads{p1:mmx_core::BTN_Y | if f%60<2 || (game.wram()[0x1f2c]&0x80==0 && f%90<35) {mmx_core::BTN_B}else{0},p2:0}}
                else {Pads::default()};
            let mut inputs=[pads.p1,pads.p2,0,0];
            if coop {
                history.push(pads.p1);
                inputs=std::array::from_fn(|slot| {
                    if slot>=coop_players {return 0;}
                    let mask=if slot==0 {pads.p1}else {f.checked_sub(20*slot as u64).map_or(0,|at|history[at as usize]) & !(mmx_core::BTN_START|mmx_core::BTN_SELECT)};
                    let remapped=character_attacks::remap_movie_attacks(roster[slot],previous[slot],mask);previous[slot]=mask;
                    character_attacks::enforce_attack_cooldown(roster[slot],remapped,game.frame_count(),&mut cooldown[slot])
                });
                for slot in 1..coop_players {
                    let Some([x,y,_,action,_])=game.player_physics_state(slot) else {continue;};
                    let lead=game.player_physics_state(0).unwrap()[0];
                    let close_enemy=(0..mmx_core::ram::ENEMY_COUNT).any(|i| {
                        let b=mmx_core::ram::wram_index(mmx_core::ram::ENEMIES_BASE)+i*mmx_core::ram::ENEMY_STRIDE;
                        game.wram()[b]!=0 && game.wram()[b+mmx_core::ram::ENEMY_HP]&0x7f!=0
                            && game.object_contact_bounds(b as u16).is_some_and(|r|r[0]<i32::from(x)+80 && r[2]>i32::from(x)-80 && r[1]<i32::from(y)+32 && r[3]>i32::from(y)-48)
                    });
                    if !close_enemy || lead.saturating_sub(x)>100 {inputs[slot]&=!(mmx_core::BTN_X|mmx_core::BTN_Y);}
                    if lead.saturating_sub(x)>64 {
                        inputs[slot]=(inputs[slot]&!mmx_core::BTN_LEFT)|mmx_core::BTN_RIGHT|mmx_core::BTN_A;
                        let feet=i32::from(y)+i32::from(game.player_floor_probe_offset(slot).unwrap_or(16))+1;
                        let wall=game.terrain_collision(i32::from(x)+16,feet-20).is_some_and(|v|!matches!(v&0x3f,0|0x0f|0x10));
                        let hole=game.terrain_collision(i32::from(x)+24,feet).is_some_and(|v|matches!(v&0x3f,0|0x0f|0x10));
                        if f>=jump_after[slot] && (action==0x18 || (matches!(action,0|4|0x10) && (wall||hole))) {
                            jump_until[slot]=f+30;jump_after[slot]=f+45;inputs[slot]&=!mmx_core::BTN_B;
                        } else if f<jump_until[slot] {inputs[slot]|=mmx_core::BTN_B;}
                    }
                }
                game.set_extra_pads([inputs[2],inputs[3]]);
            }
            let frozen=vs_players>0 && game.vs_status().is_some_and(|s|s.round_over);
            if frozen {
                if result_hold==0 {let s=game.vs_status().unwrap();rounds.push(json!({"frame":f,"round":s.round,"winner":s.winner,"scores":s.scores}));}
                result_hold+=1;
                if result_hold>=90 {game.restart_vs_round();result_hold=0;}
            } else {
                if vs_players>0 {inputs=vs_bot.pads(&game);game.set_extra_pads([inputs[2],inputs[3]]);}
                game.step(Pads{p1:inputs[0],p2:inputs[1]});
            }
            if coop {
                let w=game.wram();let ix=mmx_core::ram::wram_index;
                if w[ix(mmx_core::ram::STAGE_PHASE)]==6 || w[ix(mmx_core::ram::X_HP)]&0x7f==0 {
                    return Err(format!("rejected co-op take {name}: P1 died at frame{f}").into());
                }
                if game.visible_p2_object().is_some() && (coop_players==2 || (game.visible_extra_player_object(0).is_some() && game.visible_extra_player_object(1).is_some())) {all_four_visible+=1;}
            }
            let samples=if frozen {vec![(0.0f32,0.0f32);(48000.0/fps).round() as usize]}else {game.take_audio()};
            if let Some(twin)=presentation_twin.as_mut() {
                twin.step(Pads{p1:inputs[0],p2:inputs[1]});
                let twin_audio=twin.take_audio();
                // HD hides native P1 sprites in the software OAM build buffer;
                // those graphics entries deliberately differ. Every other RAM
                // byte, including physics, enemies, camera and RNG, must agree.
                let simulation_equal=game.wram().iter().zip(twin.wram()).enumerate().all(|(at,(a,b))| (0x700..0xa00).contains(&at) || a==b);
                if !simulation_equal || game.vram()!=twin.vram() || game.cgram()!=twin.cgram() || game.master_cycles()!=twin.master_cycles() || samples!=twin_audio {
                    eprintln!("TWIN_DIFF WRAM={:?} OAM={:?} VRAM={:?} CGRAM={:?} cycles={:?} audio_counts={:?} audio_first={:?}",
                        game.wram().iter().copied().zip(twin.wram().iter().copied()).enumerate().filter(|(_, (a,b))|a!=b).take(12).collect::<Vec<_>>(),
                        game.oam().iter().copied().zip(twin.oam().iter().copied()).enumerate().filter(|(_, (a,b))|a!=b).take(12).collect::<Vec<_>>(),
                        game.vram().iter().copied().zip(twin.vram().iter().copied()).enumerate().filter(|(_, (a,b))|a!=b).take(12).collect::<Vec<_>>(),
                        game.cgram().iter().copied().zip(twin.cgram().iter().copied()).enumerate().filter(|(_, (a,b))|a!=b).take(12).collect::<Vec<_>>(),
                        (game.master_cycles(),twin.master_cycles()),(samples.len(),twin_audio.len()),(samples.first(),twin_audio.first()));
                    return Err(format!("comparison {name} desynced at frame{f}: HD must change presentation only").into());
                }
            }
            for (left,right) in samples {audio.write_all(&left.to_le_bytes())?;audio.write_all(&right.to_le_bytes())?;}
            if vs_players>0 {for slot in 0..vs_players {if let Some(s)=game.player_physics_state(slot) {if s[2]<last_hp[slot] {damage_events+=1;}last_hp[slot]=s[2];}}}
            let (pixels,w,h)=game.frame();
            let mut rgba:Vec<u8>=pixels.iter().take(w*h).flat_map(|p|[(p>>16) as u8,(p>>8) as u8,*p as u8,255]).collect();
            effects::apply(&mut rgba,w,h,&game,!vanilla,!vanilla);
            game.draw_ui_rgba(&mut rgba,w,h);
            if let Some(status)=game.vs_status().filter(|s|s.round_over) {vs_select::draw_result_scaled(&mut rgba,w,h,status,game.frame_scale());}
            // Menus keep native resolution; normalize only the output surface.
            let normalized=if (w,h)==(1600,896) {rgba} else {
                let mut data=vec![0u8;1600*896*4];
                for y in 0..896 {for x in 0..1600 {let s=((y*h/896)*w+x*w/1600)*4;let d=(y*1600+x)*4;data[d..d+4].copy_from_slice(&rgba[s..s+4]);}}
                data
            };
            pipe.write_all(&normalized)?;
            if f==0 || f==frames/2 || f+1==frames {
                let file=std::fs::File::create(out.join(format!("{name}-{f:05}.png")))?;
                let mut e=png::Encoder::new(file,1600,896);e.set_color(png::ColorType::Rgba);e.set_depth(png::BitDepth::Eight);e.write_header()?.write_image_data(&normalized)?;
            }
            for draw in game.npc_draw_info() {if !draw.blocked_shared_tiles && game.npc_drawn_pixels()>0 {
                let entry=coverage.entry(draw.id.clone()).or_insert((f,f,0));entry.1=f;entry.2+=1;
            }}
        }
        drop(pipe);audio.flush()?;drop(audio);
        if !ffmpeg.wait()?.success(){return Err("video encoding failed".into());}
        let result=out.join(format!("{name}.mp4"));
        let status=Command::new("/opt/homebrew/bin/ffmpeg").args(["-hide_banner","-loglevel","warning","-nostdin","-y","-i"]).arg(out.join(format!("{name}-video.mp4")))
            .args(["-f","f32le","-ar","48000","-ac","2","-i"]).arg(&audio_path).args(["-c:v","copy","-c:a","aac","-b:a","192k","-shortest","-movflags","+faststart"]).arg(&result).status()?;
        if !status.success(){return Err("audio mux failed".into());}
        if coop && all_four_visible<frames/2 {return Err(format!("rejected {name}: all four visible only {all_four_visible}/{frames} frames").into());}
        receipt["scenes"].as_array_mut().unwrap().push(json!({"id":name,"file":result,"frames":frames,"fps":fps,"fixture":scene,"visible_assets":coverage,"coop":coop,"coop_players":if coop {coop_players}else{1},"all_players_visible_frames":all_four_visible,"vanilla":vanilla,"x3_zero":x3_zero,"lighting":!vanilla,"charge_effects":!vanilla,"presentation_twin_verified_frames":if presentation_twin.is_some(){frames}else{0},"vs_players":vs_players,"vs_damage_events":damage_events,"vs_completed_rounds":rounds}));
        std::fs::write(out.join("recording-receipt.json"),serde_json::to_vec_pretty(&receipt)?)?;
        println!("RECORDED {name}: {frames} native frames; assets {coverage:?}");
    }
    receipt["complete"]=json!(true);
    std::fs::write(out.join("recording-receipt.json"),serde_json::to_vec_pretty(&receipt)?)?;
    Ok(())
}

fn start_is_fixture(scene: &Value) -> bool { scene["movie_start"].is_null() }

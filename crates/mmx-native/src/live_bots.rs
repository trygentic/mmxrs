//! Four independent live Unrest policies; read-only sensors in, SNES pads out.
use crate::{cli::Args, live_observation};
use mmx_core::{ram, Game, BTN_START};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, BufWriter, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

pub struct LiveBots {
    child: Child,
    input: Option<BufWriter<ChildStdin>>,
    output: BufReader<ChildStdout>,
    delivered: BufWriter<fs::File>,
    campaign: BufWriter<fs::File>,
    status: Option<[u8; 6]>,
    menu_next: u64,
    completed: bool,
    previous: [u16; 4],
    next_attack: [u64; 4],
    last_shot: [Option<u64>; 4],
    level: Option<u8>,
    tiles: HashMap<(u16, u16), u8>,
}
impl Drop for LiveBots {
    fn drop(&mut self) {
        self.input.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl LiveBots {
    pub fn from_env(args: &Args) -> Result<Option<Self>, String> {
        let Some(root) = std::env::var_os("MMX_LIVE_UNREST") else {
            return Ok(None);
        };
        if args.players != 4
            || args.movie.is_some()
            || args.demo_bots
            || args.vs_mode
            || args.net.is_some()
        {
            return Err(
                "live Unrest requires four local players without another bot/movie/net mode".into(),
            );
        }
        let dir =
            PathBuf::from(std::env::var_os("MMX_LIVE_LOG").ok_or("MMX_LIVE_LOG is required")?);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dir = fs::canonicalize(dir).map_err(|e| e.to_string())?;
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/live-unrest.ts");
        let stderr =
            fs::File::create(dir.join("controllers.stderr.log")).map_err(|e| e.to_string())?;
        let mut child = Command::new("deno")
            .args(["run", "--quiet", "--allow-read"])
            .arg(format!("--allow-write={}", dir.display()))
            .arg(script)
            .arg(root)
            .arg(&dir)
            .arg(
                match args.widescreen {
                    crate::cli::WideSetting::Fixed(w) => w.width(),
                    crate::cli::WideSetting::Auto => 256,
                }
                .to_string(),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .map_err(|e| e.to_string())?;
        let input = Some(BufWriter::new(child.stdin.take().unwrap()));
        let output = BufReader::new(child.stdout.take().unwrap());
        let delivered = BufWriter::new(
            fs::File::create(dir.join("delivered.jsonl")).map_err(|e| e.to_string())?,
        );
        let mut this = Self {
            child,
            delivered,
            input,
            output,
            campaign: BufWriter::new(
                fs::File::create(dir.join("campaign.jsonl")).map_err(|e| e.to_string())?,
            ),
            status: None,
            menu_next: 0,
            completed: false,
            previous: [0; 4],
            next_attack: [0; 4],
            last_shot: [None; 4],
            level: None,
            tiles: HashMap::new(),
        };
        let hello = this.read()?;
        eprintln!("live controllers: {hello}");
        Ok(Some(this))
    }
    pub fn completed(&self) -> bool {
        self.completed
    }

    fn read(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        self.output
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if line.is_empty() {
            return Err("live Unrest exited; inspect controllers.stderr.log".into());
        }
        let v: Value = serde_json::from_str(&line)
            .map_err(|e| format!("live Unrest response: {e}: {line}"))?;
        if v["ok"] != true {
            return Err(format!("live Unrest policy: {v}"));
        }
        Ok(v)
    }
    pub fn pads(&mut self, game: &Game) -> Result<[u16; 4], String> {
        let frame = game.frame_count();
        let w = game.wram();
        let status = [
            w[0xd1],
            w[0xd2],
            w[0xd3],
            w[0x1f7a],
            w[0x1f80],
            w[0x1f96] & 0x40,
        ];
        if self.status != Some(status) || frame % 600 == 0 {
            serde_json::to_writer(&mut self.campaign, &json!({"frame":frame,"mode":&status[..3],"level":status[3],"lives":status[4],"shotgun_ice_owned":status[5]!=0,"hp":w[ram::wram_index(ram::X_HP)]&127,"cursor":[w[0x1e4c],w[0x1e4f],w[0x1e65]]})).map_err(|e|e.to_string())?;
            writeln!(self.campaign).map_err(|e| e.to_string())?;
            self.campaign.flush().map_err(|e| e.to_string())?;
            self.status = Some(status);
        }
        if status[0] == 2 && status[1] == 0 && status[2] == 1 {
            // Ordinary menu inputs select Chill Penguin after the Highway.
            // The observed reward plus return to the actual menu ends the run.
            self.completed = status[5] != 0;
            let mut pad = 0;
            if !self.completed && frame >= self.menu_next {
                pad = if w[0x1e4f] != 0 {
                    mmx_core::BTN_UP
                } else if w[0x1e4c] != 2 {
                    mmx_core::BTN_RIGHT
                } else if w[0x1e65] == 8 {
                    mmx_core::BTN_B
                } else {
                    0
                };
                self.menu_next = frame + if pad == mmx_core::BTN_B { 33 } else { 16 };
            }
            self.previous = [pad, 0, 0, 0];
            return Ok(self.previous);
        }
        if status[1] != 4 || status[2] != 4 {
            return Ok([if frame % 90 < 4 { BTN_START } else { 0 }, 0, 0, 0]);
        }
        let base = ram::wram_index(ram::X_BASE);
        let p1: &[u8; ram::X_BLOCK_LEN] = w[base..base + ram::X_BLOCK_LEN].try_into().unwrap();
        let actors = [
            Some(p1),
            game.visible_p2_object(),
            game.visible_extra_player_object(0),
            game.visible_extra_player_object(1),
        ];
        let players: Vec<Value> = actors
            .iter()
            .enumerate()
            .map(|(i, a)| {
                a.map_or(Value::Null, |a| {
                    let mut obs = live_observation::observe_player(game, a, self.previous[i]);
                    let character = game.player_character(i).unwrap();
                    let armed = character != mmx_core::Character::Zero || game.wram()[ram::wram_index(ram::ARMOR)] & ram::ARMOR_ARM != 0;
                    obs["character"] = character.label().into();
                    obs["combat"] = json!({"saber_armed":armed,"swing_active":game.player_saber_state(i).is_some_and(|s|s.0!=0)});
                    obs
                })
            })
            .collect();
        let level = w[ram::wram_index(ram::LEVEL_ID)];
        let mut map = serde_json::Map::new();
        if self.level != Some(level) {
            self.level = Some(level);
            self.tiles.clear();
            for y in 0..128u16 {
                for x in 0..512u16 {
                    if let Some(c) =
                        game.terrain_collision(i32::from(x) * 16 + 8, i32::from(y) * 16 + 8)
                    {
                        self.tiles.insert((x, y), c);
                        map.insert(format!("{x},{y}"), c.into());
                    }
                }
            }
        } else if frame % 30 == 0 {
            for p in &players {
                if p.is_null() {
                    continue;
                }
                let x = p["x"]["x"].as_u64().unwrap() as u16 / 16;
                let y = p["x"]["y"].as_u64().unwrap() as u16 / 16;
                for ty in y.saturating_sub(8)..=(y + 8).min(511) {
                    for tx in x.saturating_sub(12)..=(x + 12).min(511) {
                        if let Some(c) =
                            game.terrain_collision(i32::from(tx) * 16 + 8, i32::from(ty) * 16 + 8)
                        {
                            if self.tiles.insert((tx, ty), c) != Some(c) {
                                map.insert(format!("{tx},{ty}"), c.into());
                            }
                        }
                    }
                }
            }
        }
        let req = json!({"frame":frame,"players":players,"map":map});
        let input = self.input.as_mut().unwrap();
        serde_json::to_writer(&mut *input, &req).map_err(|e| e.to_string())?;
        writeln!(input).map_err(|e| e.to_string())?;
        input.flush().map_err(|e| e.to_string())?;
        let response = self.read()?;
        let raw: Vec<u16> =
            serde_json::from_value(response["pads"].clone()).map_err(|e| e.to_string())?;
        let raw: [u16; 4] = raw
            .try_into()
            .map_err(|_| "live Unrest must return four pads")?;
        let pads = std::array::from_fn(|slot| {
            let c = game.player_character(slot).unwrap();
            // Ride Armor owns Y's punch; character sword/shoulder remapping
            // must not replace the vehicle's native controls.
            if actors[slot].is_some_and(|a| a[2] == 0x2c) {
                return raw[slot];
            }
            let decision = &response["decisions"][slot];
            let combat = crate::character_attacks::LiveCombat {
                saber_armed: c != mmx_core::Character::Zero
                    || game.wram()[ram::wram_index(ram::ARMOR)] & ram::ARMOR_ARM != 0,
                swing_active: game.player_saber_state(slot).is_some_and(|s| s.0 != 0),
                melee_target: decision["melee_target"].as_bool().unwrap_or(false),
                fire_target: !decision["fire_target"].is_null(),
                can_attack: (!matches!(c, mmx_core::Character::Zero | mmx_core::Character::Sigma)
                    || raw[slot] & mmx_core::BTN_B == 0)
                    && actors[slot].is_some_and(|a| {
                        matches!(a[2], 0x00 | 0x02 | 0x04 | 0x06 | 0x08 | 0x0a | 0x12 | 0x14)
                    }),
            };
            let pad = crate::character_attacks::live_attack_buttons(
                c,
                raw[slot],
                self.previous[slot],
                combat,
            );
            let fired = game.shadow_last_shot_frame(slot);
            if fired != self.last_shot[slot] {
                if c == mmx_core::Character::Vile {
                    if let Some(fired) = fired {
                        self.next_attack[slot] = fired.saturating_add(120);
                    }
                }
                self.last_shot[slot] = fired;
            }
            crate::character_attacks::retry_live_attack(c, pad, frame, &mut self.next_attack[slot])
        });
        let attacks: Vec<Value> = actors
            .iter()
            .enumerate()
            .map(|(slot, actor)| {
                json!({
                    "character":game.player_character(slot).unwrap().label(),
                    "saber":game.player_saber_state(slot),
                    "projectiles":game.player_projectile_slots(slot),
                    "last_shot_frame":game.shadow_last_shot_frame(slot),
                    "shots":actor.map(|a|[a[0x35],a[0x63]]),
                    "charge":actor.map(|a|a[0x58]),
                    "action":actor.map(|a|a[2]),
                })
            })
            .collect();
        serde_json::to_writer(
            &mut self.delivered,
            &json!({"frame":frame,"level":level,"raw":raw,"pads":pads,"attacks":attacks}),
        )
        .map_err(|e| e.to_string())?;
        writeln!(self.delivered).map_err(|e| e.to_string())?;
        self.previous = pads;
        Ok(pads)
    }
}

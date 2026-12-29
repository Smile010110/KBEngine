use crate::{
    wire::{invalid, read_id},
    Callback, Entity, Wire, ALIAS_ENTITY_ID, MAX_FRAME,
};
use std::{collections::HashMap, io::Result};

#[derive(Debug)]
pub struct Property {
    pub component: Option<&'static str>,
    pub name: &'static str,
}

#[derive(Debug)]
pub enum Event {
    Proxy(i32),
    EnterWorld(i32),
    LeaveWorld(i32),
    Destroyed(i32),
    EnterSpace(i32, u32),
    LeaveSpace(i32),
    SpaceData(u32, Option<String>),
    Updated(i32, Vec<Property>),
    Buffered(i32),
    Callback(i32, Option<&'static str>, Callback),
    Movement(i32),
    Control(i32, bool),
    Relogged(u64),
    Heartbeat,
    Raw(String, Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct Object {
    pub state: Entity,
    pub in_world: bool,
    pub on_ground: bool,
    pub controlled: bool,
}

#[derive(Default, Debug)]
pub struct World {
    pub entities: HashMap<i32, Object>,
    pub player: Option<i32>,
    pub uuid: u64,
    pub space: Option<u32>,
    pub space_data: HashMap<String, String>,
    player_changed: bool,
    origin: [f32; 3],
    aliases: Vec<i32>,
    pending: HashMap<i32, Vec<u8>>,
    pending_bytes: usize,
}

fn finish(input: &[u8]) -> Result<()> {
    if input.is_empty() {
        Ok(())
    } else {
        Err(invalid("trailing message data"))
    }
}

fn apply(state: &mut Entity, mut input: &[u8]) -> Result<Vec<Property>> {
    let mut fields = Vec::new();
    while !input.is_empty() {
        fields.push(state.update(&mut input)?);
    }
    Ok(fields)
}

impl World {
    pub(crate) fn reset_for_replay(&mut self) {
        *self = Self {
            player: self.player,
            uuid: self.uuid,
            ..Self::default()
        };
    }

    fn view_id(&self, input: &mut &[u8]) -> Result<i32> {
        if ALIAS_ENTITY_ID && self.aliases.len() <= 255 {
            let index = u8::decode(input)? as usize;
            self.aliases
                .get(index)
                .copied()
                .ok_or_else(|| invalid("unknown view alias"))
        } else {
            i32::decode(input)
        }
    }

    fn object(&mut self, id: i32) -> Result<&mut Object> {
        self.entities
            .get_mut(&id)
            .ok_or_else(|| invalid("unknown entity"))
    }

    fn take_pending(&mut self, id: i32) -> Vec<u8> {
        let data = self.pending.remove(&id).unwrap_or_default();
        self.pending_bytes -= data.len();
        data
    }

    fn insert(&mut self, id: i32, mut state: Entity) -> Result<()> {
        apply(&mut state, &self.take_pending(id))?;
        self.entities.insert(
            id,
            Object {
                state,
                in_world: false,
                on_ground: true,
                controlled: false,
            },
        );
        Ok(())
    }

    fn clear_view(&mut self) {
        self.entities.retain(|id, _| Some(*id) == self.player);
        self.space = None;
        self.space_data.clear();
        self.pending.clear();
        self.pending_bytes = 0;
        self.aliases.clear();
        self.origin = [0.; 3];
    }

    /// Apply one complete ClientInterface payload, without its frame header.
    pub fn dispatch(&mut self, name: &str, mut data: &[u8]) -> Result<Event> {
        let input = &mut data;
        match name {
            "Client_initSpaceData" => {
                let space = u32::decode(input)?;
                let mut values = HashMap::new();
                while !input.is_empty() {
                    let key = String::decode(input)?;
                    values.insert(key, String::decode(input)?);
                }
                self.clear_view();
                self.space = Some(space);
                self.space_data = values;
                Ok(Event::SpaceData(space, None))
            }
            "Client_setSpaceData" | "Client_delSpaceData" => {
                let space = u32::decode(input)?;
                let key = String::decode(input)?;
                if name == "Client_setSpaceData" {
                    let value = String::decode(input)?;
                    finish(input)?;
                    self.space_data.insert(key.clone(), value);
                } else {
                    finish(input)?;
                    self.space_data.remove(&key);
                }
                Ok(Event::SpaceData(space, Some(key)))
            }
            "Client_onCreatedProxies" => {
                let uuid = u64::decode(input)?;
                let id = i32::decode(input)?;
                let kind = String::decode(input)?;
                finish(input)?;
                if !self.entities.contains_key(&id) {
                    self.insert(id, Entity::from_name(&kind)?)?;
                }
                self.uuid = uuid;
                self.player_changed = self.player.is_some_and(|previous| previous != id);
                self.player = Some(id);
                Ok(Event::Proxy(id))
            }
            "Client_onEntityEnterWorld" => {
                let id = i32::decode(input)?;
                let kind = read_id(input, crate::schema::MODULE_ALIAS)?;
                let ground = input.is_empty() || i8::decode(input)? > 0;
                finish(input)?;
                if !self.entities.contains_key(&id) {
                    self.insert(id, Entity::from_id(kind)?)?;
                }
                let obj = self.object(id)?;
                obj.in_world = true;
                obj.on_ground = ground;
                if Some(id) != self.player && !self.aliases.contains(&id) {
                    self.aliases.push(id);
                }
                if Some(id) == self.player {
                    // Initial view entries can precede the local player. Only giveClientTo
                    // invalidates the previous player's view and its ordered alias table.
                    if self.player_changed {
                        self.entities.retain(|&other, _| other == id);
                        self.aliases.clear();
                        self.player_changed = false;
                    }
                    self.origin = self.object(id)?.state.position();
                }
                Ok(Event::EnterWorld(id))
            }
            "Client_onEntityEnterSpace" => {
                let id = i32::decode(input)?;
                let space = u32::decode(input)?;
                let ground = input.is_empty() || i8::decode(input)? > 0;
                finish(input)?;
                let obj = self.object(id)?;
                obj.on_ground = ground;
                self.origin = obj.state.position();
                self.space = Some(space);
                Ok(Event::EnterSpace(id, space))
            }
            "Client_onEntityLeaveSpace" => {
                let id = i32::decode(input)?;
                finish(input)?;
                if Some(id) == self.player {
                    self.clear_view();
                }
                Ok(Event::LeaveSpace(id))
            }
            "Client_onEntityDestroyed"
            | "Client_onEntityLeaveWorld"
            | "Client_onEntityLeaveWorldOptimized" => {
                let id = if name.ends_with("Optimized") {
                    self.view_id(input)?
                } else {
                    i32::decode(input)?
                };
                finish(input)?;
                let destroyed = name == "Client_onEntityDestroyed";
                if Some(id) == self.player {
                    self.clear_view();
                    if destroyed {
                        self.player = None;
                        self.uuid = 0;
                    } else {
                        self.object(id)?.in_world = false;
                    }
                }
                if Some(id) != self.player {
                    self.entities.remove(&id);
                }
                self.take_pending(id);
                self.aliases.retain(|&alias| alias != id);
                Ok(if destroyed {
                    Event::Destroyed(id)
                } else {
                    Event::LeaveWorld(id)
                })
            }
            "Client_onUpdatePropertys" | "Client_onUpdatePropertysOptimized" => {
                let id = if name.ends_with("Optimized") {
                    self.view_id(input)?
                } else {
                    i32::decode(input)?
                };
                if let Some(obj) = self.entities.get_mut(&id) {
                    // Commit only once every field in this packet has decoded successfully.
                    let mut next = obj.state.clone();
                    let fields = apply(&mut next, input)?;
                    obj.state = next;
                    Ok(Event::Updated(id, fields))
                } else {
                    if input.is_empty()
                        || input.len() > MAX_FRAME - self.pending_bytes
                        || self.pending.len() >= 4096
                    {
                        return Err(invalid("invalid pending property buffer"));
                    }
                    self.pending.entry(id).or_default().extend_from_slice(input);
                    self.pending_bytes += input.len();
                    Ok(Event::Buffered(id))
                }
            }
            "Client_onRemoteMethodCall" | "Client_onRemoteMethodCallOptimized" => {
                let id = if name.ends_with("Optimized") {
                    self.view_id(input)?
                } else {
                    i32::decode(input)?
                };
                let (component, cb) = self.object(id)?.state.callback(input)?;
                finish(input)?;
                Ok(Event::Callback(id, component, cb))
            }
            "Client_onControlEntity" => {
                let id = i32::decode(input)?;
                let controlled = i8::decode(input)? != 0;
                finish(input)?;
                self.object(id)?.controlled = controlled;
                Ok(Event::Control(id, controlled))
            }
            "Client_onSetEntityPosAndDir" => {
                let id = i32::decode(input)?;
                let pos = Wire::decode(input)?;
                let dir = Wire::decode(input)?;
                finish(input)?;
                self.object(id)?.state.set_transform(pos, dir);
                Ok(Event::Movement(id))
            }
            "Client_onUpdateBasePos" | "Client_onUpdateBasePosXZ" | "Client_onUpdateBaseDir" => {
                let id = self
                    .player
                    .ok_or_else(|| invalid("base update without player"))?;
                let mut pos = self.origin;
                let mut dir = self.object(id)?.state.direction();
                match name {
                    "Client_onUpdateBaseDir" => {
                        for axis in dir.iter_mut().rev() {
                            let value = f32::decode(input)?;
                            if value != f32::MAX {
                                *axis = value;
                            }
                        }
                        finish(input)?;
                        let obj = self.object(id)?;
                        if obj.controlled {
                            obj.state.set_transform(obj.state.position(), dir);
                        }
                        return Ok(Event::Movement(id));
                    }
                    "Client_onUpdateBasePosXZ" => {
                        pos[0] = f32::decode(input)?;
                        pos[2] = f32::decode(input)?;
                    }
                    _ => pos = Wire::decode(input)?,
                }
                finish(input)?;
                self.origin = pos;
                let obj = self.object(id)?;
                if obj.controlled {
                    obj.state.set_transform(pos, dir);
                }
                Ok(Event::Movement(id))
            }
            n if n.starts_with("Client_onUpdateData") => {
                let id = self.view_id(input)?;
                let origin = self.origin;
                let obj = self.object(id)?;
                movement(obj, origin, &n["Client_onUpdateData".len()..], input)?;
                Ok(Event::Movement(id))
            }
            _ => Ok(Event::Raw(name.to_owned(), input.to_vec())),
        }
    }
}

// X and Z share three big-endian bytes. Y is a separate little-endian word.
fn unpack(bits: u32, sign: u32, shift: u32) -> f32 {
    let value = f32::from_bits(0x40000000 | ((bits & (sign - 1)) << shift)) - 2.;
    if bits & sign != 0 {
        -value
    } else {
        value
    }
}

fn movement(obj: &mut Object, origin: [f32; 3], suffix: &str, input: &mut &[u8]) -> Result<()> {
    let packed = suffix.ends_with("_optimized");
    let mut pos = obj.state.position();
    let mut dir = obj.state.direction();
    let mut ground = obj.on_ground;
    for part in suffix.trim_end_matches("_optimized").split('_') {
        match part {
            "" => continue,
            "xz" | "xyz" => {
                ground = part == "xz";
                if packed {
                    let bits = u32::from_be_bytes([
                        0,
                        u8::decode(input)?,
                        u8::decode(input)?,
                        u8::decode(input)?,
                    ]);
                    pos = origin;
                    pos[0] += unpack(bits >> 12, 0x800, 15);
                    pos[2] += unpack(bits, 0x800, 15);
                    if !ground {
                        pos[1] += unpack(u16::decode(input)?.into(), 0x8000, 12);
                    }
                } else {
                    pos[0] = f32::decode(input)?;
                    if !ground {
                        pos[1] = f32::decode(input)?;
                    }
                    pos[2] = f32::decode(input)?;
                }
            }
            angles => {
                for axis in angles.bytes() {
                    let i = match axis {
                        b'y' => 2,
                        b'p' => 1,
                        b'r' => 0,
                        _ => return Err(invalid("invalid rotation")),
                    };
                    dir[i] = if packed {
                        i8::decode(input)? as f32 * std::f32::consts::PI / 128.
                    } else {
                        f32::decode(input)?
                    };
                }
            }
        }
    }
    finish(input)?;
    obj.on_ground = ground;
    obj.state.set_transform(pos, dir);
    Ok(())
}

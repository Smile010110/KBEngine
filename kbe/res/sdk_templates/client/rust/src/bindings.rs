// Macro input is generated from the engine's resolved descriptors, including inherited fields.
macro_rules! dictionary {
    ($name:ident { $($key:ident: $ty:ty,)* }) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name { $(pub $key: $ty,)* }
        impl crate::Wire for $name {
            fn decode(input: &mut &[u8]) -> std::io::Result<Self> {
                Ok(Self { $($key: <$ty as crate::Wire>::decode(input)?,)* })
            }
            fn encode(&self, out: &mut Vec<u8>) -> std::io::Result<()> {
                $(crate::Wire::encode(&self.$key, out)?;)*
                Ok(())
            }
        }
    };
}

macro_rules! calls {
    ($name:ident $message:literal { $($id:literal => $method:ident($($arg:ident: $ty:ty,)*),)* }) => {
        #[derive(Clone, Copy, Debug)]
        pub struct $name { eid: i32, component: u16 }
        impl $name {
            pub fn new(eid: i32) -> Self { Self::component(eid, 0) }
            pub fn component(eid: i32, component: u16) -> Self { Self { eid, component } }
            $(pub fn $method(&self, $($arg: $ty,)*) -> std::io::Result<crate::Rpc> {
                let mut bytes = Vec::new();
                self.eid.encode(&mut bytes)?;
                self.component.encode(&mut bytes)?;
                ($id as u16).encode(&mut bytes)?;
                $($arg.encode(&mut bytes)?;)*
                crate::Rpc::new($message, &bytes)
            })*
        }
    };
}

macro_rules! module {
    ($name:ident $pa:literal $ma:literal {
        properties { $($pid:literal => $field:ident: $ty:ty = $label:literal => $default:expr,)* }
        components { $($cid:literal $uid:literal => $member:ident: $component:ident,)* }
        callbacks { $($mid:literal => $method:ident($($arg:ident: $arg_ty:ty,)*),)* }
        base { $($base:tt)* }
        cell { $($cell:tt)* }
    }) => {
        #[allow(dead_code)]
        pub mod $name {
            use crate::{Wire, wire::{invalid, read_id}};
            use std::io::Result;
            calls! { Base "Entity_onRemoteMethodCall" { $($base)* } }
            calls! { Cell "Baseapp_onRemoteCallCellMethodFromClient" { $($cell)* } }

            #[derive(Clone, Debug)]
            pub struct State {
                $(pub $field: $ty,)*
                $(pub $member: super::$component::State,)*
            }

            impl Default for State {
                fn default() -> Self {
                    Self { $($field: $default,)* $($member: Default::default(),)* }
                }
            }

            #[derive(Debug)]
            pub enum Callback {
                $($method($($arg_ty,)*),)*
            }

            impl State {
                $(#[allow(non_upper_case_globals)] pub const $member: u16 = $uid;)*

                fn field(&mut self, id: u16, input: &mut &[u8]) -> Result<&'static str> {
                    match id {
                        $($pid => {
                            self.$field = Wire::decode(input)?;
                            Ok($label)
                        },)*
                        $($cid => {
                            self.$member.snapshot(input)?;
                            Ok(stringify!($member))
                        },)*
                        _ => Err(invalid("unknown property")),
                    }
                }

                pub(super) fn snapshot(&mut self, input: &mut &[u8]) -> Result<()> {
                    let _component_type = i32::decode(input)?;
                    let _owner = i32::decode(input)?;
                    let _module = u16::decode(input)?;
                    for _ in 0..u16::decode(input)? {
                        let _parent = read_id(input, $pa)?;
                        self.field(read_id(input, $pa)?, input)?;
                    }
                    Ok(())
                }

                pub(super) fn update(&mut self, input: &mut &[u8]) -> Result<crate::Property> {
                    let parent = read_id(input, $pa)?;
                    match parent {
                        0 => Ok(crate::Property { component: None, name: self.field(read_id(input, $pa)?, input)? }),
                        $($cid => Ok(crate::Property {
                            component: Some(stringify!($member)),
                            name: self.$member.child_field(input)?,
                        }),)*
                        _ => Err(invalid("unknown component property")),
                    }
                }

                pub(super) fn child_field(&mut self, input: &mut &[u8]) -> Result<&'static str> {
                    self.field(read_id(input, $pa)?, input)
                }

                pub(super) fn method(input: &mut &[u8]) -> Result<super::Callback> {
                    match read_id(input, $ma)? {
                        $($mid => Ok(super::Callback::$name(Callback::$method($(<$arg_ty>::decode(input)?,)*))),)*
                        _ => Err(invalid("unknown method")),
                    }
                }

                pub(super) fn callback(input: &mut &[u8]) -> Result<(Option<&'static str>, super::Callback)> {
                    match read_id(input, $pa)? {
                        0 => Ok((None, Self::method(input)?)),
                        $($cid => Ok((Some(stringify!($member)), super::$component::State::method(input)?)),)*
                        _ => Err(invalid("unknown callback component")),
                    }
                }
            }
        }
    };
}

macro_rules! registry {
    ($($id:literal => $name:ident $label:literal,)*) => {
        pub const MODULE_COUNT: usize = (&[$($label,)*] as &[&str]).len();
        #[derive(Debug, Clone)]
        pub enum Entity { $($name(Box<$name::State>),)* }
        #[derive(Debug)]
        pub enum Callback { $($name($name::Callback),)* }
        impl Entity {
            pub fn position(&self) -> [f32; 3] {
                match *self { $(Self::$name(ref state) => state.position,)* }
            }
            pub fn direction(&self) -> [f32; 3] {
                match *self { $(Self::$name(ref state) => state.direction,)* }
            }
            pub fn set_transform(&mut self, pos: [f32; 3], dir: [f32; 3]) {
                match *self { $(Self::$name(ref mut state) => {
                    state.position = pos;
                    state.direction = dir;
                },)* }
            }
            pub fn from_id(id: u16) -> std::io::Result<Self> {
                match id {
                    $($id => Ok(Self::$name(Box::default())),)*
                    _ => Err(crate::wire::invalid("unknown entity type ID")),
                }
            }
            pub fn from_name(name: &str) -> std::io::Result<Self> {
                match name {
                    $($label => Self::from_id($id),)*
                    _ => Err(crate::wire::invalid("unknown entity type name")),
                }
            }
            pub fn update(&mut self, input: &mut &[u8]) -> std::io::Result<crate::Property> {
                match *self { $(Self::$name(ref mut state) => state.update(input),)* }
            }
            pub fn callback(&self, input: &mut &[u8]) -> std::io::Result<(Option<&'static str>, Callback)> {
                match *self { $(Self::$name(_) => $name::State::callback(input),)* }
            }
        }
    };
}

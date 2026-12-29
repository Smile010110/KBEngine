use std::io::{self, ErrorKind, Read};

pub(crate) fn invalid(why: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why)
}

pub const MAX_FRAME: usize = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 1_000_000;

pub trait Wire: Sized {
    fn decode(input: &mut &[u8]) -> io::Result<Self>;
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()>;
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn decode(input: &mut &[u8]) -> io::Result<Self> {
                let mut buf = [0; std::mem::size_of::<Self>()];
                input.read_exact(&mut buf)?;
                Ok(Self::from_le_bytes(buf))
            }
            fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
                out.extend(self.to_le_bytes());
                Ok(())
            }
        }
    )*};
}
numbers!(i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);

impl<const N: usize> Wire for [f32; N] {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let mut result = [0.0; N];
        for x in &mut result {
            *x = f32::decode(input)?;
        }
        Ok(result)
    }
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        for x in self {
            x.encode(out)?;
        }
        Ok(())
    }
}

impl Wire for String {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let end = input
            .iter()
            .position(|b| *b == 0)
            .ok_or_else(|| invalid("unterminated STRING"))?;
        let s = std::str::from_utf8(&input[..end]).map_err(|_| invalid("invalid STRING"))?;
        *input = &input[end + 1..];
        Ok(s.to_owned())
    }
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        if self.contains('\0') {
            return Err(invalid("embedded NUL in STRING"));
        }
        out.extend(self.as_bytes());
        out.push(0);
        Ok(())
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        let count = u32::decode(input)? as usize;
        if count > MAX_ITEMS || count > input.len() {
            return Err(invalid("invalid array length"));
        }
        let mut values = Vec::new();
        for _ in 0..count {
            values.push(T::decode(input)?);
        }
        Ok(values)
    }
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        if self.len() > MAX_ITEMS {
            return Err(invalid("array too large"));
        }
        (self.len() as u32).encode(out)?;
        for item in self {
            item.encode(out)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unicode(pub String);

impl Wire for Unicode {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        String::from_utf8(Vec::<u8>::decode(input)?)
            .map(Self)
            .map_err(|_| invalid("invalid UNICODE"))
    }
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.0.as_bytes().to_vec().encode(out)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityCall(pub u64, pub i32, pub u16, pub u16);
impl Wire for EntityCall {
    fn decode(input: &mut &[u8]) -> io::Result<Self> {
        Ok(Self(
            Wire::decode(input)?,
            Wire::decode(input)?,
            Wire::decode(input)?,
            Wire::decode(input)?,
        ))
    }
    fn encode(&self, out: &mut Vec<u8>) -> io::Result<()> {
        self.0.encode(out)?;
        self.1.encode(out)?;
        self.2.encode(out)?;
        self.3.encode(out)
    }
}

pub(crate) fn read_id(input: &mut &[u8], alias: bool) -> io::Result<u16> {
    if alias {
        Ok(u8::decode(input)?.into())
    } else {
        u16::decode(input)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Login,
    Base,
    Client,
}

#[derive(Debug)]
pub struct Message {
    pub side: Side,
    pub id: u16,
    pub name: &'static str,
    pub len: i16,
    pub args: &'static [u8],
}

pub fn frame(name: &str, body: &[u8]) -> io::Result<Vec<u8>> {
    let msg = crate::MESSAGES
        .iter()
        .find(|m| m.name == name)
        .ok_or_else(|| invalid("unknown message"))?;
    if body.len() > MAX_FRAME || (msg.len >= 0 && msg.len as usize != body.len()) {
        return Err(invalid("invalid message length"));
    }
    let mut buf = msg.id.to_le_bytes().to_vec();
    if msg.len < 0 {
        if body.len() >= u16::MAX as usize {
            buf.extend(u16::MAX.to_le_bytes());
            buf.extend((body.len() as u32).to_le_bytes());
        } else {
            buf.extend((body.len() as u16).to_le_bytes());
        }
    }
    buf.extend(body);
    Ok(buf)
}

pub fn read_frame(reader: &mut impl Read, side: Side) -> io::Result<(&'static Message, Vec<u8>)> {
    let mut word = [0; 2];
    reader.read_exact(&mut word)?;
    let id = u16::from_le_bytes(word);
    let msg = crate::MESSAGES
        .iter()
        .find(|m| m.side == side && m.id == id)
        .ok_or_else(|| invalid("unknown message ID"))?;
    let len = if msg.len < 0 {
        reader.read_exact(&mut word)?;
        let short = u16::from_le_bytes(word);
        if short == u16::MAX {
            let mut ext = [0; 4];
            reader.read_exact(&mut ext)?;
            u32::from_le_bytes(ext) as usize
        } else {
            short as usize
        }
    } else {
        msg.len as usize
    };
    if len > MAX_FRAME {
        return Err(invalid("frame too large"));
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body)?;
    Ok((msg, body))
}

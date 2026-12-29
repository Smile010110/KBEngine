use crate::{frame, read_frame, wire::invalid, Event, Message, Rpc, Side, Wire, World};
use std::{
    io::{self, Write},
    net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub struct Rejected {
    pub code: u16,
    pub data: Vec<u8>,
}
impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = crate::server_error(self.code)
            .map(|v| v.0)
            .unwrap_or("unknown");
        write!(f, "KBEngine {} ({})", name, self.code)
    }
}
impl std::error::Error for Rejected {}

fn check(name: &str, mut body: &[u8]) -> io::Result<()> {
    match name {
        "Client_onLoginFailed"
        | "Client_onLoginBaseappFailed"
        | "Client_onReloginBaseappFailed"
        | "Client_onKicked" => {
            let code = u16::decode(&mut body)?;
            let data = if name == "Client_onLoginFailed" {
                Vec::decode(&mut body)?
            } else {
                Vec::new()
            };
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                Rejected { code, data },
            ))
        }
        "Client_onVersionNotMatch" | "Client_onScriptVersionNotMatch" => {
            Err(invalid("server rejected SDK version"))
        }
        _ => Ok(()),
    }
}

fn connect(addr: SocketAddr) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&addr, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

fn expect(stream: &mut TcpStream, expected: &str) -> io::Result<Vec<u8>> {
    let (msg, body) = read_frame(stream, Side::Client)?;
    check(msg.name, &body)?;
    if msg.name != expected {
        return Err(invalid("unexpected handshake reply"));
    }
    Ok(body)
}

fn hello(stream: &mut TcpStream, name: &str) -> io::Result<()> {
    let mut body = Vec::new();
    crate::VERSION.to_owned().encode(&mut body)?;
    crate::SCRIPT_VERSION.to_owned().encode(&mut body)?;
    0u32.encode(&mut body)?; // empty encryption key
    stream.write_all(&frame(name, &body)?)?;
    let reply = expect(stream, "Client_onHelloCB")?;
    let data = &mut reply.as_slice();
    let version = String::decode(data)?;
    let script = String::decode(data)?;
    let _protocol = String::decode(data)?;
    let entity = String::decode(data)?;
    let _component = i32::decode(data)?;
    if version != "Getting"
        && (version != crate::VERSION
            || script != crate::SCRIPT_VERSION
            || entity != crate::ENTITY_MD5)
    {
        return Err(invalid(
            "server version or entity definitions differ; regenerate SDK",
        ));
    }
    Ok(())
}

type Packet = io::Result<(&'static Message, Vec<u8>)>;

struct Connection {
    tcp: TcpStream,
    packets: Receiver<Packet>,
    tick: Instant,
    awaiting: bool,
}

impl Connection {
    fn start(tcp: TcpStream) -> io::Result<Self> {
        tcp.set_read_timeout(None)?;
        let mut reader = tcp.try_clone()?;
        let (tx, packets) = mpsc::sync_channel(8);
        std::thread::Builder::new()
            .name("kbe-reader".into())
            .spawn(move || loop {
                let packet = read_frame(&mut reader, Side::Client);
                let failed = packet.is_err();
                if tx.send(packet).is_err() || failed {
                    break;
                }
            })?;
        Ok(Self {
            tcp,
            packets,
            tick: Instant::now(),
            awaiting: false,
        })
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.tcp.shutdown(Shutdown::Both);
    }
}

/// One TCP session. Call poll regularly from the client's network task.
pub struct Client {
    conn: Connection,
    pub world: World,
    pub account: String,
    pub server_data: Vec<u8>,
    pub base_addr: SocketAddr,
}

impl Client {
    /// Complete Loginapp negotiation and send Baseapp login. Wait for Event::Proxy before using RPC.
    pub fn login(
        login: SocketAddr,
        client_type: i8,
        username: &str,
        password: &str,
        extra: &[u8],
    ) -> io::Result<Self> {
        let mut auth = connect(login)?;
        hello(&mut auth, "Loginapp_hello")?;
        let mut body = Vec::new();
        client_type.encode(&mut body)?;
        extra.to_vec().encode(&mut body)?;
        username.to_owned().encode(&mut body)?;
        password.to_owned().encode(&mut body)?;
        auth.write_all(&frame("Loginapp_login", &body)?)?;
        let reply = expect(&mut auth, "Client_onLoginSuccessfully")?;
        drop(auth);
        let data = &mut reply.as_slice();
        let account = String::decode(data)?;
        let host = String::decode(data)?;
        let port = u16::decode(data)?;
        let _udp = u16::decode(data)?;
        let server_data = Vec::decode(data)?;
        let base_addr = (host.as_str(), port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| invalid("missing Baseapp address"))?;
        let mut tcp = connect(base_addr)?;
        hello(&mut tcp, "Baseapp_hello")?;
        body.clear();
        account.encode(&mut body)?;
        password.to_owned().encode(&mut body)?;
        tcp.write_all(&frame("Baseapp_loginBaseapp", &body)?)?;
        Ok(Self {
            conn: Connection::start(tcp)?,
            world: World::default(),
            account,
            server_data,
            base_addr,
        })
    }

    pub fn relogin(&mut self, password: &str) -> io::Result<()> {
        let id = self
            .world
            .player
            .ok_or_else(|| invalid("no proxy to reconnect"))?;
        let mut body = Vec::new();
        self.account.encode(&mut body)?;
        password.to_owned().encode(&mut body)?;
        self.world.uuid.encode(&mut body)?;
        id.encode(&mut body)?;
        let mut tcp = connect(self.base_addr)?;
        tcp.write_all(&frame("Baseapp_reloginBaseapp", &body)?)?;
        self.conn = Connection::start(tcp)?;
        // Baseapp replays properties and proxies before its relogin acknowledgement.
        self.world.reset_for_replay();
        Ok(())
    }

    pub fn send(&mut self, rpc: &Rpc) -> io::Result<()> {
        self.conn.tcp.write_all(rpc.bytes())
    }

    /// Direction is [roll, pitch, yaw] in radians. None targets the local player.
    pub fn move_entity(
        &mut self,
        controlled: Option<i32>,
        pos: [f32; 3],
        dir: [f32; 3],
        ground: bool,
        space: u32,
    ) -> io::Result<()> {
        let mut body = Vec::new();
        let name = if let Some(id) = controlled {
            id.encode(&mut body)?;
            "Baseapp_onUpdateDataFromClientForControlledEntity"
        } else {
            "Baseapp_onUpdateDataFromClient"
        };
        pos.encode(&mut body)?;
        dir.encode(&mut body)?;
        (ground as u8).encode(&mut body)?;
        space.encode(&mut body)?;
        self.conn.tcp.write_all(&frame(name, &body)?)
    }

    /// Returns None on timeout. Only the reader thread touches partial TCP frames.
    pub fn poll(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        let conn = &mut self.conn;
        if conn.tick.elapsed() >= TIMEOUT {
            if conn.awaiting {
                return Err(io::ErrorKind::TimedOut.into());
            }
            conn.tcp
                .write_all(&frame("Baseapp_onClientActiveTick", &[])?)?;
            conn.tick = Instant::now();
            conn.awaiting = true;
        }
        let wait = timeout.min(TIMEOUT.saturating_sub(conn.tick.elapsed()));
        let (msg, body) = match conn.packets.recv_timeout(wait) {
            Ok(packet) => packet?,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::NotConnected.into()),
        };
        check(msg.name, &body)?;
        match msg.name {
            "Client_onAppActiveTickCB" => {
                conn.awaiting = false;
                Ok(Some(Event::Heartbeat))
            }
            "Client_onReloginBaseappSuccessfully" => {
                self.world.uuid = u64::decode(&mut body.as_slice())?;
                Ok(Some(Event::Relogged(self.world.uuid)))
            }
            _ => self.world.dispatch(msg.name, &body).map(Some),
        }
    }
}

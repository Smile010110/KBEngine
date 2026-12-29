use kbe_sdk::{
    schema::{self, types::REPORT, Account},
    *,
};
use std::{
    io::{self, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};

#[test]
fn dictionary_and_text_layout() {
    let value = REPORT {
        seq: 0x1234,
        names: vec![Unicode("测".to_owned())],
    };
    let mut bytes = Vec::new();
    value.encode(&mut bytes).unwrap();
    assert_eq!(
        bytes,
        [0x34, 0x12, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0xe6, 0xb5, 0x8b]
    );
    assert_eq!(REPORT::decode(&mut bytes.as_slice()).unwrap(), value);
    for end in 0..bytes.len() {
        assert!(REPORT::decode(&mut &bytes[..end]).is_err());
    }
    assert!("a\0b".to_owned().encode(&mut bytes).is_err());
    assert!(Vec::<u8>::decode(&mut &[255u8; 4][..]).is_err());
}

#[test]
fn fixed_variable_and_extended_frames() {
    for size in [0, 1, 65534, 65535, 65536] {
        let bytes = frame("Client_onRemoteMethodCall", &vec![1; size]).unwrap();
        assert_eq!(bytes.len(), size + if size >= 65535 { 8 } else { 4 });
        let (message, body) = read_frame(&mut bytes.as_slice(), Side::Client).unwrap();
        assert_eq!(message.name, "Client_onRemoteMethodCall");
        assert_eq!(body.len(), size);
    }
    assert!(frame("Client_onKicked", &[1]).is_err());
    let mut too_large = frame("Client_onRemoteMethodCall", &[]).unwrap();
    too_large.truncate(2);
    too_large.extend([255; 6]);
    assert!(read_frame(&mut too_large.as_slice(), Side::Client).is_err());
}

#[test]
fn outgoing_rpc_uses_full_ids() {
    let base = Account::Base::new(42).request(0x1234).unwrap();
    let (msg, body) = read_frame(&mut base.bytes(), Side::Base).unwrap();
    assert_eq!(msg.name, "Entity_onRemoteMethodCall");
    assert_eq!(body, [42, 0, 0, 0, 0, 0, 1, 0, 0x34, 0x12]);
    let cell = Account::Cell::component(42, 256).cast(-1).unwrap();
    let (msg, body) = read_frame(&mut cell.bytes(), Side::Base).unwrap();
    assert_eq!(msg.name, "Baseapp_onRemoteCallCellMethodFromClient");
    assert_eq!(body, [42, 0, 0, 0, 0, 1, 1, 0, 255, 255, 255, 255]);
}

fn enter(id: i32) -> Vec<u8> {
    let mut bytes = id.to_le_bytes().to_vec();
    bytes.push(1);
    if !schema::MODULE_ALIAS {
        bytes.push(0);
    }
    bytes
}

#[test]
fn world_replays_initial_values_and_dispatches_callbacks() {
    assert_eq!(Account::State::default().type_, 513);
    let mut world = World::default();
    let mut update = 42i32.to_le_bytes().to_vec();
    update.extend(if schema::MODULE_ALIAS {
        vec![0, 3]
    } else {
        vec![0, 0, 1, 0]
    });
    update.extend([7, 0]);
    world.dispatch("Client_onUpdatePropertys", &update).unwrap();
    world
        .dispatch("Client_onEntityEnterWorld", &enter(42))
        .unwrap();
    update.extend([0]);
    update[if schema::MODULE_ALIAS { 6 } else { 8 }] = 9;
    assert!(world.dispatch("Client_onUpdatePropertys", &update).is_err());
    match &world.entities[&42].state {
        Entity::Account(v) => assert_eq!(v.type_, 7),
    }
    let view = if ALIAS_ENTITY_ID {
        vec![0]
    } else {
        vec![42, 0, 0, 0]
    };
    let mut callback = view.clone();
    callback.extend(if schema::MODULE_ALIAS {
        vec![0, 0]
    } else {
        vec![0, 0, 1, 0]
    });
    callback.extend([9, 0, 0, 0, 0, 0, 0, 0]);
    assert!(matches!(
        world
            .dispatch("Client_onRemoteMethodCallOptimized", &callback)
            .unwrap(),
        Event::Callback(
            42,
            None,
            Callback::Account(Account::Callback::notice(REPORT { seq: 9, .. }))
        )
    ));
    let mut movement = view.clone();
    movement.extend([0, 0, 0, 64]);
    world
        .dispatch("Client_onUpdateData_xz_y_optimized", &movement)
        .unwrap();
    assert_eq!(
        world.entities[&42].state.direction()[2],
        std::f32::consts::FRAC_PI_2
    );
    world
        .dispatch("Client_onEntityLeaveWorldOptimized", &view)
        .unwrap();
    assert!(world.entities.is_empty());
}

fn handshake(socket: &mut TcpStream, side: Side, expected: &str) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
    let (msg, hello) = read_frame(socket, side)?;
    assert_eq!(msg.name, expected);
    assert_eq!(
        hello,
        format!("{VERSION}\0{SCRIPT_VERSION}\0\0\0\0\0").as_bytes()
    );
    let mut response =
        format!("{VERSION}\0{SCRIPT_VERSION}\0{PROTOCOL_MD5}\0{ENTITY_MD5}\0").into_bytes();
    response.extend(1i32.to_le_bytes());
    let packet = frame("Client_onHelloCB", &response)?;
    socket.write_all(&packet[..1])?;
    socket.write_all(&packet[1..])
}

#[test]
fn tcp_login_redirect_proxy_world_and_relogin() -> io::Result<()> {
    let login = TcpListener::bind("127.0.0.1:0")?;
    let addr = login.local_addr()?;
    let server = std::thread::spawn(move || -> io::Result<()> {
        let (mut s, _) = login.accept()?;
        handshake(&mut s, Side::Login, "Loginapp_hello")?;
        let (msg, payload) = read_frame(&mut s, Side::Login)?;
        assert_eq!(msg.name, "Loginapp_login");
        assert_eq!(payload, b"\x07\x01\0\0\0Xuser\0pw\0");
        let mut redirect = b"account\x00127.0.0.1\0".to_vec();
        redirect.extend(addr.port().to_le_bytes());
        redirect.extend([0; 6]);
        s.write_all(&frame("Client_onLoginSuccessfully", &redirect)?)?;
        let (mut base, _) = login.accept()?;
        handshake(&mut base, Side::Base, "Baseapp_hello")?;
        let (msg, payload) = read_frame(&mut base, Side::Base)?;
        assert_eq!(msg.name, "Baseapp_loginBaseapp");
        assert_eq!(payload, b"account\0pw\0");
        let mut proxy = 12u64.to_le_bytes().to_vec();
        proxy.extend(42i32.to_le_bytes());
        proxy.extend(b"Account\0");
        let mut replies = frame("Client_onCreatedProxies", &proxy)?;
        replies.extend(frame("Client_onEntityEnterWorld", &enter(42))?);
        base.write_all(&replies)?;
        drop(base);
        let (mut again, _) = login.accept()?;
        let (msg, bytes) = read_frame(&mut again, Side::Base)?;
        assert_eq!(msg.name, "Baseapp_reloginBaseapp");
        assert_eq!(bytes, [b"account\0pw\0".as_slice(), &proxy[..12]].concat());
        proxy[0] = 13;
        again.write_all(&frame("Client_onCreatedProxies", &proxy)?)?;
        again.write_all(&frame(
            "Client_onReloginBaseappSuccessfully",
            &13u64.to_le_bytes(),
        )?)
    });
    let mut client = Client::login(addr, 7, "user", "pw", b"X")?;
    let wait = Duration::from_secs(4);
    assert!(matches!(client.poll(wait)?, Some(Event::Proxy(42))));
    assert!(matches!(client.poll(wait)?, Some(Event::EnterWorld(42))));
    assert!(client.poll(wait).is_err());
    client
        .world
        .dispatch("Client_onEntityEnterWorld", &enter(77))?;
    client.relogin("pw")?;
    assert!(matches!(client.poll(wait)?, Some(Event::Proxy(42))));
    assert!(!client.world.entities.contains_key(&77));
    assert!(!client.world.entities[&42].in_world);
    assert!(matches!(client.poll(wait)?, Some(Event::Relogged(13))));
    server.join().unwrap()
}

#[test]
fn login_rejection_keeps_server_details() -> io::Result<()> {
    let login = TcpListener::bind("127.0.0.1:0")?;
    let addr = login.local_addr()?;
    let server = std::thread::spawn(move || -> io::Result<()> {
        let (mut s, _) = login.accept()?;
        handshake(&mut s, Side::Login, "Loginapp_hello")?;
        read_frame(&mut s, Side::Login)?;
        s.write_all(&frame("Client_onLoginFailed", &[1, 0, 2, 0, 0, 0, 9, 8])?)
    });
    let err = Client::login(addr, 7, "user", "bad", &[]).err().unwrap();
    let reason = err.get_ref().unwrap().downcast_ref::<Rejected>().unwrap();
    assert_eq!(reason.code, 1);
    assert_eq!(reason.data, [9, 8]);
    assert!(server_error(reason.code).is_some());
    server.join().unwrap()
}

#[test]
fn proxy_transfer_clears_only_the_previous_view() -> io::Result<()> {
    let mut world = World::default();
    let mut proxy = vec![0; 8];
    proxy.extend(42i32.to_le_bytes());
    proxy.extend(b"Account\0");
    world.dispatch("Client_onCreatedProxies", &proxy)?;
    world.dispatch("Client_onEntityEnterWorld", &enter(77))?;
    world.dispatch("Client_onEntityEnterWorld", &enter(42))?;
    assert!(world.entities.contains_key(&77));
    proxy[8] = 43;
    world.dispatch("Client_onCreatedProxies", &proxy)?;
    world.dispatch("Client_onEntityEnterWorld", &enter(43))?;
    assert_eq!(world.entities.len(), 1);
    assert!(world.entities.contains_key(&43));
    Ok(())
}

#[test]
fn partial_rotation_and_space_reset() -> io::Result<()> {
    let mut world = World::default();
    let mut proxy = vec![0; 8];
    proxy.extend(42i32.to_le_bytes());
    proxy.extend(b"Account\0");
    world.dispatch("Client_onCreatedProxies", &proxy)?;
    world.dispatch("Client_onControlEntity", &[42, 0, 0, 0, 1])?;
    let mut angles = vec![];
    [1., 2., 3.].encode(&mut angles)?;
    world.dispatch("Client_onUpdateBaseDir", &angles)?;
    angles.clear();
    [4., f32::MAX, f32::MAX].encode(&mut angles)?;
    world.dispatch("Client_onUpdateBaseDir", &angles)?;
    assert_eq!(world.entities[&42].state.direction(), [3., 2., 4.]);
    world.dispatch("Client_initSpaceData", b"\x01\0\0\0weather\0rain\0")?;
    assert_eq!(world.space_data["weather"], "rain");
    world.dispatch("Client_onEntityLeaveSpace", &42i32.to_le_bytes())?;
    assert!(world.space_data.is_empty());
    Ok(())
}

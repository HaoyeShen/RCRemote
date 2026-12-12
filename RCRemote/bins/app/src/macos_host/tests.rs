use super::*;
use crate::client::{self, NetEvent};
use std::sync::mpsc::{self, Receiver, Sender};

const WIDTH: u16 = 192;
const HEIGHT: u16 = 128;
const TIMEOUT: Duration = Duration::from_secs(8);
const ORIGINAL_PIXEL: [u8; 4] = [17, 42, 231, 255];
const CHANGED_PIXEL: [u8; 4] = [203, 77, 29, 255];

struct TestDesktop {
    dimensions: (u16, u16),
    inputs: Sender<Input>,
    changed: Arc<AtomicBool>,
}

impl Desktop for TestDesktop {
    type Input = Sender<Input>;

    fn dimensions(&self) -> (u16, u16) {
        self.dimensions
    }

    fn input(&self) -> Self::Input {
        self.inputs.clone()
    }

    fn read(&mut self, pixels: &mut [u8]) -> Result<bool, String> {
        thread::sleep(Duration::from_millis(15));
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&ORIGINAL_PIXEL);
        }
        if self.changed.load(Ordering::Acquire) {
            pixels[..4].copy_from_slice(&CHANGED_PIXEL);
        }
        Ok(true)
    }
}

impl InputSink for Sender<Input> {
    fn send(&mut self, input: Input) {
        let _ = Sender::send(self, input);
    }
}

fn event(events: &Receiver<NetEvent>, mut expect: impl FnMut(NetEvent) -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("desktop client event timed out");
        if let NetEvent::ConnectionFailed(error) | NetEvent::Disconnected(error) = &event {
            panic!("client disconnected before expected event: {error}");
        }
        if expect(event) {
            return;
        }
    }
}

fn check_controller(
    code: &str,
    route: TransportKind,
    inputs: Receiver<Input>,
    changed: Arc<AtomicBool>,
    end: impl FnOnce(&client::ClientHandle),
) {
    let (address, token) = client::parse_target(code).unwrap();
    let (tx, events) = mpsc::channel();
    let controller = client::start(address, token, true, tx);
    event(
        &events,
        |event| matches!(event, NetEvent::Connected(kind, _) if kind == route),
    );
    event(&events, |event| {
        matches!(event, NetEvent::ScreenInfo { w, h, monitor: 0, monitors: 1 }
        if (w, h) == (u32::from(WIDTH), u32::from(HEIGHT)))
    });
    event(&events, |event| {
        matches!(event, NetEvent::Frame(frame)
        if frame.lock().unwrap().take().is_some_and(|frame| frame.true_color && frame.data[..4] == ORIGINAL_PIXEL))
    });
    changed.store(true, Ordering::Release);
    event(&events, |event| {
        matches!(event, NetEvent::Frame(frame)
        if frame.lock().unwrap().take().is_some_and(|frame| {
            frame.data[..4] == CHANGED_PIXEL && frame.tiles.len() == 1
        }))
    });
    controller.request_keyframe();
    event(&events, |event| {
        matches!(event, NetEvent::Frame(frame)
        if frame.lock().unwrap().take().is_some_and(|frame| {
            frame.data[..4] == CHANGED_PIXEL && frame.tiles.is_empty()
        }))
    });

    controller.send_mouse_move(83, 55);
    controller.send_mouse_button(0, true);
    controller.send_mouse_button(0, false);
    controller.send_wheel(-120, true);
    controller.send_key(0x41, true);
    controller.send_key(0x41, false);
    let text = "远🙂".encode_utf16().collect::<Vec<_>>();
    controller.send_text(&text);
    for expected in [
        Input::Move(83, 55),
        Input::Button(0, true),
        Input::Button(0, false),
        Input::Wheel(-120, true),
        Input::Key(0x41, true),
        Input::Key(0x41, false),
        Input::Text(text),
    ] {
        assert_eq!(inputs.recv_timeout(TIMEOUT).unwrap(), expected);
    }
    end(&controller);
    let deadline = Instant::now() + TIMEOUT;
    while let Ok(event) = events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if matches!(event, NetEvent::Disconnected(_)) {
            return;
        }
    }
    panic!("desktop client did not observe session disconnect");
}

#[test]
fn mac_host_accepts_existing_lan_controller_and_stops_active_session() {
    let listener = Listener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let (inputs, received) = mpsc::channel();
    let changed = Arc::new(AtomicBool::new(false));
    let captures = Arc::new(AtomicU32::new(0));
    let captured = Arc::clone(&captures);
    let pixels_changed = Arc::clone(&changed);
    let host = Host::listen(listener, move || {
        captured.fetch_add(1, Ordering::Relaxed);
        Ok(TestDesktop {
            dimensions: (WIDTH, HEIGHT),
            inputs: inputs.clone(),
            changed: Arc::clone(&pixels_changed),
        })
    })
    .unwrap();
    let code = host.status().code.unwrap();

    let attempt = ConnectAttempt::default();
    let transport = QuicTransport::connect(&addr.to_string(), TIMEOUT, &attempt).unwrap();
    let mut conn = Conn::new(Box::new(transport)).unwrap();
    assert!(session::preview_host(&mut conn, true, TIMEOUT).is_ok());
    conn.shutdown();
    let transport = QuicTransport::connect(&addr.to_string(), TIMEOUT, &attempt).unwrap();
    let mut conn = Conn::new(Box::new(transport)).unwrap();
    assert!(session::authenticate_client(&mut conn, "wrong code", "wrong", true).is_err());
    conn.shutdown();

    assert_eq!(captures.load(Ordering::Relaxed), 0);
    check_controller(&code, TransportKind::Direct, received, changed, |_| {
        host.stop()
    });
    assert_eq!(captures.load(Ordering::Relaxed), 1);
}

#[test]
fn mac_host_streams_to_existing_controller_over_private_relay() {
    let key = relay::random_secret();
    let node = quic::relay::Service::start(0, key.clone()).unwrap();
    let address = format!("127.0.0.1:{}", node.port());
    let (inputs, received) = mpsc::channel();
    let changed = Arc::new(AtomicBool::new(false));
    let desktop = TestDesktop {
        dimensions: (WIDTH, HEIGHT),
        inputs,
        changed: Arc::clone(&changed),
    };
    let host = Host::register_relay(address, Some(key), || Ok(desktop)).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let code = loop {
        let status = host.status();
        if let Some(code) = status.code {
            break code;
        }
        assert!(
            !status.stopped && Instant::now() < deadline,
            "{:?}",
            status.error
        );
        thread::sleep(Duration::from_millis(15));
    };
    check_controller(
        &code,
        TransportKind::Relay,
        received,
        changed,
        |controller| controller.disconnect(),
    );
}

#[test]
fn mac_host_sends_raw_4k_frames_and_updates_over_existing_quic() {
    let listener = Listener::bind(("127.0.0.1", 0)).unwrap();
    let (inputs, _received) = mpsc::channel();
    let changed = Arc::new(AtomicBool::new(false));
    let desktop = Mutex::new(Some(TestDesktop {
        dimensions: (3840, 2160),
        inputs,
        changed: Arc::clone(&changed),
    }));
    let host = Host::listen(listener, move || {
        desktop
            .lock()
            .unwrap()
            .take()
            .ok_or("desktop was already used".into())
    })
    .unwrap();
    let (address, token) = client::parse_target(&host.status().code.unwrap()).unwrap();
    let attempt = ConnectAttempt::default();
    let transport = QuicTransport::connect(&address, TIMEOUT, &attempt).unwrap();
    let mut conn = Conn::new(Box::new(transport)).unwrap();
    session::authenticate_client(&mut conn, "raw 4K test", &token, true).unwrap();
    let info = conn.recv_timeout(TIMEOUT).unwrap().unwrap();
    assert_eq!(info.msg_type, MsgType::ScreenInfo as u16);
    let mut screen = Reader::new(&info.payload);
    assert_eq!(
        (
            screen.u16().unwrap(),
            screen.u16().unwrap(),
            screen.u8().unwrap()
        ),
        (3840, 2160, codec::FMT_BGRA)
    );
    let mut quality = Writer::new();
    quality.u32(75).u32(120);
    conn.send(&Frame::new(MsgType::SetQuality, 0, quality.finish()))
        .unwrap();
    let (reader, _writer) = conn.into_split();
    let mut video = reader.video_receiver().unwrap();
    let mut receive = || {
        let start = Instant::now();
        loop {
            if let Some(packet) = video.try_recv() {
                return packet;
            }
            assert!(start.elapsed() < TIMEOUT, "raw 4K video timed out");
            thread::sleep(Duration::from_millis(2));
        }
    };

    let full = receive();
    assert!(full.begin.is_keyframe());
    assert_eq!(
        (full.begin.width, full.begin.height, full.begin.stride),
        (3840, 2160, 3840 * 4)
    );
    assert_eq!((full.begin.fmt, full.begin.comp), (codec::FMT_BGRA, 0));
    assert_eq!(full.payload().len(), 3840 * 2160 * 4);
    assert!(full
        .payload()
        .chunks_exact(4)
        .all(|pixel| pixel == ORIGINAL_PIXEL));
    drop(full);

    changed.store(true, Ordering::Release);
    let update = receive();
    assert_eq!(
        (update.begin.mode, update.begin.comp),
        (FrameMode::Tiles as u8, 0)
    );
    assert_eq!(update.tiles.len(), 1);
    let tile = &update.tiles[0];
    assert_eq!((tile.x, tile.y, tile.w, tile.h), (0, 0, 64, 64));
    assert_eq!(update.payload().len(), 64 * 64 * 4);
    assert_eq!(&update.payload()[..4], &CHANGED_PIXEL);
    assert!(update.payload()[4..]
        .chunks_exact(4)
        .all(|pixel| pixel == ORIGINAL_PIXEL));
    host.stop();
}

#[test]
#[ignore = "requires an unlocked desktop and a process granted Screen Recording and Accessibility"]
fn mac_host_streams_real_primary_display() {
    let listener = Listener::bind(("127.0.0.1", 0)).unwrap();
    let host = Host::listen(listener, native::Capture::start).unwrap();
    let (address, token) = client::parse_target(&host.status().code.unwrap()).unwrap();
    let (tx, events) = mpsc::channel();
    let _controller = client::start(address, token, true, tx);
    event(&events, |event| {
        matches!(event, NetEvent::ScreenInfo { w, h, monitor: 0, monitors: 1 }
        if (2..=u32::from(MAX_WIDTH)).contains(&w) && (2..=u32::from(MAX_HEIGHT)).contains(&h))
    });
    event(&events, |event| {
        matches!(event, NetEvent::Frame(frame)
        if frame.lock().unwrap().take().is_some_and(|frame| {
            frame.true_color && frame.data.len() == frame.stride * frame.height as usize
                && frame.data.chunks_exact(4).any(|pixel| pixel[3] != 0)
        }))
    });
    host.stop();
}

#[test]
fn mac_host_rejects_malformed_input_payloads() {
    assert!(matches!(
        decode_input(MsgType::MouseMove, Reader::new(&[0; 7])),
        Err(_)
    ));
    assert_eq!(
        decode_input(MsgType::MouseButton, Reader::new(&[5, 1])).unwrap(),
        None
    );
    assert_eq!(
        decode_input(MsgType::KeyEvent, Reader::new(&[0, 65, 0, 2])).unwrap(),
        None
    );
    assert_eq!(
        decode_input(MsgType::KeyEvent, Reader::new(&[1, 2, 0, 0, 0, 0, 0xd8])).unwrap(),
        None
    );
    assert_eq!(
        decode_input(MsgType::MouseWheel, Reader::new(&[120, 0])).unwrap(),
        Some(Input::Wheel(120, false))
    );
}

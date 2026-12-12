//! Opt-in macOS host for the existing encrypted QUIC desktop protocol.

mod native;
#[cfg(test)]
mod tests;

pub(crate) use native::{permissions, privacy_settings, Permission};

use crate::tr;
use rcremote::codec::{self, FrameBegin, FrameMode, TileDesc};
use rcremote::net::{Conn, ConnReader, ConnWriter};
use rcremote::proto::{Frame, MsgType, Reader, Writer};
use rcremote::quic::{self, Admission, Listener, QuicTransport};
use rcremote::transport::{ConnectAttempt, TransportKind};
use rcremote::{conncode, nat, relay, session, util};
use std::borrow::Cow;
use std::net::{IpAddr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const EPOCH: u32 = 1;
const MAX_WIDTH: u16 = 3840;
const MAX_HEIGHT: u16 = 2160;
const MAX_FPS: u32 = 120;
const DEFAULT_FPS: u32 = 30;
const POLL: Duration = Duration::from_millis(150);

#[derive(Clone, Default)]
pub(crate) struct Status {
    pub(crate) address: Option<SocketAddrV4>,
    pub(crate) code: Option<String>,
    pub(crate) connected: bool,
    pub(crate) stopped: bool,
    pub(crate) error: Option<String>,
}

pub(crate) struct Host {
    attempt: Arc<ConnectAttempt>,
    status: Arc<Mutex<Status>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Host {
    pub(crate) fn lan() -> Result<Self, String> {
        let ip = nat::local_ipv4().ok_or_else(|| {
            tr!(
                "未找到可用的 IPv4 局域网地址。",
                "No LAN IPv4 address is available.",
            )
            .to_string()
        })?;
        let listener = Listener::bind((ip, 0)).map_err(|e| e.to_string())?;
        Self::listen(listener, native::Capture::start)
    }

    fn listen<D: Desktop>(
        listener: Listener,
        capture: impl Fn() -> Result<D, String> + Send + 'static,
    ) -> Result<Self, String> {
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let IpAddr::V4(ip) = addr.ip() else {
            unreachable!()
        };
        let token = relay::random_secret();
        let status = Status {
            address: Some(SocketAddrV4::new(ip, addr.port())),
            code: Some(conncode::encode(&ip.to_string(), addr.port(), &token)),
            ..Status::default()
        };
        Self::spawn(status, move |attempt, shared| {
            let token = Mutex::new(token);
            while !attempt.is_cancelled() {
                let Some(incoming) = listener.accept(POLL) else {
                    continue;
                };
                if let Ok((transport, Admission::Code)) = incoming.establish(TransportKind::Direct)
                {
                    let result = accept(transport, &token, attempt, shared, &capture);
                    attempt.finish();
                    match result {
                        Ok(SessionEnd::Finished) => {
                            update(shared, |status| status.connected = false)
                        }
                        Ok(SessionEnd::Preview) => {}
                        Err(error) => {
                            if shared.lock().unwrap().connected && !attempt.is_cancelled() {
                                return Err(error);
                            }
                        }
                    }
                }
            }
            Ok(())
        })
    }

    pub(crate) fn relay(input: &str) -> Result<Self, String> {
        let (address, key) = if relay::is_invitation(input) {
            let (address, key) = relay::parse_invitation(input)?;
            (address, Some(key))
        } else {
            (input.to_owned(), None)
        };
        Self::register_relay(address, key, native::Capture::start)
    }

    fn register_relay<D: Desktop>(
        address: String,
        key: Option<String>,
        capture: impl FnOnce() -> Result<D, String> + Send + 'static,
    ) -> Result<Self, String> {
        relay::validate_address(&address)?;
        Self::spawn(Status::default(), move |attempt, shared| {
            let room = relay::random_secret();
            let token = relay::random_secret();
            let invitation = format!("rcr-relay://{address}/{room}/{token}");
            let transport = quic::relay::connect(
                &address,
                &room,
                key.as_deref(),
                true,
                attempt,
                Duration::from_secs(15),
                |_| update(shared, |status| status.code = Some(invitation)),
            )?;
            accept(transport, &Mutex::new(token), attempt, shared, capture)?;
            Ok(())
        })
    }

    fn spawn(
        status: Status,
        run: impl FnOnce(&ConnectAttempt, &Mutex<Status>) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        let status = Arc::new(Mutex::new(status));
        let attempt = Arc::new(ConnectAttempt::default());
        let shared = Arc::clone(&status);
        let worker_attempt = Arc::clone(&attempt);
        let worker = thread::Builder::new()
            .name("rcr-macos-host".into())
            .spawn(move || {
                let result = run(&worker_attempt, &shared);
                worker_attempt.cancel();
                update(&shared, |status| {
                    status.connected = false;
                    status.code = None;
                    status.stopped = true;
                    status.error = result.err();
                });
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            attempt,
            status,
            worker: Some(worker),
        })
    }

    pub(crate) fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub(crate) fn stop(&self) {
        self.attempt.cancel();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
        // Give an active Quartz session time to release held keys and buttons.
        let status = self.status();
        if status.connected || status.stopped {
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

fn update(shared: &Mutex<Status>, edit: impl FnOnce(&mut Status)) {
    edit(&mut shared.lock().unwrap());
    crate::gui::wake();
}

enum SessionEnd {
    Preview,
    Finished,
}

fn accept<D: Desktop>(
    transport: QuicTransport,
    token: &Mutex<String>,
    attempt: &ConnectAttempt,
    shared: &Mutex<Status>,
    capture: impl FnOnce() -> Result<D, String>,
) -> Result<SessionEnd, String> {
    transport.bind_attempt(attempt).map_err(|e| e.to_string())?;
    let mut conn = Conn::new(Box::new(transport)).map_err(|e| e.to_string())?;
    match session::authenticate_host(&mut conn, token, true) {
        Ok(None) => return Ok(SessionEnd::Preview),
        Err(error) => return Err(error),
        Ok(Some(_)) => {}
    }
    if attempt.is_cancelled() {
        conn.shutdown();
        return Ok(SessionEnd::Finished);
    }
    update(shared, |status| status.connected = true);
    let desktop = match capture() {
        Ok(desktop) => desktop,
        Err(error) => {
            conn.shutdown();
            return Err(error);
        }
    };
    stream(conn, desktop, attempt)?;
    Ok(SessionEnd::Finished)
}

trait Desktop {
    type Input: InputSink;

    fn dimensions(&self) -> (u16, u16);
    fn input(&self) -> Self::Input;
    /// The tightly packed BGRA destination always matches dimensions().
    fn read(&mut self, pixels: &mut [u8]) -> Result<bool, String>;
}

trait InputSink: Send {
    fn send(&mut self, input: Input);
}

#[derive(Debug, PartialEq, Eq)]
enum Input {
    Move(i32, i32),
    Button(u8, bool),
    Wheel(i16, bool),
    Key(u16, bool),
    Text(Vec<u16>),
}

fn stream(
    mut conn: Conn,
    mut desktop: impl Desktop,
    attempt: &ConnectAttempt,
) -> Result<(), String> {
    let (width, height) = desktop.dimensions();
    let mut screen = Writer::new();
    screen
        .u16(width)
        .u16(height)
        .u8(codec::FMT_BGRA)
        .u16(0)
        .u8(1)
        .str("Mac primary display")
        .i32(0)
        .i32(0)
        .i32(i32::from(width))
        .i32(i32::from(height))
        .u8(1)
        .i32(0)
        .i32(0);
    if conn
        .send(&Frame::new(MsgType::ScreenInfo, EPOCH, screen.finish()))
        .is_err()
    {
        conn.shutdown();
        return Ok(());
    }

    let (reader, writer) = conn.into_split();
    let video = writer.video_sender().ok_or("QUIC video is unavailable")?;
    let writer = Mutex::new(writer);
    let stream = VideoStream { width, height };
    let state = Controls::default();
    let input = desktop.input();
    thread::scope(|scope| {
        let controls = scope.spawn(|| receive_controls(reader, &writer, &state, attempt, input));
        let result = stream.run(&video, &mut desktop, &state, attempt);
        state.done.store(true, Ordering::Release);
        writer.lock().unwrap().shutdown();
        let _ = controls.join();
        result
    })
}

struct Controls {
    done: AtomicBool,
    keyframe: AtomicBool,
    fps: AtomicU32,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            done: AtomicBool::new(false),
            keyframe: AtomicBool::new(true),
            fps: AtomicU32::new(DEFAULT_FPS),
        }
    }
}

fn receive_controls(
    mut reader: ConnReader,
    writer: &Mutex<ConnWriter>,
    state: &Controls,
    attempt: &ConnectAttempt,
    mut input: impl InputSink,
) {
    let mut last = Instant::now();
    while !state.done.load(Ordering::Acquire) && !attempt.is_cancelled() {
        let frame = match reader.recv() {
            Ok(Some(frame)) => frame,
            Ok(None) if last.elapsed() < Duration::from_secs(35) => continue,
            _ => break,
        };
        last = Instant::now();
        if state.done.load(Ordering::Acquire) || attempt.is_cancelled() {
            break;
        }
        let mut payload = Reader::new(&frame.payload);
        match MsgType::from_u16(frame.msg_type) {
            Some(MsgType::Ping) => {
                let mut pong = Writer::new();
                pong.u64(util::now_ms());
                if writer
                    .lock()
                    .unwrap()
                    .send(&Frame::new(MsgType::Pong, frame.seq, pong.finish()))
                    .is_err()
                {
                    break;
                }
            }
            Some(MsgType::RequestKeyFrame) => state.keyframe.store(true, Ordering::Release),
            Some(MsgType::SetQuality) => {
                if payload.u32().is_ok() {
                    state.fps.store(
                        payload.u32().unwrap_or(DEFAULT_FPS).clamp(1, MAX_FPS),
                        Ordering::Relaxed,
                    );
                }
            }
            Some(MsgType::AudioMode) if frame.payload == [1] => {
                let _ = writer.lock().unwrap().send(&Frame::new(
                    MsgType::AudioMode,
                    frame.seq,
                    vec![0],
                ));
            }
            Some(MsgType::Disconnect) => break,
            Some(kind) => {
                if let Ok(Some(command)) = decode_input(kind, payload) {
                    input.send(command);
                }
            }
            None => {}
        }
    }
    state.done.store(true, Ordering::Release);
}

fn decode_input(kind: MsgType, mut payload: Reader<'_>) -> Result<Option<Input>, String> {
    let input = match kind {
        MsgType::MouseMove => Input::Move(payload.i32()?, payload.i32()?),
        MsgType::MouseButton => {
            let (button, down) = (payload.u8()?, payload.u8()?);
            if button > 4 || down > 1 {
                return Ok(None);
            }
            Input::Button(button, down == 1)
        }
        MsgType::MouseWheel => {
            let delta = payload.i16()?;
            let horizontal = match payload.remaining() {
                0 => false,
                _ => match payload.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Ok(None),
                },
            };
            Input::Wheel(delta, horizontal)
        }
        MsgType::KeyEvent => match payload.u8()? {
            0 => {
                let (key, down) = (payload.u16()?, payload.u8()?);
                if down > 1 {
                    return Ok(None);
                }
                Input::Key(key, down == 1)
            }
            1 => {
                let length = payload.u32()? as usize;
                if length == 0 || length % 2 != 0 || length > 16_384 {
                    return Ok(None);
                }
                let units = payload
                    .take(length)?
                    .chunks_exact(2)
                    .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
                    .collect::<Vec<_>>();
                if char::decode_utf16(units.iter().copied()).any(|unit| unit.is_err()) {
                    return Ok(None);
                }
                Input::Text(units)
            }
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    Ok((payload.remaining() == 0).then_some(input))
}

struct VideoStream {
    width: u16,
    height: u16,
}

struct Update<'a> {
    begin: FrameBegin,
    tiles: Vec<TileDesc>,
    payload: Cow<'a, [u8]>,
}

impl VideoStream {
    fn run(
        &self,
        video: &quic::video::Sender,
        desktop: &mut impl Desktop,
        state: &Controls,
        attempt: &ConnectAttempt,
    ) -> Result<(), String> {
        let size = usize::from(self.width) * usize::from(self.height) * 4;
        let mut pixels = vec![0; size];
        let mut previous = vec![0; size];
        let mut pending = false;
        let mut last_attempt = None::<Instant>;
        let started = Instant::now();
        let mut frame_id = 1u32;
        while !state.done.load(Ordering::Acquire) && !attempt.is_cancelled() {
            let interval = Duration::from_secs(1) / state.fps.load(Ordering::Relaxed);
            if let Some(wait) = last_attempt.and_then(|time| interval.checked_sub(time.elapsed())) {
                // The capture callback keeps only the newest buffer while we wait.
                thread::sleep(wait.min(POLL));
                continue;
            }
            pending |= desktop.read(&mut pixels)?;
            if !pending && last_attempt.is_none() {
                if started.elapsed() > Duration::from_secs(5) {
                    return Err(tr!(
                        "未收到 Mac 屏幕画面。",
                        "No frames arrived from the Mac display."
                    )
                    .into());
                }
                continue;
            }

            let requested_key = state.keyframe.swap(false, Ordering::AcqRel);
            let recovery = video.needs_keyframe() || requested_key;
            if !pending && !recovery {
                continue;
            }
            let current = if pending { &pixels } else { &previous };
            let Some(update) = self.frame(frame_id, &previous, current, recovery) else {
                pending = false;
                continue;
            };
            if state.done.load(Ordering::Acquire) || attempt.is_cancelled() {
                break;
            }

            last_attempt = Some(Instant::now());
            // Allow large raw frames to traverse slower links without exceeding
            // the receiver's existing 15-second per-stream read deadline.
            let budget = Duration::from_millis(750 + (update.payload.len() as u64).div_ceil(2500));
            let result = match update.payload {
                Cow::Borrowed(bytes) => {
                    video.send(EPOCH, &update.begin, &update.tiles, bytes, budget, recovery)
                }
                Cow::Owned(bytes) => {
                    video.send_owned(EPOCH, &update.begin, &update.tiles, bytes, budget, recovery)
                }
            };
            let Ok(report) = result else { break };
            frame_id = frame_id.wrapping_add(1);
            if report.delivered {
                if pending {
                    std::mem::swap(&mut previous, &mut pixels);
                    pending = false;
                }
            } else {
                state.keyframe.store(true, Ordering::Release);
            }
        }
        Ok(())
    }

    fn frame<'a>(
        &self,
        frame_id: u32,
        previous: &[u8],
        pixels: &'a [u8],
        force_key: bool,
    ) -> Option<Update<'a>> {
        let (width, height) = (usize::from(self.width), usize::from(self.height));
        let stride = width * 4;
        let dirty = if force_key {
            Vec::new()
        } else {
            codec::detect_dirty_tiles(previous, pixels, stride, width, height, codec::TILE)
        };
        if !force_key && dirty.is_empty() {
            return None;
        }
        let dirty_bytes = dirty.iter().map(|&(_, _, w, h)| w * h * 4).sum();
        let full = force_key
            || quic::video::wire_bytes(dirty.len(), dirty_bytes)
                >= quic::video::wire_bytes(0, pixels.len());
        let mut tiles = Vec::new();
        let payload = if full {
            Cow::Borrowed(pixels)
        } else {
            tiles.reserve(dirty.len());
            let mut raw = Vec::with_capacity(dirty_bytes);
            for (x, y, w, h) in dirty {
                let row_bytes = w * 4;
                tiles.push(TileDesc {
                    x: x as u16,
                    y: y as u16,
                    w: w as u16,
                    h: h as u16,
                    off: raw.len() as u32,
                    len: (row_bytes * h) as u32,
                });
                for row in y..y + h {
                    let start = row * stride + x * 4;
                    raw.extend_from_slice(&pixels[start..start + row_bytes]);
                }
            }
            Cow::Owned(raw)
        };
        let begin = FrameBegin {
            frame_id,
            width: self.width,
            height: self.height,
            stride: stride as u32,
            fmt: codec::FMT_BGRA,
            chunks: 1,
            comp: 0,
            crc: util::crc32(&payload),
            monitor: 0,
            ts_ms: util::now_ms(),
            mode: if full {
                FrameMode::Full
            } else {
                FrameMode::Tiles
            } as u8,
            tile: codec::TILE as u16,
            tile_count: tiles.len() as u16,
        };
        Some(Update {
            begin,
            tiles,
            payload,
        })
    }
}

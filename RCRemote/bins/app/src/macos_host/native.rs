use super::{Desktop, Input, InputSink, MAX_FPS, MAX_HEIGHT, MAX_WIDTH};
use crate::tr;
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Display {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    pixels_wide: u16,
    pixels_high: u16,
}

impl Display {
    fn point(self, x: i32, y: i32) -> (f64, f64) {
        let map = |position: i32, pixels: u16, size: f64| {
            let pixel = position.clamp(0, i32::from(pixels) - 1);
            ((f64::from(pixel) + 0.5) * size / f64::from(pixels)).min(size - 1.0)
        };
        (
            self.x + map(x, self.pixels_wide, self.width),
            self.y + map(y, self.pixels_high, self.height),
        )
    }
}

extern "C" {
    fn rcr_macos_host_permissions(request: bool) -> i32;
    fn rcr_macos_privacy_settings(input: bool);
    fn rcr_macos_capture_start(
        display: *mut Display,
        max_width: u16,
        max_height: u16,
        max_fps: u32,
    ) -> *mut c_void;
    fn rcr_macos_capture_read(
        handle: *mut c_void,
        pixels: *mut u8,
        width: usize,
        height: usize,
    ) -> i32;
    fn rcr_macos_capture_stop(handle: *mut c_void);
    fn rcr_macos_key(key: u16, down: bool, repeat: bool, modifiers: u8);
    fn rcr_macos_text(text: *const u16, length: usize);
    fn rcr_macos_mouse(x: f64, y: f64, button: u8, action: u8, clicks: u8, modifiers: u8);
    fn rcr_macos_scroll(amount: i16, horizontal: bool, modifiers: u8);
    fn rcr_macos_double_click_interval() -> f64;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Permission {
    SystemVersion,
    Screen,
    Input,
}

impl Permission {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::SystemVersion => tr!("Mac 被控需要 macOS 12.3 或更新版本。", "Hosting requires macOS 12.3 or later."),
            Self::Screen => tr!(
                "请在系统设置中为 RCRemote 开启屏幕录制权限。授权后如系统要求，请重新打开应用。",
                "Allow Screen Recording for RCRemote in System Settings. Reopen the app if prompted.",
            ),
            Self::Input => tr!(
                "请在系统设置中为 RCRemote 开启辅助功能权限。",
                "Allow Accessibility access for RCRemote in System Settings.",
            ),
        }
    }
}

pub(crate) fn permissions(request: bool) -> Result<(), Permission> {
    match unsafe { rcr_macos_host_permissions(request) } {
        0 => Ok(()),
        2 => Err(Permission::Screen),
        3 => Err(Permission::Input),
        _ => Err(Permission::SystemVersion),
    }
}

pub(crate) fn privacy_settings(permission: Permission) {
    if permission != Permission::SystemVersion {
        unsafe { rcr_macos_privacy_settings(permission == Permission::Input) };
    }
}

pub(super) struct Capture {
    handle: NonNull<c_void>,
    display: Display,
}

impl Capture {
    pub(super) fn start() -> Result<Self, String> {
        permissions(false).map_err(|permission| permission.message())?;
        let mut display = Display::default();
        let handle = NonNull::new(unsafe {
            rcr_macos_capture_start(&mut display, MAX_WIDTH, MAX_HEIGHT, MAX_FPS)
        })
        .ok_or_else(|| {
            tr!(
                "无法开始采集 Mac 主显示器。",
                "Could not start capturing the Mac primary display."
            )
        })?;
        Ok(Self { handle, display })
    }
}

impl Desktop for Capture {
    type Input = QuartzInput;

    fn dimensions(&self) -> (u16, u16) {
        (self.display.pixels_wide, self.display.pixels_high)
    }

    fn input(&self) -> Self::Input {
        QuartzInput {
            display: self.display,
            pointer: None,
            buttons: [None; 5],
            last_click: None,
            keys: BTreeSet::new(),
            double_click: Duration::from_secs_f64(unsafe { rcr_macos_double_click_interval() }),
        }
    }

    fn read(&mut self, pixels: &mut [u8]) -> Result<bool, String> {
        let (width, height) = self.dimensions();
        assert_eq!(pixels.len(), usize::from(width) * usize::from(height) * 4);
        match unsafe {
            rcr_macos_capture_read(self.handle.as_ptr(), pixels.as_mut_ptr(), width.into(), height.into())
        } {
            1 => Ok(true),
            0 => Ok(false),
            _ => Err(tr!(
                "Mac 主显示器的采集已停止。请检查显示器和系统权限后重新共享。",
                "Capture of the Mac primary display stopped. Check the display and permissions, then share again.",
            ).into()),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe { rcr_macos_capture_stop(self.handle.as_ptr()) };
    }
}

struct Click {
    button: u8,
    count: u8,
    position: (f64, f64),
    when: Instant,
}

pub(super) struct QuartzInput {
    display: Display,
    pointer: Option<(f64, f64)>,
    buttons: [Option<u8>; 5],
    last_click: Option<Click>,
    keys: BTreeSet<u16>,
    double_click: Duration,
}

impl QuartzInput {
    fn modifiers(&self) -> u8 {
        self.keys
            .iter()
            .fold(0, |flags, &key| flags | modifier(key))
    }

    fn key(&mut self, key: u16, down: bool) {
        let Some(key) = quartz_key(key) else { return };
        let repeat = if down {
            !self.keys.insert(key)
        } else if self.keys.remove(&key) {
            false
        } else {
            return;
        };
        if !repeat || modifier(key) == 0 {
            unsafe { rcr_macos_key(key, down, repeat, self.modifiers()) };
        }
    }

    fn button(&mut self, button: u8, down: bool) {
        let Some((x, y)) = self.pointer else { return };
        let held = &mut self.buttons[usize::from(button)];
        let clicks = if down {
            if held.is_some() {
                return;
            }
            let count = self
                .last_click
                .as_ref()
                .filter(|last| {
                    last.button == button
                        && last.when.elapsed() <= self.double_click
                        && (last.position.0 - x).abs() <= 4.0
                        && (last.position.1 - y).abs() <= 4.0
                })
                .map_or(1, |last| if last.count >= 3 { 1 } else { last.count + 1 });
            self.last_click = Some(Click {
                button,
                count,
                position: (x, y),
                when: Instant::now(),
            });
            *held = Some(count);
            count
        } else if let Some(clicks) = held.take() {
            clicks
        } else {
            return;
        };
        unsafe { rcr_macos_mouse(x, y, button, u8::from(!down), clicks, self.modifiers()) };
    }

    fn motion(&mut self, x: i32, y: i32) {
        let (x, y) = self.display.point(x, y);
        self.pointer = Some((x, y));
        let modifiers = self.modifiers();
        if self.buttons.iter().all(Option::is_none) {
            unsafe { rcr_macos_mouse(x, y, 0, 3, 0, modifiers) };
            return;
        }
        for (button, &held) in self.buttons.iter().enumerate() {
            if let Some(clicks) = held {
                unsafe { rcr_macos_mouse(x, y, button as u8, 2, clicks, modifiers) };
            }
        }
    }
}

impl InputSink for QuartzInput {
    fn send(&mut self, input: Input) {
        match input {
            Input::Move(x, y) => self.motion(x, y),
            Input::Button(button, down) => self.button(button, down),
            Input::Wheel(delta, horizontal) => unsafe {
                rcr_macos_scroll(delta, horizontal, self.modifiers())
            },
            Input::Key(key, down) => self.key(key, down),
            Input::Text(text) => {
                // Post complete UTF-16 characters in chunks accepted by Quartz.
                let mut start = 0;
                while start < text.len() {
                    let mut end = (start + 20).min(text.len());
                    if end < text.len() && (0xd800..=0xdbff).contains(&text[end - 1]) {
                        end -= 1;
                    }
                    let chunk = &text[start..end];
                    unsafe { rcr_macos_text(chunk.as_ptr(), chunk.len()) };
                    start = end;
                }
            }
        }
    }
}

impl Drop for QuartzInput {
    fn drop(&mut self) {
        for button in 0..self.buttons.len() {
            self.button(button as u8, false);
        }
        while let Some(key) = self.keys.pop_first() {
            unsafe { rcr_macos_key(key, false, false, self.modifiers()) };
        }
    }
}

fn modifier(key: u16) -> u8 {
    match key {
        0x38 | 0x3c => 1, // Shift
        0x3b | 0x3e => 2, // Control
        0x3a | 0x3d => 4, // Option
        0x36 | 0x37 => 8, // Command
        _ => 0,
    }
}

/// The controller sends Windows virtual keys. These are the corresponding
/// Quartz ANSI hardware codes (Carbon HIToolbox/Events.h).
fn quartz_key(vk: u16) -> Option<u16> {
    const LETTERS: [u16; 26] = [
        0x00, 0x0b, 0x08, 0x02, 0x0e, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2e, 0x2d, 0x1f,
        0x23, 0x0c, 0x0f, 0x01, 0x11, 0x20, 0x09, 0x0d, 0x07, 0x10, 0x06,
    ];
    const DIGITS: [u16; 10] = [0x1d, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1a, 0x1c, 0x19];
    const FUNCTIONS: [u16; 20] = [
        0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f, 0x69, 0x6b, 0x71,
        0x6a, 0x40, 0x4f, 0x50, 0x5a,
    ];
    const KEYPAD: [u16; 10] = [0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5b, 0x5c];
    Some(match vk {
        0x30..=0x39 => DIGITS[usize::from(vk - 0x30)],
        0x41..=0x5a => LETTERS[usize::from(vk - 0x41)],
        0x60..=0x69 => KEYPAD[usize::from(vk - 0x60)],
        0x70..=0x83 => FUNCTIONS[usize::from(vk - 0x70)],
        0x08 => 0x33,
        0x09 => 0x30,
        0x0d => 0x24,
        0x10 | 0xa0 => 0x38,
        // Shared Ctrl shortcuts (including copy/paste from the controller) are
        // Command shortcuts on Mac. Explicit left/right Control stays Control.
        0x11 | 0x5b => 0x37,
        0x5c => 0x36,
        0x12 | 0xa4 => 0x3a,
        0xa1 => 0x3c,
        0xa2 => 0x3b,
        0xa3 => 0x3e,
        0xa5 => 0x3d,
        0x14 => 0x39,
        0x1b => 0x35,
        0x20 => 0x31,
        0x21 => 0x74,
        0x22 => 0x79,
        0x23 => 0x77,
        0x24 => 0x73,
        0x25 => 0x7b,
        0x26 => 0x7e,
        0x27 => 0x7c,
        0x28 => 0x7d,
        0x2d => 0x72,
        0x2e => 0x75,
        0x6a => 0x43,
        0x6b => 0x45,
        0x6d => 0x4e,
        0x6e => 0x41,
        0x6f => 0x4b,
        0xba => 0x29,
        0xbb => 0x18,
        0xbc => 0x2b,
        0xbd => 0x1b,
        0xbe => 0x2f,
        0xbf => 0x2c,
        0xc0 => 0x32,
        0xdb => 0x21,
        0xdc => 0x2a,
        0xdd => 0x1e,
        0xde => 0x27,
        0xe2 => 0x0a,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_scaled_retina_frame_into_global_display_points() {
        let display = Display {
            x: -100.0,
            y: 40.0,
            width: 200.0,
            height: 100.0,
            pixels_wide: 400,
            pixels_high: 200,
        };
        assert_eq!(display.point(0, 0), (-99.75, 40.25));
        assert_eq!(display.point(200, 100), (0.25, 90.25));
        assert_eq!(display.point(i32::MAX, i32::MIN), (99.0, 40.25));
    }

    #[test]
    fn maps_wire_keys_and_modifier_roles() {
        assert_eq!(quartz_key(u16::from(b'A')), Some(0x00));
        assert_eq!(quartz_key(u16::from(b'Z')), Some(0x06));
        assert_eq!(quartz_key(0x27), Some(0x7c));
        assert_eq!(quartz_key(0x7b), Some(0x6f));
        assert_eq!(quartz_key(0x11).map(modifier), Some(8));
        assert_eq!(quartz_key(0xa2).map(modifier), Some(2));
        assert_eq!(quartz_key(u16::MAX), None);
    }
}

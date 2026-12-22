//! Controllers -> TV remote key codes. DualShock 4 and DualSense are read as raw HID because
//! over Bluetooth they often sit in an extended report mode that generic gamepad APIs cannot
//! parse. Xbox-compatible pads go through XInput.

use hidapi::{BusType, HidApi, HidDevice};
use std::{
    ffi::CString,
    sync::mpsc::Receiver,
    thread::sleep,
    time::{Duration, Instant},
};
use windows::Win32::UI::{
    Input::XboxController::{XINPUT_STATE, XINPUT_VIBRATION, XInputGetState, XInputSetState},
    WindowsAndMessaging::GetForegroundWindow,
};

const SONY: u16 = 0x054c;
const DUALSHOCK4: [u16; 3] = [0x05c4, 0x09cc, 0x0ba0];
const DUALSENSE: [u16; 2] = [0x0ce6, 0x0df2];

const PRESS: f32 = 0.55;
const RELEASE: f32 = 0.30;
const REPEAT_DELAY: u64 = 350;
const REPEAT_INTERVAL: u64 = 100;

/// Not a TV key: the page shim turns it into play (415) or pause (19).
const PLAY_PAUSE: u16 = 179;
/// Also ours: these two mean something else while the on-screen keyboard is open.
const SQUARE_KEY: u16 = 1001;
const TRIANGLE_KEY: u16 = 1002;

const UP: u16 = 1;
const DOWN: u16 = 1 << 1;
const LEFT: u16 = 1 << 2;
const RIGHT: u16 = 1 << 3;
const SELECT: u16 = 1 << 4;
const BACK: u16 = 1 << 5;
const TOGGLE: u16 = 1 << 6;
const PREV: u16 = 1 << 7;
const NEXT: u16 = 1 << 8;
const REWIND: u16 = 1 << 9;
const FORWARD: u16 = 1 << 10;
const SQUARE: u16 = 1 << 11;
const TRIANGLE: u16 = 1 << 12;
const VERTICAL: u16 = UP | DOWN;
const HORIZONTAL: u16 = LEFT | RIGHT;
const REPEATS: u16 = VERTICAL | HORIZONTAL | REWIND | FORWARD | SQUARE;

/// Key code for each bit above, as bound by Spotify's VIDAA build.
const CODES: [u16; 13] = [38, 40, 37, 39, 13, 8, PLAY_PAUSE, 34, 33, 412, 417, SQUARE_KEY, TRIANGLE_KEY];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edge {
    Down,
    Repeat,
    Up,
}

/// A short pulse the player feels.
#[derive(Debug, Clone, Copy)]
pub enum Rumble {
    /// Focus moved.
    Move,
    /// A button did something.
    Press,
    /// Focus had nowhere to go.
    Edge,
}

impl Rumble {
    /// Heavy motor, light motor, milliseconds.
    fn pulse(self) -> (u8, u8, u64) {
        match self {
            Rumble::Move => (0, 70, 20),
            Rumble::Press => (40, 130, 35),
            Rumble::Edge => (120, 0, 50),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Sample {
    buttons: u16,
    x: f32,
    y: f32,
}

fn pick(map: &[(u16, u16)], raw: u16) -> u16 {
    map.iter().filter(|(bit, _)| raw & bit != 0).fold(0, |acc, (_, key)| acc | key)
}

fn parse_sony(product: u16, bluetooth: bool, report: &[u8]) -> Option<Sample> {
    let (stick, buttons) = match (*report.first()?, DUALSENSE.contains(&product), bluetooth) {
        (0x01, true, false) => (1, 8),
        (0x31, true, true) => (2, 9),
        (0x11, false, true) => (3, 7),
        // DualShock 4 over USB, and either pad in basic Bluetooth mode.
        (0x01, ..) => (1, 5),
        _ => return None,
    };
    let stick = report.get(stick..stick + 2)?;
    let raw = report.get(buttons..buttons + 2)?;
    let axis = |v: u8| (v as f32 - 127.5) / 127.5;
    let dpad = [UP, UP | RIGHT, RIGHT, DOWN | RIGHT, DOWN, DOWN | LEFT, LEFT, UP | LEFT];
    let map = [
        (0x10, SQUARE),
        (0x20, SELECT), // Cross
        (0x40, BACK),   // Circle
        (0x80, TRIANGLE),
        (0x0100, PREV),
        (0x0200, NEXT),
        (0x0400, REWIND),
        (0x0800, FORWARD),
        (0x2000, TOGGLE), // Options
    ];
    Some(Sample {
        buttons: dpad.get((raw[0] & 0x0f) as usize).unwrap_or(&0)
            | pick(&map, u16::from_le_bytes([raw[0], raw[1]])),
        x: axis(stick[0]),
        y: axis(stick[1]),
    })
}

fn crc32(bytes: impl Iterator<Item = u8>) -> u32 {
    !bytes.fold(!0, |crc, byte| {
        (0..8).fold(crc ^ byte as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 })
    })
}

/// Output report that only sets the motors; lights and triggers keep their state.
fn rumble_report(product: u16, bluetooth: bool, sequence: u8, heavy: u8, light: u8) -> Vec<u8> {
    let (mut report, motors) = match (DUALSENSE.contains(&product), bluetooth) {
        (true, false) => (vec![0x02, 0x03], 3),
        (true, true) => (vec![0x31, sequence << 4, 0x10, 0x03], 5),
        (false, false) => (vec![0x05, 0x01], 4),
        (false, true) => (vec![0x11, 0xc0, 0x00, 0x01], 6),
    };
    report.resize(if bluetooth { 78 } else if report[0] == 0x02 { 48 } else { 32 }, 0);
    report[motors] = light;
    report[motors + 1] = heavy;
    if bluetooth {
        // Sony pads ignore Bluetooth reports without this checksum; 0xa2 is the HID header.
        let crc = crc32(std::iter::once(0xa2).chain(report[..74].iter().copied()));
        report[74..].copy_from_slice(&crc.to_le_bytes());
    }
    report
}

fn read_xinput(slot: u32) -> Option<Sample> {
    let mut state = XINPUT_STATE::default();
    if unsafe { XInputGetState(slot, &mut state) } != 0 {
        return None;
    }
    let pad = state.Gamepad;
    let map = [
        (0x0001, UP),
        (0x0002, DOWN),
        (0x0004, LEFT),
        (0x0008, RIGHT),
        (0x0010, TOGGLE), // Menu
        (0x0100, PREV),
        (0x0200, NEXT),
        (0x1000, SELECT), // A
        (0x2000, BACK),   // B
        (0x4000, SQUARE), // X
        (0x8000, TRIANGLE), // Y
    ];
    let mut buttons = pick(&map, pad.wButtons.0);
    if pad.bLeftTrigger > 127 {
        buttons |= REWIND;
    }
    if pad.bRightTrigger > 127 {
        buttons |= FORWARD;
    }
    Some(Sample {
        buttons,
        x: pad.sThumbLX as f32 / 32768.0,
        y: -(pad.sThumbLY as f32) / 32768.0,
    })
}

/// Turns one pad's samples into the set of keys it is holding.
#[derive(Default)]
struct Filter {
    /// Held controls are ignored until the pad has been seen at rest once.
    armed: bool,
    stick: u16,
    direction: u16,
}

impl Filter {
    fn wanted(&mut self, s: Sample) -> u16 {
        if !self.armed {
            self.armed = s.buttons == 0 && s.x.abs() <= RELEASE && s.y.abs() <= RELEASE;
            return 0;
        }
        let axis = |v: f32, negative: u16, positive: u16| {
            let key = if v < 0.0 { negative } else { positive };
            let limit = if self.stick & key != 0 { RELEASE } else { PRESS };
            if v.abs() > limit { key } else { 0 }
        };
        // Dominant axis only, so a sloppy push does not jump across two focus regions.
        self.stick = if s.x.abs() > s.y.abs() { axis(s.x, LEFT, RIGHT) } else { axis(s.y, UP, DOWN) };

        let mut direction = s.buttons & (VERTICAL | HORIZONTAL);
        if direction == 0 {
            direction = self.stick;
        }
        // A D-pad diagonal keeps the direction already held.
        if direction & VERTICAL != 0 && direction & HORIZONTAL != 0 {
            let kept = direction & self.direction;
            direction = if kept != 0 { kept } else { direction & VERTICAL };
        }
        self.direction = direction;
        s.buttons & !(VERTICAL | HORIZONTAL) | direction
    }
}

/// Turns the held key set into down / repeat / up edges.
#[derive(Default)]
struct Keys {
    held: u16,
    next: [u64; CODES.len()],
}

impl Keys {
    fn update(&mut self, wanted: u16, now: u64, mut emit: impl FnMut(u16, Edge)) {
        // Releases first, so changing direction never overlaps two keys.
        for (i, code) in CODES.iter().enumerate() {
            if self.held & !wanted & 1 << i != 0 {
                emit(*code, Edge::Up);
            }
        }
        for (i, code) in CODES.iter().enumerate() {
            let bit = 1 << i;
            if wanted & !self.held & bit != 0 {
                self.next[i] = now + REPEAT_DELAY;
                emit(*code, Edge::Down);
            } else if wanted & REPEATS & bit != 0 && now >= self.next[i] {
                self.next[i] = now + REPEAT_INTERVAL;
                emit(*code, Edge::Repeat);
            }
        }
        self.held = wanted;
    }
}

enum Source {
    Sony { device: HidDevice, path: CString, product: u16, bluetooth: bool },
    XInput(u32),
}

struct Pad {
    source: Source,
    filter: Filter,
    last: Option<Sample>,
    opened: Instant,
    /// When the current rumble has to stop.
    rumbling: Option<Instant>,
    sequence: u8,
}

impl Pad {
    fn new(source: Source) -> Self {
        Pad { source, filter: Filter::default(), last: None, opened: Instant::now(), rumbling: None, sequence: 0 }
    }

    fn motors(&mut self, heavy: u8, light: u8) {
        match &self.source {
            Source::XInput(slot) => {
                let level = |v: u8| v as u16 * 257;
                let motors = XINPUT_VIBRATION { wLeftMotorSpeed: level(heavy), wRightMotorSpeed: level(light) };
                unsafe { XInputSetState(*slot, &motors) };
            }
            Source::Sony { device, product, bluetooth, .. } => {
                self.sequence = (self.sequence + 1) & 0x0f;
                // Feedback only: a pad that refuses it still works as a remote.
                let _ = device.write(&rumble_report(*product, *bluetooth, self.sequence, heavy, light));
            }
        }
    }

    fn rumble(&mut self, rumble: Rumble) {
        let (heavy, light, ms) = rumble.pulse();
        self.motors(heavy, light);
        self.rumbling = Some(Instant::now() + Duration::from_millis(ms));
    }

    /// Keys held right now, or None once the pad is gone.
    fn poll(&mut self) -> Option<u16> {
        if self.rumbling.is_some_and(|end| Instant::now() >= end) {
            self.rumbling = None;
            self.motors(0, 0);
        }
        match &self.source {
            Source::XInput(slot) => self.last = Some(read_xinput(*slot)?),
            Source::Sony { device, product, bluetooth, .. } => {
                let mut report = [0; 128];
                // Drain the queue: these pads send up to 1000 reports a second.
                // Bounded so a flooding device cannot hold the loop.
                for _ in 0..64 {
                    let len = device.read_timeout(&mut report, 0).ok()?;
                    if len == 0 {
                        break;
                    }
                    self.last = parse_sony(*product, *bluetooth, &report[..len]).or(self.last);
                }
            }
        }
        match self.last {
            Some(sample) => Some(self.filter.wanted(sample)),
            None => {
                // Basic-mode pads only report changes, so silence means nothing is held.
                self.filter.armed |= self.opened.elapsed() > Duration::from_millis(100);
                Some(0)
            }
        }
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        if self.rumbling.is_some() {
            self.motors(0, 0);
        }
    }
}

fn rescan(hid: &mut Option<HidApi>, pads: &mut Vec<Pad>) {
    if hid.is_none() {
        HidApi::disable_device_discovery();
        *hid = HidApi::new().ok();
    }
    if let Some(hid) = hid {
        let _ = hid.reset_devices();
        let _ = hid.add_devices(SONY, 0);
        for info in hid.device_list() {
            let product = info.product_id();
            let known = pads
                .iter()
                .any(|p| matches!(&p.source, Source::Sony { path, .. } if path.as_c_str() == info.path()));
            let gamepad = info.usage_page() == 1 && info.usage() == 5;
            if known || !gamepad || !(DUALSHOCK4.contains(&product) || DUALSENSE.contains(&product)) {
                continue;
            }
            if let Ok(device) = info.open_device(hid) {
                pads.push(Pad::new(Source::Sony {
                    device,
                    path: info.path().to_owned(),
                    product,
                    bluetooth: matches!(info.bus_type(), BusType::Bluetooth),
                }));
            }
        }
    }
    for slot in 0..4 {
        let known = pads.iter().any(|p| matches!(p.source, Source::XInput(s) if s == slot));
        if !known && read_xinput(slot).is_some() {
            pads.push(Pad::new(Source::XInput(slot)));
        }
    }
}

/// Runs until the process exits. Controllers are only open while `window` is in the foreground.
pub fn run(window: isize, rumbles: Receiver<Rumble>, emit: impl Fn(u16, Edge)) {
    let start = Instant::now();
    let mut hid = None;
    let mut pads: Vec<Pad> = Vec::new();
    let mut keys = Keys::default();
    let mut next_scan = start;
    loop {
        let now = Instant::now();
        if unsafe { GetForegroundWindow() }.0 as isize != window {
            pads.clear();
            keys.update(0, 0, &emit);
            next_scan = now;
            sleep(Duration::from_millis(200));
            continue;
        }
        if now >= next_scan {
            rescan(&mut hid, &mut pads);
            next_scan = now + Duration::from_secs(2);
        }
        // Union of all pads: a remapper's virtual pad and the real one press a key once, not twice.
        let mut wanted = 0;
        pads.retain_mut(|pad| pad.poll().map(|held| wanted |= held).is_some());
        let mut rumble = rumbles.try_iter().last();
        keys.update(wanted, start.elapsed().as_millis() as u64, |code, edge| {
            // Directions are felt only once the page reports that focus really moved.
            if edge == Edge::Down && !(37..=40).contains(&code) {
                rumble = Some(Rumble::Press);
            }
            emit(code, edge);
        });
        if let Some(rumble) = rumble {
            pads.iter_mut().for_each(|pad| pad.rumble(rumble));
        }
        sleep(Duration::from_millis(if pads.is_empty() { 200 } else { 8 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: u8, stick: usize, buttons: usize, xy: [u8; 2], raw: [u8; 2]) -> [u8; 78] {
        let mut r = [0; 78];
        r[0] = id;
        r[stick..stick + 2].copy_from_slice(&xy);
        r[buttons..buttons + 2].copy_from_slice(&raw);
        r
    }

    #[test]
    fn every_sony_report_layout_parses() {
        for (product, bluetooth, id, stick, buttons) in [
            (0x0ce6, false, 0x01, 1, 8),
            (0x0ce6, true, 0x31, 2, 9),
            (0x0ce6, true, 0x01, 1, 5),
            (0x0df2, true, 0x31, 2, 9),
            (0x09cc, false, 0x01, 1, 5),
            (0x09cc, true, 0x01, 1, 5),
            (0x05c4, true, 0x11, 3, 7),
        ] {
            let parse = |xy, raw| parse_sony(product, bluetooth, &report(id, stick, buttons, xy, raw)).unwrap();
            let idle = parse([0x80, 0x7f], [0x08, 0]);
            assert_eq!(idle.buttons, 0);
            assert!(idle.x.abs() < 0.01 && idle.y.abs() < 0.01);
            assert_eq!(parse([0, 255], [0x28, 0]), Sample { buttons: SELECT, x: -1.0, y: 1.0 });
            assert_eq!(parse([0x80; 2], [0x48, 0x01]).buttons, BACK | PREV);
            assert_eq!(parse([0x80; 2], [0x12, 0x02]).buttons, RIGHT | SQUARE | NEXT);
            assert_eq!(parse([0x80; 2], [0x88, 0]).buttons, TRIANGLE);
            assert_eq!(parse([0x80; 2], [0x07, 0x2c]).buttons, UP | LEFT | TOGGLE | REWIND | FORWARD);
        }
    }

    #[test]
    fn a_real_dualsense_bluetooth_report_is_neutral() {
        let r = [0x31, 0x51, 0x81, 0x7f, 0x7f, 0x7a, 0, 0, 1, 8, 0, 0, 0, 0xc5, 0x53, 0x3a];
        let mut filter = Filter::default();
        filter.wanted(parse_sony(0x0ce6, true, &r).unwrap());
        assert!(filter.armed);
    }

    #[test]
    fn unknown_or_short_reports_are_ignored() {
        assert_eq!(parse_sony(0x0ce6, true, &[]), None);
        assert_eq!(parse_sony(0x0ce6, true, &[0x31, 0, 0]), None);
        assert_eq!(parse_sony(0x0ce6, true, &[0x99; 78]), None);
    }

    #[test]
    fn rumble_reports_match_each_pad() {
        assert_eq!(crc32(b"123456789".iter().copied()), 0xcbf4_3926);
        for (product, bluetooth, id, len, light) in
            [(0x0ce6, false, 0x02, 48, 3), (0x0ce6, true, 0x31, 78, 5), (0x09cc, false, 0x05, 32, 4), (0x09cc, true, 0x11, 78, 6)]
        {
            let r = rumble_report(product, bluetooth, 1, 9, 7);
            assert_eq!((r[0], r.len(), r[light], r[light + 1]), (id, len, 7, 9));
        }
    }

    fn held(buttons: u16) -> Sample {
        Sample { buttons, ..Default::default() }
    }
    fn stick(x: f32, y: f32) -> Sample {
        Sample { buttons: 0, x, y }
    }
    fn armed() -> Filter {
        Filter { armed: true, ..Default::default() }
    }

    #[test]
    fn a_control_held_at_connect_does_nothing_until_released() {
        let mut f = Filter::default();
        assert_eq!(f.wanted(held(SELECT)), 0);
        assert_eq!(f.wanted(stick(0.8, 0.0)), 0);
        assert_eq!(f.wanted(held(0)), 0);
        assert_eq!(f.wanted(held(SELECT)), SELECT);
    }

    #[test]
    fn stick_has_dead_zone_hysteresis_and_one_axis() {
        let mut f = armed();
        assert_eq!(f.wanted(stick(0.4, 0.0)), 0);
        assert_eq!(f.wanted(stick(0.8, -0.6)), RIGHT);
        assert_eq!(f.wanted(stick(0.4, 0.0)), RIGHT);
        assert_eq!(f.wanted(stick(-0.4, 0.0)), 0);
        assert_eq!(f.wanted(stick(0.0, -0.9)), UP);
    }

    #[test]
    fn dpad_diagonal_keeps_the_held_direction() {
        let mut f = armed();
        assert_eq!(f.wanted(held(RIGHT)), RIGHT);
        assert_eq!(f.wanted(held(UP | RIGHT)), RIGHT);
        assert_eq!(f.wanted(held(UP)), UP);
        assert_eq!(f.wanted(held(UP | RIGHT)), UP);
    }

    #[test]
    fn directions_repeat_without_bursts_and_buttons_do_not() {
        let mut keys = Keys::default();
        let mut log = Vec::new();
        for (wanted, now) in [(UP | SELECT, 0), (UP | SELECT, 349), (UP | SELECT, 350), (UP | SELECT, 449), (UP | SELECT, 5000), (LEFT, 5001), (0, 5002)] {
            keys.update(wanted, now, |code, edge| log.push((now, code, edge)));
        }
        use Edge::*;
        assert_eq!(
            log,
            [(0, 38, Down), (0, 13, Down), (350, 38, Repeat), (5000, 38, Repeat), (5001, 38, Up), (5001, 13, Up), (5001, 37, Down), (5002, 37, Up)]
        );
    }

    /// Needs a DualShock 4 or DualSense connected and left alone: `cargo test real_pad -- --ignored`
    #[test]
    #[ignore = "needs a controller"]
    fn real_pad_is_found_and_neutral() {
        let (mut hid, mut pads) = (None, Vec::new());
        let scan = Instant::now();
        rescan(&mut hid, &mut pads);
        println!("scan took {:?}, {} pad(s)", scan.elapsed(), pads.len());
        assert!(!pads.is_empty());
        sleep(Duration::from_millis(200));
        for pad in &mut pads {
            assert_eq!(pad.poll(), Some(0));
            println!("{:?} armed={}", pad.last, pad.filter.armed);
            assert!(pad.filter.armed);
            if let Source::Sony { device, product, bluetooth, .. } = &pad.source {
                device.write(&rumble_report(*product, *bluetooth, 0, 0, 0)).unwrap();
            }
            for rumble in [Rumble::Move, Rumble::Press, Rumble::Edge] {
                pad.rumble(rumble);
                sleep(Duration::from_millis(60));
                assert!(pad.poll().is_some());
                sleep(Duration::from_millis(400));
            }
        }
    }
}

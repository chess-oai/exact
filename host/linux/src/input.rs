//! Input: evdev, read directly — pointer motion, buttons, wheels, keys,
//! gamepads — with a US keymap for typing. No libinput (nothing to link), so no
//! pointer acceleration, touchpad gestures, or hotplug: the trades LLP 1015
//! §7 declares. A touchpad's finger moves the pointer by its travel.
//!
//! @ref LLP 1015 §6

#![allow(unsafe_code)]

use evdev::{
    AbsoluteAxisCode, Device, EventSummary, EventType, KeyCode, PropType, RelativeAxisCode,
    SynchronizationCode,
};
use exact_painted::presenter::PointerKind;
use std::{ops::Range, os::fd::AsRawFd, time::SystemTime};

mod pad;
pub use exact_painted::gamepad::Reading as PadReading;
pub use pad::MAX_PADS;

mod event;
pub use event::InputEvent;

mod keyboard;
pub(crate) use keyboard::{key, Keyboard};

/// Points per wheel notch — the browser's tick.
pub const LINE: f32 = 40.0;

/// How an absolute device's ABS_X and ABS_Y move the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Absolute {
    /// To the same fraction of the screen: a touch screen, a drawing
    /// tablet, a KVM's mouse.
    Screen(Screen),
    /// By the finger's travel: a touchpad.
    Pad(Glide),
}

/// evdev omits unchanged axes, even when a finger lands after a mouse click.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Screen {
    at: [i32; 2],
    ranges: [(i32, i32); 2],
    tool: (Option<PointerKind>, Option<PointerKind>),
    /// Non-`None` for evdev devices with `BTN_TOUCH`; `None` for KVM absolute mice.
    device: Option<u32>,
}

fn evdev_tool(code: u16) -> Option<PointerKind> {
    match code {
        // BTN_TOOL_PEN..=BTN_TOOL_AIRBRUSH, BTN_TOOL_FINGER/DOUBLETAP..=QUINTTAP, BTN_TOOL_MOUSE/LENS.
        0x140..=0x144 => Some(PointerKind::Pen),
        0x145 | 0x148 | 0x14d..=0x14f => Some(PointerKind::Touch),
        0x146..=0x147 => Some(PointerKind::Mouse),
        _ => None,
    }
}

impl Screen {
    fn position(&self) -> InputEvent {
        let fraction = |axis: usize| {
            let (min, max) = self.ranges[axis];
            let span = (i64::from(max) - i64::from(min)).max(1) as f32;
            ((i64::from(self.at[axis]) - i64::from(min)) as f32 / span).clamp(0., 1.)
        };
        let source = self.device.map(|id| (id, self.tool.1.or(self.tool.0)));
        InputEvent::Absolute(Some(fraction(0)), Some(fraction(1)), source)
    }

    // BTN_TOUCH can precede the axes it belongs to. Publish one position at
    // the first pointer event once SYN_REPORT closes the packet.
    fn observe(
        &mut self,
        event: &EventSummary,
        before: &mut Option<usize>,
        out: &mut Vec<InputEvent>,
    ) {
        use AbsoluteAxisCode as Abs;
        match event {
            EventSummary::AbsoluteAxis(_, Abs::ABS_X | Abs::ABS_MT_POSITION_X, v) => {
                self.at[0] = *v
            }
            EventSummary::AbsoluteAxis(_, Abs::ABS_Y | Abs::ABS_MT_POSITION_Y, v) => {
                self.at[1] = *v
            }
            EventSummary::Key(_, KeyCode::BTN_TOUCH | KeyCode(0x110..=0x116), _) => {}
            EventSummary::RelativeAxis(_, code, _) if wheel_axis(*code) => {}
            EventSummary::Key(_, code, v) => {
                if let Some(kind) = evdev_tool(code.0) {
                    if *v != 0 {
                        self.tool.1 = Some(kind);
                        for ev in out.iter_mut().skip(before.unwrap_or(usize::MAX)) {
                            if let InputEvent::TouchDown(_, t) = ev {
                                *t = Some(kind);
                            }
                        }
                    } else if self.tool.1 == Some(kind) {
                        self.tool.1 = None;
                    }
                }
                return;
            }
            EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => {
                if let Some(i) = before.take() {
                    out.insert(i, self.position());
                }
                return;
            }
            EventSummary::Synchronization(_, SynchronizationCode::SYN_DROPPED, _) => {
                self.tool.1 = None;
                *before = None;
                return;
            }
            _ => return,
        }
        before.get_or_insert(out.len());
    }
}

/// Device pixels a touchpad finger's millimetre of travel moves the
/// pointer: libinput's flat profile, which counts a touchpad's travel at
/// 1000 dpi and slows it by 0.2968 (`TP_MAGIC_SLOWDOWN`).
const PAD_PIXELS_PER_MM: f32 = 1000.0 / 25.4 * 0.2968;

/// A touchpad read as relative motion. The kernel reports the touch's
/// place on the pad (`ABS_X`, `ABS_Y`) and sends an axis only when it
/// changes, so `at` is always the pad's current place. While a finger
/// touches, each report moves the pointer by its change; in a report where
/// a finger lands or the fingers change, the place moves and the pointer
/// does not, since the kernel's single point then jumps to the new touch.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glide {
    /// Device pixels per pad unit, x then y.
    scale: [f32; 2],
    at: [i32; 2],
    touching: bool,
    landing: bool,
}

impl Glide {
    /// A pad with these axes (`input_absinfo`): its place, its range, and
    /// its resolution in units per millimetre. A driver that reports no
    /// resolution (0) is taken to have a pad 100 mm wide.
    fn new(axes: [(i32, (i32, i32), i32); 2]) -> Glide {
        let width = (axes[0].1 .1 - axes[0].1 .0).max(1) as f32;
        let per_mm = |(_, _, resolution): (i32, (i32, i32), i32)| {
            if resolution > 0 {
                resolution as f32
            } else {
                width / 100.0
            }
        };
        Glide {
            scale: axes.map(|a| PAD_PIXELS_PER_MM / per_mm(a)),
            at: axes.map(|a| a.0),
            touching: false,
            landing: false,
        }
    }

    /// The pointer's move, in device pixels, for the place `value` on
    /// `axis` (0 for x, 1 for y).
    fn axis(&mut self, axis: usize, value: i32) -> f32 {
        let moved = (value - self.at[axis]) as f32 * self.scale[axis];
        self.at[axis] = value;
        if self.touching && !self.landing {
            moved
        } else {
            0.0
        }
    }

    /// `BTN_TOUCH`: a finger came down (`true`) or the last one lifted.
    fn touch(&mut self, down: bool) {
        self.touching = down;
        self.landing = true;
    }

    /// A `BTN_TOOL_*` finger count changed, or events were dropped: the
    /// next place is a new start.
    fn restart(&mut self) {
        self.landing = true;
    }

    /// `SYN_REPORT`: the report is whole.
    fn report(&mut self) {
        self.landing = false;
    }
}

/// A pad's identity and motors, as the registry takes them.
type Registering = (
    exact_painted::pads::Identity,
    Option<Box<dyn exact_painted::pads::Output>>,
);

/// Every device that points, types or plays.
pub struct Input {
    devices: Vec<EventDevice>,
    // A pad, its index, its state, and whether its connection was reported.
    pads: Vec<(Device, exact_painted::gamepad::Opened)>,
    /// Each pad's identity and motors, for the registry (`exact_painted::pads`)
    /// when it is first read, by index; `None` once it is there.
    to_register: Vec<Option<Registering>>,
    keyboard: Keyboard,
    pointing_input: (exact_runner::Pointer, exact_runner::Hover, u8),
}

struct EventDevice {
    id: u32,
    device: Device,
    absolute: Option<Absolute>,
    wheels: Wheels,
}

/// Read a device in bounded nonblocking batches before merging across devices.
const MAX_FETCHES_PER_DEVICE: usize = 64;

#[derive(Default)]
struct EvdevReports {
    events: Vec<evdev::InputEvent>,
    reports: Vec<Report>,
}

struct Report {
    device: usize,
    at: SystemTime,
    events: Option<Range<usize>>,
}

enum ReportEvents<'a> {
    Live(&'a [evdev::InputEvent]),
    KeysOnly(&'a [evdev::InputEvent]),
    Disconnected,
}

impl ReportEvents<'_> {
    fn read(
        self,
        device: u32,
        absolute: &mut Option<Absolute>,
        wheels: &Wheels,
        keyboard: &mut Keyboard,
        out: &mut Vec<InputEvent>,
    ) {
        match self {
            Self::Live(events) => read_events(
                device,
                events.iter().copied(),
                absolute,
                wheels,
                keyboard,
                out,
            ),
            Self::KeysOnly(events) => {
                for event in events.iter().filter(|e| e.event_type() == EventType::KEY) {
                    out.extend(keyboard.evdev(device, event.code(), event.value()));
                }
            }
            Self::Disconnected => keyboard.release_device(device, out),
        }
    }
}

impl EvdevReports {
    fn collect(&mut self, device: usize, events: impl Iterator<Item = evdev::InputEvent>) {
        let mut start = self.events.len();
        let mut at = self
            .reports
            .last()
            .filter(|r| r.device == device)
            .map(|r| r.at);
        for event in events {
            self.events.push(event);
            if event.event_type() == EventType::SYNCHRONIZATION
                && event.code() == SynchronizationCode::SYN_REPORT.0
            {
                let end = self.events.len();
                let time = event.timestamp();
                // A resync or clock jump can timestamp an earlier report later than its successor.
                let time = at.map_or(time, |at| time.max(at));
                self.reports.push(Report {
                    device,
                    at: time,
                    events: Some(start..end),
                });
                start = end;
                at = Some(time);
            }
        }
        // The synchronized evdev iterator keeps an incomplete report for its next fetch.
        debug_assert_eq!(start, self.events.len());
        self.events.truncate(start);
    }

    fn ordered<'a>(
        &'a mut self,
        gone: &'a [usize],
        out: &mut Vec<InputEvent>,
    ) -> impl Iterator<Item = (usize, ReportEvents<'a>)> {
        debug_assert!(gone.is_sorted());
        if !gone.is_empty() {
            // Cancel held pointers before replay. Completed key reports keep their
            // native order, followed by releases for modifiers the device still holds.
            out.push(InputEvent::Cancel);
            for &device in gone {
                let at = self
                    .reports
                    .iter()
                    .rfind(|r| r.device == device)
                    .map_or(SystemTime::UNIX_EPOCH, |r| r.at);
                self.reports.push(Report {
                    device,
                    at,
                    events: None,
                });
            }
        }
        // Stable ties keep each device's own order, including synthetic resync reports.
        self.reports.sort_by_key(|report| report.at);
        self.reports.iter().map(|report| {
            let events = match report.events.clone() {
                None => ReportEvents::Disconnected,
                Some(range) if gone.binary_search(&report.device).is_ok() => {
                    ReportEvents::KeysOnly(&self.events[range])
                }
                Some(range) => ReportEvents::Live(&self.events[range]),
            };
            (report.device, events)
        })
    }
}

impl Input {
    /// Open every evdev device with relative axes or a keyboard's keys.
    /// Devices that cannot be opened (no permission — the `input` group) are
    /// skipped.
    pub fn open() -> Input {
        let (mut devices, mut pads, mut pointing) = (Vec::new(), Vec::new(), Vec::new());
        let mut next_device: u32 = 1;
        let mut to_register = Vec::new();
        for (path, d) in evdev::enumerate() {
            // A pad's sticks are ABS_X/ABS_Y too: it is a pad, not a pointer.
            if pad::is_pad(&d) {
                if pads.len() < MAX_PADS {
                    nonblocking(&d);
                    let state = pad::open(&path, &d);
                    to_register.push(Some((pad::identity(&path, &d), pad::motors(&path, &d))));
                    let index = pads.len() as u8;
                    let announced = false;
                    pads.push((
                        d,
                        exact_painted::gamepad::Opened {
                            index,
                            state,
                            announced,
                        },
                    ));
                }
                continue;
            }
            let pointer = d.supported_events().contains(EventType::RELATIVE);
            let keys = d.supported_keys();
            let has = |code| keys.is_some_and(|k| k.contains(code));
            // A touchpad, as udev's `input_id` tells one: fingers and no
            // pen, on a device not mapped to the screen. The kernel's
            // "Device properties" (docs.kernel.org/input/event-codes.html)
            // set INPUT_PROP_DIRECT on a touch screen or drawing tablet and
            // INPUT_PROP_POINTER on a new touchpad; with neither, the type
            // is deduced from the events, as here.
            let direct = d.properties().contains(PropType::DIRECT);
            let touchpad = has(KeyCode::BTN_TOOL_FINGER) && !has(KeyCode::BTN_TOOL_PEN) && !direct;
            let axes = d.supported_absolute_axes();
            // An absolute pointer: ABS_X/ABS_Y. Multitouch slots are not
            // tracked; ABS_MT_POSITION_* is the same point as ABS_X/Y on
            // the single-contact screens we open, and a touchpad's
            // ABS_X/Y is its first finger.
            let absolute = axes
                .is_some_and(|a| {
                    a.contains(AbsoluteAxisCode::ABS_X) && a.contains(AbsoluteAxisCode::ABS_Y)
                })
                .then(|| d.get_abs_state().ok())
                .flatten()
                .map(|abs| {
                    let [x, y] = [AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y]
                        .map(|axis| abs[axis.0 as usize]);
                    if touchpad {
                        Absolute::Pad(Glide::new(
                            [x, y].map(|a| (a.value, (a.minimum, a.maximum), a.resolution)),
                        ))
                    } else {
                        let pen = (0x140..=0x144)
                            .chain([0x14b, 0x14c])
                            .any(|c| has(KeyCode(c)));
                        let touch = has(KeyCode::BTN_TOOL_FINGER)
                            || axes
                                .is_some_and(|a| a.contains(AbsoluteAxisCode::ABS_MT_POSITION_X))
                            || (!pen && direct && has(KeyCode::BTN_TOUCH));
                        let tool = match (pen, touch) {
                            (true, false) => Some(PointerKind::Pen),
                            (false, true) => Some(PointerKind::Touch),
                            (false, false) if has(KeyCode::BTN_LEFT) => Some(PointerKind::Mouse),
                            _ => None,
                        };
                        Absolute::Screen(Screen {
                            at: [x.value, y.value],
                            ranges: [(x.minimum, x.maximum), (y.minimum, y.maximum)],
                            tool: (tool, None),
                            device: has(KeyCode::BTN_TOUCH).then_some(next_device),
                        })
                    }
                });
            let keyboard = has(KeyCode::KEY_A) || has(KeyCode::BTN_LEFT);
            if !(pointer || absolute.is_some() || keyboard) {
                continue;
            }
            let pad = matches!(absolute, Some(Absolute::Pad(_)));
            pointing.push(exact_painted::presenter::Pointing {
                relative: pointer || pad,
                absolute: absolute.is_some() && !pad,
                touch: has(KeyCode::BTN_TOUCH),
                left: has(KeyCode::BTN_LEFT),
            });
            nonblocking(&d);
            let wheels = Wheels::new(d.supported_relative_axes());
            devices.push(EventDevice {
                id: next_device,
                device: d,
                absolute,
                wheels,
            });
            next_device += 1;
        }
        Input {
            devices,
            pads,
            to_register,
            keyboard: Keyboard::default(),
            pointing_input: exact_painted::presenter::pointing_input(&pointing),
        }
    }

    /// Whether a touch screen is the only pointing device open
    /// ([`exact_painted::presenter::touch_only`]).
    pub fn touch_only(&self) -> bool {
        self.pointing_input.0 == exact_runner::Pointer::Coarse
    }

    /// Primary pointer, primary hover, and extra `any-pointer`/`any-hover` bits
    /// across open evdev pointing devices (LLP 1069.000 D1).
    pub fn pointing_input(&self) -> (exact_runner::Pointer, exact_runner::Hover, u8) {
        self.pointing_input
    }

    /// Probe readable `/dev/input` pointing devices once for windowed sessions
    /// without Wayland seat capability reports; returns `None` when no pointing
    /// device can be opened.
    pub(crate) fn probe_pointing() -> Option<(exact_runner::Pointer, exact_runner::Hover, u8)> {
        let mut pointing = Vec::new();
        for (_, d) in evdev::enumerate() {
            if pad::is_pad(&d) {
                continue;
            }
            let pointer = d.supported_events().contains(EventType::RELATIVE);
            let keys = d.supported_keys();
            let has = |code| keys.is_some_and(|k| k.contains(code));
            let direct = d.properties().contains(PropType::DIRECT);
            let touchpad = has(KeyCode::BTN_TOOL_FINGER) && !has(KeyCode::BTN_TOOL_PEN) && !direct;
            let axes = d.supported_absolute_axes();
            let has_abs = axes.is_some_and(|a| {
                a.contains(AbsoluteAxisCode::ABS_X) && a.contains(AbsoluteAxisCode::ABS_Y)
            });
            let pad = has_abs && touchpad;
            let abs_screen = has_abs && !pad;
            if !(pointer || pad || abs_screen) {
                continue;
            }
            pointing.push(exact_painted::presenter::Pointing {
                relative: pointer || pad,
                absolute: abs_screen,
                touch: has(KeyCode::BTN_TOUCH),
                left: has(KeyCode::BTN_LEFT),
            });
        }
        (!pointing.is_empty()).then(|| exact_painted::presenter::pointing_input(&pointing))
    }

    /// How many devices are open.
    pub fn len(&self) -> usize {
        self.devices.len() + self.pads.len()
    }

    /// Whether none opened.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The descriptors to poll.
    pub fn fds(&self) -> Vec<i32> {
        let pads = self.pads.iter().map(|(d, ..)| d);
        let devices = self.devices.iter().map(|d| &d.device);
        devices.chain(pads).map(|d| d.as_raw_fd()).collect()
    }

    /// Each pad's changes since the last read (`gamepad::read`), at their
    /// reports' times moved into the host's clock by `now_ms`, its time at
    /// this read.
    fn read_pads(&mut self, now_ms: f64, out: &mut Vec<InputEvent>) {
        use exact_painted::gamepad::{change, Fetch};
        let epoch_ms = |t: std::time::SystemTime| {
            t.duration_since(std::time::UNIX_EPOCH)
                .map_or(0., |d| d.as_secs_f64() * 1000.)
        };
        let now = (epoch_ms(std::time::SystemTime::now()), now_ms);
        let readings =
            exact_painted::gamepad::read(&mut self.pads, now, |d| match d.fetch_events() {
                Ok(events) => Fetch::Changes(
                    events
                        .filter_map(|e| {
                            let at = epoch_ms(e.timestamp());
                            Some((change(e.event_type().0, e.code(), e.value())?, at))
                        })
                        .collect(),
                ),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    Fetch::Nothing
                }
                Err(_) => Fetch::Gone,
            });
        for (index, reading, at) in readings {
            // The registry a package reads has the same pads by index.
            match (reading, self.to_register.get_mut(index as usize)) {
                (Some(r), Some(waiting)) => {
                    if let Some((identity, motors)) = waiting.take() {
                        exact_painted::pads::connect(index, identity, motors);
                    }
                    exact_painted::pads::read(index, r);
                }
                (None, _) => exact_painted::pads::disconnect(index),
                _ => {}
            }
            out.push(InputEvent::Pad {
                index,
                connected: reading.is_some(),
                reading: reading.unwrap_or_default(),
                at,
            });
        }
    }

    /// Everything that arrived since the last read; `now_ms` is the host's
    /// clock at this read.
    pub fn read(&mut self, now_ms: f64) -> Vec<InputEvent> {
        let mut out = Vec::new();
        self.read_pads(now_ms, &mut out);
        let mut gone = Vec::new();
        let mut batch = EvdevReports::default();
        for (index, d) in self.devices.iter_mut().enumerate() {
            for _ in 0..MAX_FETCHES_PER_DEVICE {
                match d.device.fetch_events() {
                    Ok(events) => batch.collect(index, events),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        eprintln!("exact: evdev device {} disconnected: {e}", d.id);
                        gone.push(index);
                        break;
                    }
                }
            }
        }
        for (index, events) in batch.ordered(&gone, &mut out) {
            let d = &mut self.devices[index];
            events.read(
                d.id,
                &mut d.absolute,
                &d.wheels,
                &mut self.keyboard,
                &mut out,
            );
        }
        for index in gone.into_iter().rev() {
            self.devices.remove(index);
        }
        out
    }
}

fn read_events(
    device_id: u32,
    events: impl Iterator<Item = evdev::InputEvent>,
    absolute: &mut Option<Absolute>,
    wheels: &Wheels,
    keyboard: &mut Keyboard,
    out: &mut Vec<InputEvent>,
) {
    let mut pointer = PointerReport::default();
    let mut position_before = None;
    for e in events {
        let summary = e.destructure();
        if !matches!(
            summary,
            EventSummary::RelativeAxis(_, RelativeAxisCode::REL_X | RelativeAxisCode::REL_Y, _)
                | EventSummary::AbsoluteAxis(
                    _,
                    AbsoluteAxisCode::ABS_X
                        | AbsoluteAxisCode::ABS_Y
                        | AbsoluteAxisCode::ABS_MT_POSITION_X
                        | AbsoluteAxisCode::ABS_MT_POSITION_Y,
                    _
                )
        ) {
            pointer.flush(out);
        }
        let screen_dev = match absolute {
            Some(Absolute::Screen(s)) => s.device,
            _ => None,
        };
        let glide = match absolute {
            Some(Absolute::Screen(screen)) => {
                screen.observe(&summary, &mut position_before, out);
                None
            }
            Some(Absolute::Pad(glide)) => Some(glide),
            None => None,
        };
        match (summary, glide) {
            (EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_X, v), Some(g)) => {
                pointer.relative.0 += g.axis(0, v);
            }
            (EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_Y, v), Some(g)) => {
                pointer.relative.1 += g.axis(1, v);
            }
            // A touch on the pad is not a press: its click is BTN_LEFT.
            (EventSummary::Key(_, KeyCode::BTN_TOUCH, value), Some(g)) => {
                g.touch(value != 0);
            }
            (
                EventSummary::Key(
                    _,
                    KeyCode::BTN_TOOL_FINGER
                    | KeyCode::BTN_TOOL_DOUBLETAP
                    | KeyCode::BTN_TOOL_TRIPLETAP
                    | KeyCode::BTN_TOOL_QUADTAP
                    | KeyCode::BTN_TOOL_QUINTTAP,
                    _,
                ),
                Some(g),
            ) => g.restart(),
            (EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _), Some(g)) => {
                g.report();
            }
            (EventSummary::RelativeAxis(_, RelativeAxisCode::REL_X, v), _) => {
                pointer.relative.0 += v as f32;
            }
            (EventSummary::RelativeAxis(_, RelativeAxisCode::REL_Y, v), _) => {
                pointer.relative.1 += v as f32;
            }
            (EventSummary::RelativeAxis(_, code, v), _) => {
                if let Some(event) = wheels.event(code, v, screen_dev) {
                    out.push(event);
                }
            }
            (EventSummary::Key(_, code, value), _) => {
                let (code, down) = (code.0, value != 0);
                match code {
                    0x110 if down => out.push(InputEvent::MouseDown(e.timestamp(), screen_dev)),
                    0x14a if down => out.push(InputEvent::TouchDown(
                        device_id,
                        match absolute {
                            Some(Absolute::Screen(s)) => s.tool.1.or(s.tool.0),
                            _ => None,
                        },
                    )),
                    0x110 => out.push(InputEvent::ButtonUp(screen_dev)),
                    0x14a => out.push(InputEvent::TouchUp(device_id)),
                    // BTN_RIGHT, BTN_MIDDLE.
                    0x111 => out.push(InputEvent::Aux(2, down, screen_dev)),
                    0x112 => out.push(InputEvent::Aux(4, down, screen_dev)),
                    // BTN_SIDE and BTN_EXTRA, a mouse's back and
                    // forward (thumb) buttons, and BTN_BACK and
                    // BTN_FORWARD, as some mice report them.
                    0x113 | 0x116 => out.push(InputEvent::Aux(8, down, screen_dev)),
                    0x114 | 0x115 => out.push(InputEvent::Aux(16, down, screen_dev)),
                    _ => {
                        if let Some(event) = keyboard.evdev(device_id, code, value) {
                            out.push(event);
                        }
                    }
                }
            }
            (EventSummary::Synchronization(_, SynchronizationCode::SYN_DROPPED, _), g) => {
                if let Some(g) = g {
                    g.restart();
                }
                out.push(InputEvent::Cancel)
            }
            _ => {}
        }
    }
    pointer.flush(out);
}

fn nonblocking(d: &Device) {
    // SAFETY: fcntl on a file descriptor this process owns; the flags are
    // read and written whole.
    unsafe {
        let fd = d.as_raw_fd();
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

// Both axes of one evdev report reach recognition together. Separate X then Y
// callbacks could claim a horizontal swipe before the dominant vertical axis.
#[derive(Default)]
struct PointerReport {
    relative: (f32, f32),
}
impl PointerReport {
    fn flush(&mut self, out: &mut Vec<InputEvent>) {
        let (dx, dy) = std::mem::take(&mut self.relative);
        if dx != 0. || dy != 0. {
            out.push(InputEvent::Motion(dx, dy));
        }
    }
}

// High-resolution wheels also report coarse ticks. Choose by the device's
// capabilities on each axis: 120 high-resolution units can be a whole detent.
struct Wheels {
    vertical_hi_res: bool,
    horizontal_hi_res: bool,
}
fn wheel_axis(code: RelativeAxisCode) -> bool {
    use RelativeAxisCode as Rel;
    matches!(
        code,
        Rel::REL_WHEEL | Rel::REL_HWHEEL | Rel::REL_WHEEL_HI_RES | Rel::REL_HWHEEL_HI_RES
    )
}

impl Wheels {
    fn new(axes: Option<&evdev::AttributeSetRef<RelativeAxisCode>>) -> Self {
        Self {
            vertical_hi_res: axes.is_some_and(|a| a.contains(RelativeAxisCode::REL_WHEEL_HI_RES)),
            horizontal_hi_res: axes
                .is_some_and(|a| a.contains(RelativeAxisCode::REL_HWHEEL_HI_RES)),
        }
    }

    fn event(&self, code: RelativeAxisCode, value: i32, device: Option<u32>) -> Option<InputEvent> {
        let v = value as f32;
        match code {
            RelativeAxisCode::REL_WHEEL_HI_RES => {
                Some(InputEvent::Wheel(0., -v / 120. * LINE, device))
            }
            RelativeAxisCode::REL_HWHEEL_HI_RES => {
                Some(InputEvent::Wheel(v / 120. * LINE, 0., device))
            }
            RelativeAxisCode::REL_WHEEL if !self.vertical_hi_res => {
                Some(InputEvent::Wheel(0., -v * LINE, device))
            }
            RelativeAxisCode::REL_HWHEEL if !self.horizontal_hi_res => {
                Some(InputEvent::Wheel(v * LINE, 0., device))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RelativeAxisCode as Rel;

    #[test]
    fn ready_devices_merge_whole_reports_by_kernel_time() {
        let event = |time_ms: libc::suseconds_t, kind: EventType, code, value| {
            evdev::InputEvent::from(libc::input_event {
                time: libc::timeval {
                    tv_sec: 1,
                    tv_usec: time_ms * 1000,
                },
                type_: kind.0,
                code,
                value,
            })
        };
        let contact = |time_ms, value| {
            [
                event(time_ms, EventType::KEY, KeyCode::BTN_TOUCH.0, value),
                event(
                    time_ms,
                    EventType::SYNCHRONIZATION,
                    SynchronizationCode::SYN_REPORT.0,
                    0,
                ),
            ]
        };
        for (gone, expected) in [
            (
                &[][..],
                &[
                    InputEvent::TouchDown(1, None),
                    InputEvent::TouchDown(2, None),
                    InputEvent::TouchUp(1),
                    InputEvent::TouchUp(2),
                ][..],
            ),
            (
                &[0][..],
                &[
                    InputEvent::Cancel,
                    InputEvent::TouchDown(2, None),
                    InputEvent::TouchUp(2),
                ][..],
            ),
        ] {
            let mut batch = EvdevReports::default();
            batch.collect(0, contact(10, 1).into_iter().chain(contact(30, 0)));
            batch.collect(1, contact(20, 1).into_iter().chain(contact(40, 0)));
            let mut out = Vec::new();
            let mut keyboard = Keyboard::default();
            for (index, report) in batch.ordered(gone, &mut out) {
                report.read(
                    index as u32 + 1,
                    &mut None,
                    &Wheels::new(None),
                    &mut keyboard,
                    &mut out,
                );
            }
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn a_disconnected_keyboard_delivers_completed_keys_and_releases_held_modifiers() {
        use evdev::{KeyEvent, SynchronizationEvent};
        let shift = |value| KeyEvent::new(KeyCode::KEY_LEFTSHIFT, value).into();
        let ctrl = |value| KeyEvent::new(KeyCode::KEY_LEFTCTRL, value).into();
        let report = || SynchronizationEvent::new(SynchronizationCode::SYN_REPORT, 0).into();
        let key = |code: KeyCode, down, shift| InputEvent::Key {
            code: code.0,
            down,
            shift,
            repeat: false,
        };
        for (buffered_release, second_shift) in [(true, false), (false, false), (false, true)] {
            let mut keyboard = Keyboard::default();
            keyboard.evdev(1, KeyCode::KEY_LEFTSHIFT.0, 1);
            keyboard.evdev(1, KeyCode::KEY_LEFTCTRL.0, 1);
            if second_shift {
                keyboard.evdev(2, KeyCode::KEY_LEFTSHIFT.0, 1);
            }
            let mut batch = EvdevReports::default();
            if buffered_release {
                batch.collect(0, [ctrl(0), shift(0), report()].into_iter());
            }
            let later = evdev::InputEvent::from(libc::input_event {
                time: libc::timeval {
                    tv_sec: 1,
                    tv_usec: 0,
                },
                type_: EventType::SYNCHRONIZATION.0,
                code: SynchronizationCode::SYN_REPORT.0,
                value: 0,
            });
            batch.collect(
                1,
                [KeyEvent::new(KeyCode::KEY_A, 1).into(), later].into_iter(),
            );
            let mut out = Vec::new();
            for (device, events) in batch.ordered(&[0], &mut out) {
                events.read(
                    device as u32 + 1,
                    &mut None,
                    &Wheels::new(None),
                    &mut keyboard,
                    &mut out,
                );
            }
            let mut expected = vec![InputEvent::Cancel];
            if buffered_release {
                // The device actually released Control before Shift.
                expected.push(key(KeyCode::KEY_LEFTCTRL, false, true));
                expected.push(key(KeyCode::KEY_LEFTSHIFT, false, false));
            } else {
                if !second_shift {
                    expected.push(key(KeyCode::KEY_LEFTSHIFT, false, false));
                }
                expected.push(key(KeyCode::KEY_LEFTCTRL, false, second_shift));
            }
            expected.push(key(KeyCode::KEY_A, true, second_shift));
            assert_eq!(out, expected);
        }
    }

    fn wheel_events(axes: &[Rel], events: &[(Rel, i32)]) -> Vec<InputEvent> {
        let axes = axes.iter().collect::<evdev::AttributeSet<_>>();
        let wheels = Wheels::new(Some(&axes));
        events
            .iter()
            .filter_map(|&(code, value)| wheels.event(code, value, None))
            .collect()
    }

    #[test]
    fn wheel_detent_is_delivered_once() {
        for (ticks, units, points) in [(-1, -120, 40.), (1, 120, -40.), (2, 240, -80.)] {
            assert_eq!(
                wheel_events(
                    &[Rel::REL_WHEEL, Rel::REL_WHEEL_HI_RES],
                    &[(Rel::REL_WHEEL, ticks), (Rel::REL_WHEEL_HI_RES, units)],
                ),
                vec![InputEvent::Wheel(0., points, None)]
            );
            assert_eq!(
                wheel_events(
                    &[Rel::REL_HWHEEL, Rel::REL_HWHEEL_HI_RES],
                    &[(Rel::REL_HWHEEL_HI_RES, units), (Rel::REL_HWHEEL, ticks)],
                ),
                vec![InputEvent::Wheel(-points, 0., None)]
            );
        }
    }

    #[test]
    fn wheel_horizontal_fine_delta_replaces_the_coarse_tick() {
        assert_eq!(
            wheel_events(
                &[Rel::REL_HWHEEL, Rel::REL_HWHEEL_HI_RES],
                &[(Rel::REL_HWHEEL, 1), (Rel::REL_HWHEEL_HI_RES, 15)],
            ),
            vec![InputEvent::Wheel(5., 0., None)]
        );
    }

    #[test]
    fn wheel_fine_and_whole_deltas_are_kept_across_reads() {
        let axes = [Rel::REL_WHEEL, Rel::REL_WHEEL_HI_RES];
        assert_eq!(
            wheel_events(
                &axes,
                &[
                    (Rel::REL_WHEEL_HI_RES, -15),
                    (Rel::REL_WHEEL, -1),
                    (Rel::REL_WHEEL_HI_RES, -120),
                ],
            ),
            vec![
                InputEvent::Wheel(0., 5., None),
                InputEvent::Wheel(0., 40., None)
            ]
        );
        assert!(wheel_events(&axes, &[(Rel::REL_WHEEL, -1)]).is_empty());
        assert_eq!(
            wheel_events(&axes, &[(Rel::REL_WHEEL_HI_RES, -15); 8]),
            vec![InputEvent::Wheel(0., 5., None); 8]
        );
    }

    #[test]
    fn wheel_capabilities_are_independent_per_axis_and_device() {
        let mut events = wheel_events(
            &[Rel::REL_WHEEL, Rel::REL_WHEEL_HI_RES, Rel::REL_HWHEEL],
            &[
                (Rel::REL_WHEEL, -1),
                (Rel::REL_WHEEL_HI_RES, -15),
                (Rel::REL_HWHEEL, 1),
            ],
        );
        events.extend(wheel_events(
            &[Rel::REL_WHEEL, Rel::REL_HWHEEL, Rel::REL_HWHEEL_HI_RES],
            &[
                (Rel::REL_WHEEL, -1),
                (Rel::REL_HWHEEL, 1),
                (Rel::REL_HWHEEL_HI_RES, 15),
            ],
        ));
        assert_eq!(
            events,
            vec![
                InputEvent::Wheel(0., 5., None),
                InputEvent::Wheel(40., 0., None),
                InputEvent::Wheel(0., 40., None),
                InputEvent::Wheel(5., 0., None),
            ]
        );
    }

    #[test]
    fn wheel_coarse_only_devices_keep_both_axes() {
        assert_eq!(
            wheel_events(
                &[Rel::REL_WHEEL, Rel::REL_HWHEEL],
                &[
                    (Rel::REL_WHEEL, -1),
                    (Rel::REL_WHEEL, 2),
                    (Rel::REL_HWHEEL, -2),
                    (Rel::REL_HWHEEL, 1),
                ],
            ),
            vec![
                InputEvent::Wheel(0., 40., None),
                InputEvent::Wheel(0., -80., None),
                InputEvent::Wheel(-80., 0., None),
                InputEvent::Wheel(40., 0., None),
            ]
        );
        assert_eq!(Wheels::new(None).event(Rel::REL_X, 10, None), None);
    }

    #[test]
    fn physical_press_repeat_and_release_keep_code_and_logical_key() {
        let mut keyboard = Keyboard::default();
        keyboard.event(42, 1, None);
        for (value, down, repeat) in [(1, true, false), (2, true, true), (0, false, false)] {
            assert_eq!(
                keyboard.event(17, value, None),
                Some(InputEvent::Key {
                    code: 17,
                    shift: true,
                    down,
                    repeat,
                })
            );
        }
        assert_eq!(keyboard.event(17, 3, None), None);
        // What the painted host's WASD test types (`surface_controls_tests.rs` there).
        assert_eq!(
            [17, 30, 31, 32].map(|code| key(code, false)),
            [
                Some(("KeyW", "w")),
                Some(("KeyA", "a")),
                Some(("KeyS", "s")),
                Some(("KeyD", "d")),
            ]
        );
        assert_eq!(keyboard.event(0xffff, 1, None), None);
        assert_eq!(key(59, false), Some(("F1", "F1")));
        assert_eq!(key(87, false), Some(("F11", "F11")));
        assert_eq!(key(88, false), Some(("F12", "F12")));
        // KEY_BACK is a key like any other, named as the web names it.
        assert_eq!(
            keyboard.event(158, 1, None),
            Some(InputEvent::Key {
                code: 158,
                shift: true,
                down: true,
                repeat: false,
            })
        );
        assert_eq!(key(158, false), Some(("BrowserBack", "BrowserBack")));
    }
    #[test]
    fn numeric_keypad_types_its_digits_and_operators() {
        for (evdev, code, key) in [
            (55, "NumpadMultiply", "*"),
            (71, "Numpad7", "7"),
            (72, "Numpad8", "8"),
            (73, "Numpad9", "9"),
            (74, "NumpadSubtract", "-"),
            (75, "Numpad4", "4"),
            (76, "Numpad5", "5"),
            (77, "Numpad6", "6"),
            (78, "NumpadAdd", "+"),
            (79, "Numpad1", "1"),
            (80, "Numpad2", "2"),
            (81, "Numpad3", "3"),
            (82, "Numpad0", "0"),
            (83, "NumpadDecimal", "."),
            (98, "NumpadDivide", "/"),
        ] {
            assert_eq!(super::key(evdev, false), Some((code, key)), "{evdev}");
        }
        let mut keyboard = Keyboard::default();
        for (value, down) in [(1, true), (0, false)] {
            assert_eq!(
                keyboard.event(79, value, None),
                Some(InputEvent::Key {
                    code: 79,
                    shift: false,
                    down,
                    repeat: false,
                })
            );
        }
    }
    #[test]
    fn shift_sides_and_shortcut_chords_pass() {
        let mut keyboard = Keyboard::default();
        keyboard.event(42, 1, None);
        keyboard.event(54, 1, None);
        keyboard.event(42, 0, None);
        assert!(matches!(
            keyboard.event(17, 1, None),
            Some(InputEvent::Key {
                code: 17,
                shift: true,
                ..
            })
        ));
        keyboard.event(54, 0, None);
        for modifier in [29, 97, 125, 126] {
            keyboard.event(modifier, 1, None);
            assert!(matches!(
                keyboard.event(17, 1, None),
                Some(InputEvent::Key {
                    code: 17,
                    down: true,
                    ..
                })
            ));
            assert!(matches!(
                keyboard.event(17, 0, None),
                Some(InputEvent::Key {
                    code: 17,
                    down: false,
                    ..
                })
            ));
            keyboard.event(modifier, 0, None);
        }
        assert!(matches!(
            keyboard.event(17, 1, None),
            Some(InputEvent::Key {
                code: 17,
                shift: false,
                ..
            })
        ));
        assert!(matches!(
            keyboard.event(103, 1, None),
            Some(InputEvent::Key {
                code: 103,
                shift: false,
                ..
            })
        ));
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::*;

    #[test]
    fn tapping_after_a_mouse_click_uses_the_touchscreens_own_position() {
        use evdev::{AbsoluteAxisEvent, KeyEvent, RelativeAxisEvent, SynchronizationEvent};
        let report = SynchronizationEvent::new(SynchronizationCode::SYN_REPORT, 0).into();
        let touch = |v| KeyEvent::new(KeyCode::BTN_TOUCH, v).into();
        let x = |v| AbsoluteAxisEvent::new(AbsoluteAxisCode::ABS_X, v).into();
        let y = |v| AbsoluteAxisEvent::new(AbsoluteAxisCode::ABS_Y, v).into();
        let mut screen = Some(Absolute::Screen(Screen {
            at: [10, 80],
            ranges: [(0, 100), (0, 200)],
            tool: (Some(PointerKind::Touch), None),
            device: Some(1),
        }));
        let mut keyboard = Keyboard::default();
        let mut read = |device: &mut Option<Absolute>, events: &[evdev::InputEvent]| {
            let mut out = Vec::new();
            read_events(
                1,
                events.iter().copied(),
                device,
                &Wheels::new(None),
                &mut keyboard,
                &mut out,
            );
            out
        };
        let at = |x, y| InputEvent::Absolute(Some(x), Some(y), Some((1, Some(PointerKind::Touch))));
        let td = InputEvent::TouchDown(1, Some(PointerKind::Touch));
        assert_eq!(
            read(&mut screen, &[touch(1), report, touch(0), report]),
            [at(0.1, 0.4), td, at(0.1, 0.4), InputEvent::TouchUp(1)]
        );
        assert_eq!(
            read(
                &mut screen,
                &[touch(1), x(25), y(100), report, touch(0), report]
            ),
            [at(0.25, 0.5), td, at(0.25, 0.5), InputEvent::TouchUp(1)],
        );
        let click: evdev::InputEvent = KeyEvent::new(KeyCode::BTN_LEFT, 1).into();
        assert_eq!(
            read(
                &mut None,
                &[
                    RelativeAxisEvent::new(RelativeAxisCode::REL_X, 60).into(),
                    click,
                    report,
                    KeyEvent::new(KeyCode::BTN_LEFT, 0).into(),
                    report,
                ]
            ),
            [
                InputEvent::Motion(60., 0.),
                InputEvent::MouseDown(click.timestamp(), None),
                InputEvent::ButtonUp(None)
            ],
        );
        assert!(read(&mut screen, &[report]).is_empty());
        assert_eq!(read(&mut screen, &[touch(1), report]), [at(0.25, 0.5), td]);
        assert_eq!(
            read(&mut screen, &[touch(0), y(150), report]),
            [at(0.25, 0.75), InputEvent::TouchUp(1)]
        );
    }

    /// A finger on a touchpad moves the pointer by its travel; landing,
    /// another finger joining and lifting move nothing.
    #[test]
    fn a_touchpad_moves_by_the_fingers_travel_and_never_jumps() {
        // 10 units per millimetre, the pad's place at (500, 300).
        let mut g = Glide::new([(500, (0, 1000), 10), (300, (0, 600), 10)]);
        let px = PAD_PIXELS_PER_MM / 10.0;
        assert_eq!(g.axis(0, 520), 0.0, "no finger touches");
        g.report();
        g.touch(true);
        assert_eq!(g.axis(0, 900), 0.0, "a finger lands across the pad");
        assert_eq!(g.axis(1, 100), 0.0);
        g.report();
        assert_eq!(g.axis(0, 920), 20.0 * px);
        assert_eq!(g.axis(1, 90), -10.0 * px);
        g.report();
        g.restart();
        assert_eq!(g.axis(0, 100), 0.0, "a second finger joins");
        g.report();
        assert_eq!(g.axis(0, 110), 10.0 * px);
        g.report();
        g.touch(false);
        assert_eq!(g.axis(0, 500), 0.0, "lifted");
        g.report();
        assert_eq!(g.axis(0, 510), 0.0);
        let unknown = Glide::new([(0, (0, 2000), 0), (0, (0, 1000), 0)]);
        assert_eq!(unknown.scale, [PAD_PIXELS_PER_MM / 20.0; 2], "100 mm wide");
    }
    #[test]
    fn a_report_keeps_diagonal_intent_atomic_and_boundaries_separate() {
        let mut report = PointerReport::default();
        let mut out = vec![InputEvent::MouseDown(std::time::UNIX_EPOCH, None)];
        report.relative.0 += 10.;
        report.relative.1 += 30.;
        report.flush(&mut out);
        report.relative.1 += 12.;
        report.flush(&mut out);
        out.push(InputEvent::ButtonUp(None));
        report.flush(&mut out);
        assert_eq!(
            out,
            vec![
                InputEvent::MouseDown(std::time::UNIX_EPOCH, None),
                InputEvent::Motion(10., 30.),
                InputEvent::Motion(0., 12.),
                InputEvent::ButtonUp(None)
            ]
        );
    }

    #[test]
    fn evdev_tool_identifies_stylus_touch_and_unknown_devices() {
        use evdev::{KeyEvent, SynchronizationEvent};
        assert_eq!(evdev_tool(KeyCode::BTN_TOOL_PEN.0), Some(PointerKind::Pen));
        assert_eq!(
            evdev_tool(KeyCode::BTN_TOOL_RUBBER.0),
            Some(PointerKind::Pen)
        );
        assert_eq!(
            evdev_tool(KeyCode::BTN_TOOL_FINGER.0),
            Some(PointerKind::Touch)
        );
        assert_eq!(
            evdev_tool(KeyCode::BTN_TOOL_MOUSE.0),
            Some(PointerKind::Mouse)
        );
        let report: evdev::InputEvent =
            SynchronizationEvent::new(SynchronizationCode::SYN_REPORT, 0).into();
        let dropped: evdev::InputEvent =
            SynchronizationEvent::new(SynchronizationCode::SYN_DROPPED, 0).into();
        let key = |c, v| KeyEvent::new(c, v).into();
        let mut keyboard = Keyboard::default();
        let mut read = |id: u32, device: &mut Option<Absolute>, events: &[evdev::InputEvent]| {
            let mut out = Vec::new();
            read_events(
                id,
                events.iter().copied(),
                device,
                &Wheels::new(None),
                &mut keyboard,
                &mut out,
            );
            out
        };
        let at = |id, tool| InputEvent::Absolute(Some(0.5), Some(0.5), Some((id, tool)));
        // Drawing tablet (pen default): BTN_TOUCH reports Pen even without BTN_TOOL_PEN in packet.
        let mut tablet = Some(Absolute::Screen(Screen {
            at: [50, 50],
            ranges: [(0, 100), (0, 100)],
            tool: (Some(PointerKind::Pen), None),
            device: Some(2),
        }));
        assert_eq!(
            read(2, &mut tablet, &[key(KeyCode::BTN_TOUCH, 1), report]),
            [
                at(2, Some(PointerKind::Pen)),
                InputEvent::TouchDown(2, Some(PointerKind::Pen))
            ]
        );
        // Hybrid or unknown device (no default): live BTN_TOOL_PEN (before or after BTN_TOUCH
        // in the same packet) reports Pen; BTN_TOOL_FINGER reports Touch; neither reports None.
        let mut hybrid = Some(Absolute::Screen(Screen {
            at: [50, 50],
            ranges: [(0, 100), (0, 100)],
            tool: (None, None),
            device: Some(3),
        }));
        assert_eq!(
            read(3, &mut hybrid, &[key(KeyCode::BTN_TOUCH, 1), report]),
            [at(3, None), InputEvent::TouchDown(3, None)]
        );
        assert_eq!(
            read(
                3,
                &mut hybrid,
                &[
                    key(KeyCode::BTN_TOOL_PEN, 1),
                    key(KeyCode::BTN_TOUCH, 1),
                    report,
                    key(KeyCode::BTN_TOUCH, 0),
                    key(KeyCode::BTN_TOOL_PEN, 0),
                    report,
                ]
            ),
            [
                at(3, Some(PointerKind::Pen)),
                InputEvent::TouchDown(3, Some(PointerKind::Pen)),
                at(3, None),
                InputEvent::TouchUp(3)
            ]
        );
        assert_eq!(
            read(
                3,
                &mut hybrid,
                &[
                    key(KeyCode::BTN_TOUCH, 1),
                    key(KeyCode::BTN_TOOL_PEN, 1),
                    report,
                ]
            ),
            [
                at(3, Some(PointerKind::Pen)),
                InputEvent::TouchDown(3, Some(PointerKind::Pen))
            ]
        );
        // SYN_DROPPED mid-packet clears both active tool and pending insertion index so
        // SYN_REPORT never inserts an Absolute ahead of Cancel.
        let axis_x: evdev::InputEvent =
            evdev::AbsoluteAxisEvent::new(AbsoluteAxisCode::ABS_X, 80).into();
        assert_eq!(
            read(
                3,
                &mut hybrid,
                &[axis_x, dropped, report, key(KeyCode::BTN_TOUCH, 1), report]
            ),
            [
                InputEvent::Cancel,
                InputEvent::Absolute(Some(0.8), Some(0.5), Some((3, None))),
                InputEvent::TouchDown(3, None)
            ]
        );
        assert_eq!(
            read(
                3,
                &mut hybrid,
                &[
                    key(KeyCode::BTN_TOOL_FINGER, 1),
                    key(KeyCode::BTN_TOUCH, 1),
                    report,
                ]
            ),
            [
                InputEvent::Absolute(Some(0.8), Some(0.5), Some((3, Some(PointerKind::Touch)))),
                InputEvent::TouchDown(3, Some(PointerKind::Touch))
            ]
        );
        // Hybrid screen device carrying BTN_LEFT tags MouseDown and ButtonUp with its device ID.
        let left_down = key(KeyCode::BTN_LEFT, 1);
        let left_up = key(KeyCode::BTN_LEFT, 0);
        assert_eq!(
            read(3, &mut hybrid, &[left_down, report, left_up, report]),
            [
                InputEvent::Absolute(Some(0.8), Some(0.5), Some((3, Some(PointerKind::Touch)))),
                InputEvent::MouseDown(left_down.timestamp(), Some(3)),
                InputEvent::Absolute(Some(0.8), Some(0.5), Some((3, Some(PointerKind::Touch)))),
                InputEvent::ButtonUp(Some(3)),
            ]
        );
        let wheel = evdev::RelativeAxisEvent::new(RelativeAxisCode::REL_WHEEL, -1).into();
        assert_eq!(
            read(
                3,
                &mut hybrid,
                &[
                    key(KeyCode::BTN_TOOL_MOUSE, 1),
                    key(KeyCode::BTN_RIGHT, 1),
                    report,
                    key(KeyCode::BTN_RIGHT, 0),
                    wheel,
                    report,
                ]
            ),
            [
                InputEvent::Absolute(Some(0.8), Some(0.5), Some((3, Some(PointerKind::Mouse)))),
                InputEvent::Aux(2, true, Some(3)),
                InputEvent::Absolute(Some(0.8), Some(0.5), Some((3, Some(PointerKind::Mouse)))),
                InputEvent::Aux(2, false, Some(3)),
                InputEvent::Wheel(0., LINE, Some(3)),
            ]
        );
    }
}

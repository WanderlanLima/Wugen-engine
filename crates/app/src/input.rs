//! Keyboard + gamepad → per-player [`Buttons`].

use rugen_sim::Buttons;
use winit::keyboard::{Key, NamedKey};

use crate::config;

/// Parse a config key name into a winit logical key.
pub fn parse_key(name: &str) -> Key {
    let named = match name {
        "ArrowUp" => Some(NamedKey::ArrowUp),
        "ArrowDown" => Some(NamedKey::ArrowDown),
        "ArrowLeft" => Some(NamedKey::ArrowLeft),
        "ArrowRight" => Some(NamedKey::ArrowRight),
        "Enter" => Some(NamedKey::Enter),
        "Space" => Some(NamedKey::Space),
        "Shift" => Some(NamedKey::Shift),
        "Control" => Some(NamedKey::Control),
        "Alt" => Some(NamedKey::Alt),
        "Tab" => Some(NamedKey::Tab),
        "Backspace" => Some(NamedKey::Backspace),
        "Escape" => Some(NamedKey::Escape),
        "Delete" => Some(NamedKey::Delete),
        "F1" => Some(NamedKey::F1),
        "F2" => Some(NamedKey::F2),
        "F5" => Some(NamedKey::F5),
        "Home" => Some(NamedKey::Home),
        "End" => Some(NamedKey::End),
        "PageUp" => Some(NamedKey::PageUp),
        "PageDown" => Some(NamedKey::PageDown),
        "F11" => Some(NamedKey::F11),
        "F12" => Some(NamedKey::F12),
        _ => None,
    };
    match named {
        Some(n) => Key::Named(n),
        None => Key::Character(name.to_lowercase().into()),
    }
}

/// Config name for a logical key (inverse of `parse_key`), None if not bindable.
pub fn key_name(key: &Key) -> Option<String> {
    Some(match key {
        Key::Named(n) => match n {
            NamedKey::ArrowUp => "ArrowUp",
            NamedKey::ArrowDown => "ArrowDown",
            NamedKey::ArrowLeft => "ArrowLeft",
            NamedKey::ArrowRight => "ArrowRight",
            NamedKey::Enter => "Enter",
            NamedKey::Space => "Space",
            NamedKey::Shift => "Shift",
            NamedKey::Control => "Control",
            NamedKey::Alt => "Alt",
            NamedKey::Tab => "Tab",
            NamedKey::Backspace => "Backspace",
            _ => return None,
        }
        .to_string(),
        Key::Character(c) => {
            let c = c.to_lowercase();
            if c.chars().count() == 1 {
                c
            } else {
                return None;
            }
        }
        _ => return None,
    })
}

/// Bit of START in the raw per-player masks (past the 11 [`Buttons`] bits,
/// which `Buttons::from_bits` drops: START never reaches the simulation).
pub const START_BIT: u16 = 1 << 11;

/// The device a player last used: hints show its keys or buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Keyboard,
    Pad(PadKind),
}

/// Button naming of a gamepad family (gilrs reports positions: South, East...).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadKind {
    #[default]
    Generic,
    Xbox,
    PlayStation,
    Nintendo,
    /// The Steam Deck's built-in controls (A B X Y, L1 R1, L2 R2).
    SteamDeck,
    /// The on-screen pad, named as the fighter's own buttons (`touch.rs`).
    Touch,
}

impl PadKind {
    /// Guess the family from the name the driver reports.
    pub fn from_name(name: &str) -> Self {
        let n = name.to_lowercase();
        let any = |words: &[&str]| words.iter().any(|w| n.contains(w));
        if any(&[
            "playstation",
            "dualshock",
            "dualsense",
            "ps3",
            "ps4",
            "ps5",
            "sony",
        ]) {
            Self::PlayStation
        } else if any(&["steam deck"]) {
            Self::SteamDeck
        } else if any(&["nintendo", "switch", "joy-con", "pro controller"]) {
            Self::Nintendo
        } else if any(&["xbox", "x-box", "xinput", "microsoft"]) {
            Self::Xbox
        } else {
            Self::Generic
        }
    }
}

/// The name a pad's buttons get: on the Steam Deck the built-in controls
/// reach the game as a generic or Xbox-like pad (Steam Input).
fn deck_kind(deck: bool, kind: PadKind) -> PadKind {
    match kind {
        PadKind::Generic | PadKind::Xbox if deck => PadKind::SteamDeck,
        k => k,
    }
}

/// Who reports a pad.
#[derive(Clone, Debug, PartialEq)]
enum PadId {
    Gilrs(gilrs::GamepadId),
    /// Android's input device id (gilrs has no Android backend; the activity
    /// hands its events over) and name. `None` once it was unplugged: the
    /// next pad plugged in takes the slot over, as ids are never reused.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Native(Option<i32>, String),
}

struct Pad {
    id: PadId,
    /// Raw mask: Buttons bits + [`START_BIT`].
    held: u16,
    /// Buttons pressed since the last tick (kept even if already released).
    taps: u16,
    stick: [f32; 2],
    /// What a native pad's hat and triggers hold (slots u d l r, C, TAG).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    axes: u16,
    kind: PadKind,
}

impl Pad {
    fn new(id: PadId, kind: PadKind) -> Self {
        Self {
            id,
            held: 0,
            taps: 0,
            stick: [0.0; 2],
            axes: 0,
            kind,
        }
    }
}

/// Gamepad button → slot (order u d l r a b c x y z s start tag), the fixed
/// mapping the controls page shows.
pub fn pad_slot(b: gilrs::Button) -> Option<usize> {
    use gilrs::Button;
    Some(match b {
        Button::DPadUp => 0,
        Button::DPadDown => 1,
        Button::DPadLeft => 2,
        Button::DPadRight => 3,
        Button::South => 4,
        Button::East => 5,
        Button::RightTrigger2 => 6,
        Button::West => 7,
        Button::North => 8,
        Button::RightTrigger => 9,
        Button::LeftTrigger => 10,
        Button::Start => 11,
        Button::LeftTrigger2 => 12,
        _ => return None,
    })
}

/// [`pad_slot`] for Android's key codes (`KeyEvent.KEYCODE_BUTTON_*` and
/// `KEYCODE_DPAD_*`, fixed by the platform).
#[cfg(any(target_os = "android", test))]
fn android_slot(code: i32) -> Option<usize> {
    Some(match code {
        19..=22 => code as usize - 19, // DPAD_UP, DOWN, LEFT, RIGHT
        23 | 96 => 4,                  // DPAD_CENTER, BUTTON_A
        97 => 5,                       // BUTTON_B
        105 => 6,                      // BUTTON_R2
        99 => 7,                       // BUTTON_X
        100 => 8,                      // BUTTON_Y
        103 => 9,                      // BUTTON_R1
        102 => 10,                     // BUTTON_L1
        108 => 11,                     // BUTTON_START
        104 => 12,                     // BUTTON_L2
        _ => return None,
    })
}

/// BUTTON_SELECT and BUTTON_MODE pause, as gilrs' Select and Mode do.
#[cfg(any(target_os = "android", test))]
fn android_pause(code: i32) -> bool {
    matches!(code, 109 | 110)
}

/// Slots held by a native pad's hat and triggers (`[x, y, hat x, hat y, left
/// trigger, right trigger]`).
#[cfg(any(target_os = "android", test))]
fn axis_bits(axes: [f32; 6]) -> u16 {
    let [_, _, hx, hy, lt, rt] = axes;
    let mut b = 0;
    for (slot, on) in [
        (0, hy < -0.5),
        (1, hy > 0.5),
        (2, hx < -0.5),
        (3, hx > 0.5),
        (6, rt > 0.5),
        (12, lt > 0.5),
    ] {
        set(&mut b, slot, on);
    }
    b
}

pub struct InputState {
    /// Per player: 12 keys (u d l r a b c x y z s start).
    keys: [[Key; 13]; 2],
    /// Raw masks: Buttons bits + [`START_BIT`].
    keyboard: [u16; 2],
    /// Keys pressed since the last tick: a tap shorter than a tick (or one that
    /// lands while a slow frame blocks the loop) still reaches the game once.
    taps: [u16; 2],
    gilrs: Option<gilrs::Gilrs>,
    pads: Vec<Pad>,
    pad_slot: [i32; 2],
    /// Player whose gamepad pressed Select/Back (the pad's pause button).
    pad_pause: Option<usize>,
    deadzone: f32,
    /// What each player pressed last: keyboard or its gamepad.
    device: [Device; 2],
    /// Steam Deck profile: hints start on the pad, and the pads Steam Input
    /// presents are named as the Deck's controls.
    deck: bool,
    /// Raw mask held on the on-screen pad (player 1), and its taps.
    touch: u16,
    touch_taps: u16,
    /// What the pad's macros press this tick.
    touch_macro: u16,
}

impl InputState {
    pub fn new(cfg: &config::Input) -> Self {
        let map = |k: &config::PlayerKeys| -> [Key; 13] {
            let n = k.names();
            std::array::from_fn(|i| parse_key(n[i]))
        };
        let gilrs = match gilrs::Gilrs::new() {
            Ok(g) => Some(g),
            Err(e) => {
                log::warn!("gamepads unavailable: {e}");
                None
            }
        };
        let mut s = Self {
            keys: [map(&cfg.p1), map(&cfg.p2)],
            keyboard: [0; 2],
            taps: [0; 2],
            gilrs,
            pads: Vec::new(),
            pad_slot: [cfg.gamepad_p1, cfg.gamepad_p2],
            pad_pause: None,
            deadzone: cfg.deadzone.clamp(0.1, 0.95),
            device: [Device::Keyboard; 2],
            deck: false,
            touch: 0,
            touch_taps: 0,
            touch_macro: 0,
        };
        if crate::touch::enabled() {
            s.device[0] = Device::Pad(PadKind::Touch);
        }
        if let Some(g) = &s.gilrs {
            let found: Vec<(gilrs::GamepadId, PadKind)> = g
                .gamepads()
                .map(|(id, gp)| (id, PadKind::from_name(gp.name())))
                .collect();
            for (id, kind) in found {
                s.pads.push(Pad::new(PadId::Gilrs(id), kind));
            }
            log::info!("{} gamepad(s) connected", s.pads.len());
        }
        s
    }

    /// Replace the keyboard mapping (after rebinding in the options screen).
    pub fn rebind(&mut self, cfg: &config::Input) {
        let map = |k: &config::PlayerKeys| -> [Key; 13] {
            let n = k.names();
            std::array::from_fn(|i| parse_key(n[i]))
        };
        self.keys = [map(&cfg.p1), map(&cfg.p2)];
        self.release_all();
        self.pad_slot = [cfg.gamepad_p1, cfg.gamepad_p2];
    }

    /// Keyboard event. Returns true if the key belonged to a player mapping.
    pub fn key(&mut self, key: &Key, pressed: bool) -> bool {
        let mut used = false;
        for p in 0..2 {
            for (i, k) in self.keys[p].iter().enumerate() {
                if k == key {
                    set(&mut self.keyboard[p], i, pressed);
                    if pressed {
                        set(&mut self.taps[p], i, true);
                        self.device[p] = Device::Keyboard;
                    }
                    used = true;
                }
            }
        }
        used
    }

    /// Forget every held key (the window lost focus: its releases will not come).
    pub fn release_all(&mut self) {
        self.keyboard = [0; 2];
        self.taps = [0; 2];
        self.touch = 0;
        self.touch_taps = 0;
        self.touch_macro = 0;
    }

    /// What the macros of the on-screen pad press this tick.
    pub fn set_touch_macro(&mut self, mask: u16) {
        self.touch_macro = mask;
        if mask != 0 {
            self.device[0] = Device::Pad(PadKind::Touch);
        }
    }

    /// The on-screen pad holds `mask` now (player 1's).
    pub fn set_touch(&mut self, mask: u16) {
        self.touch_taps |= mask & !self.touch;
        self.touch = mask;
        if mask != 0 {
            self.device[0] = Device::Pad(PadKind::Touch);
        }
    }

    /// The tick consumed this tick's taps.
    pub fn end_tick(&mut self) {
        self.taps = [0; 2];
        self.touch_taps = 0;
        for pad in &mut self.pads {
            pad.taps = 0;
        }
    }

    /// True when a player mapping uses this key.
    pub fn bound(&self, key: &Key) -> bool {
        self.keys.iter().flatten().any(|k| k == key)
    }

    /// Raw masks (Buttons bits + [`START_BIT`]) held on gamepads no player
    /// slot claims (they still drive menus).
    pub fn spare_pads(&self) -> u16 {
        let mut out = 0;
        for (i, pad) in self.pads.iter().enumerate() {
            if self.pad_slot.contains(&(i as i32)) {
                continue;
            }
            out |= self.pad_buttons(pad);
        }
        out
    }

    /// The device each player used last.
    pub fn devices(&self) -> [Device; 2] {
        self.device
    }

    /// The Steam Deck profile on or off: on, player 1's hints show the
    /// Deck's buttons until a key is pressed.
    pub fn set_deck(&mut self, on: bool) {
        self.deck = on;
        if on && self.device[0] == Device::Keyboard {
            self.device[0] = Device::Pad(PadKind::SteamDeck);
        }
    }

    /// Drain gamepad events.
    pub fn poll(&mut self) {
        let Some(g) = self.gilrs.as_mut() else { return };
        while let Some(ev) = g.next_event() {
            let idx = match self.pads.iter().position(|p| p.id == PadId::Gilrs(ev.id)) {
                Some(i) => i,
                None => {
                    let kind = PadKind::from_name(g.gamepad(ev.id).name());
                    self.pads.push(Pad::new(PadId::Gilrs(ev.id), kind));
                    self.pads.len() - 1
                }
            };
            let owner = self.pad_slot.iter().position(|&slot| slot == idx as i32);
            let pad = &mut self.pads[idx];
            use gilrs::{Axis, Button, EventType};
            match ev.event {
                EventType::ButtonPressed(b, _) | EventType::ButtonReleased(b, _) => {
                    let pressed = matches!(ev.event, EventType::ButtonPressed(..));
                    if let Some(s) = pad_slot(b) {
                        set(&mut pad.held, s, pressed);
                        if pressed {
                            set(&mut pad.taps, s, true);
                        }
                    }
                    if pressed && let Some(p) = owner {
                        self.device[p] = Device::Pad(deck_kind(self.deck, pad.kind));
                    }
                    if pressed && matches!(b, Button::Select | Button::Mode) {
                        self.pad_pause = owner;
                    }
                }
                EventType::AxisChanged(a, v, _) => match a {
                    Axis::LeftStickX => pad.stick[0] = v,
                    Axis::LeftStickY => pad.stick[1] = v,
                    _ => {}
                },
                EventType::Disconnected => {
                    pad.held = 0;
                    pad.taps = 0;
                    pad.stick = [0.0; 2];
                    if let Some(p) = owner {
                        self.device[p] = Device::Keyboard;
                    }
                }
                _ => {}
            }
        }
    }

    /// The native pad `id`, made when it is new.
    #[cfg(target_os = "android")]
    fn native_pad(&mut self, id: i32, name: &str) -> usize {
        let known = |p: &Pad| matches!(p.id, PadId::Native(Some(i), _) if i == id);
        if let Some(i) = self.pads.iter().position(known) {
            return i;
        }
        log::info!("gamepad connected: {name}");
        let pad = Pad::new(
            PadId::Native(Some(id), name.to_string()),
            PadKind::from_name(name),
        );
        let free = |p: &Pad| matches!(p.id, PadId::Native(None, _));
        match self.pads.iter().position(free) {
            Some(i) => {
                self.pads[i] = pad;
                i
            }
            None => {
                self.pads.push(pad);
                self.pads.len() - 1
            }
        }
    }

    #[cfg(target_os = "android")]
    fn native_press(&mut self, idx: usize, slot: usize, pressed: bool) {
        let owner = self.pad_slot.iter().position(|&s| s == idx as i32);
        let pad = &mut self.pads[idx];
        set(&mut pad.held, slot, pressed);
        if pressed {
            set(&mut pad.taps, slot, true);
            if let Some(p) = owner {
                self.device[p] = Device::Pad(pad.kind);
            }
        }
    }

    /// An Android gamepad key (`KeyEvent.KEYCODE_*`).
    #[cfg(target_os = "android")]
    pub fn native_key(&mut self, id: i32, name: &str, code: i32, pressed: bool) {
        let idx = self.native_pad(id, name);
        if let Some(slot) = android_slot(code) {
            self.native_press(idx, slot, pressed);
        } else if pressed && android_pause(code) {
            self.pad_pause = self.pad_slot.iter().position(|&s| s == idx as i32);
        }
    }

    /// An Android gamepad's axes: left stick, hat (both y down), triggers.
    #[cfg(target_os = "android")]
    pub fn native_axes(&mut self, id: i32, name: &str, axes: [f32; 6]) {
        let idx = self.native_pad(id, name);
        self.pads[idx].stick = [axes[0], -axes[1]];
        let now = axis_bits(axes);
        let was = std::mem::replace(&mut self.pads[idx].axes, now);
        for slot in (0..16).filter(|s| (now ^ was) & (1 << s) != 0) {
            self.native_press(idx, slot, now & (1 << slot) != 0);
        }
    }

    /// An Android gamepad was unplugged.
    #[cfg(target_os = "android")]
    pub fn native_gone(&mut self, id: i32) {
        for (i, pad) in self.pads.iter_mut().enumerate() {
            if let PadId::Native(at, name) = &mut pad.id
                && *at == Some(id)
            {
                log::info!("gamepad gone: {name}");
                *at = None;
                (pad.held, pad.taps, pad.axes) = (0, 0, 0);
                pad.stick = [0.0; 2];
                for p in 0..2 {
                    if self.pad_slot[p] == i as i32 {
                        self.device[p] = if p == 0 {
                            Device::Pad(PadKind::Touch)
                        } else {
                            Device::Keyboard
                        };
                    }
                }
            }
        }
    }

    /// Take a pending pad pause request: the player whose Select/Back was pressed.
    pub fn take_pause(&mut self) -> Option<usize> {
        self.pad_pause.take()
    }

    /// Connected gamepads in slot order: name, family and held raw mask
    /// (stick included, [`START_BIT`] for Start).
    pub fn pads(&self) -> Vec<(String, PadKind, u16)> {
        self.pads
            .iter()
            .filter_map(|p| {
                let name = match &p.id {
                    PadId::Gilrs(id) => {
                        let g = self.gilrs.as_ref()?;
                        g.connected_gamepad(*id)?.name().to_string()
                    }
                    PadId::Native(id, name) => id.map(|_| name.clone())?,
                };
                Some((name, p.kind, self.stick_mask(p, p.held)))
            })
            .collect()
    }

    fn stick_mask(&self, pad: &Pad, mut b: u16) -> u16 {
        let dz = self.deadzone;
        for (bit, on) in [
            (2, pad.stick[0] < -dz),
            (3, pad.stick[0] > dz),
            (0, pad.stick[1] > dz),
            (1, pad.stick[1] < -dz),
        ] {
            if on {
                b |= 1 << bit;
            }
        }
        b
    }

    /// A pad's held buttons, its stick past the deadzone and this tick's taps.
    fn pad_buttons(&self, pad: &Pad) -> u16 {
        self.stick_mask(pad, pad.held | pad.taps)
    }

    /// Raw masks for both players (keyboard OR gamepad, Buttons bits +
    /// [`START_BIT`]), including keys tapped and released since the last tick.
    pub fn raw(&self) -> [u16; 2] {
        let mut out = [0, 1].map(|p| self.keyboard[p] | self.taps[p]);
        let mut touch = self.touch | self.touch_taps;
        // a macro's directions replace the stick's, or the two would cancel
        if self.touch_macro & 15 != 0 {
            touch &= !15;
        }
        out[0] |= touch | self.touch_macro;
        for (p, o) in out.iter_mut().enumerate() {
            let slot = self.pad_slot[p];
            if slot < 0 {
                continue;
            }
            if let Some(pad) = self.pads.get(slot as usize) {
                *o |= self.pad_buttons(pad);
            }
        }
        out
    }

    /// Current fighter buttons for both players (START left out).
    #[cfg(test)]
    pub fn buttons(&self) -> [Buttons; 2] {
        self.raw().map(Buttons::from_bits)
    }
}

/// Netplay: this machine plays one fighter, on whichever seat the server
/// (or `--p2`) gave it, so both players' controls (P1 / P2 keyboard
/// layouts, both gamepad slots) drive it. Without this, the P2 seat only
/// listened to the P2 bindings: a player on its usual P1 keys or its only
/// gamepad lost buttons it had no P2 binding for (S: power charge).
pub fn seat_inputs(now: [Buttons; 2]) -> [Buttons; 2] {
    let merged = Buttons::from_bits(now[0].bits() | now[1].bits());
    [merged; 2]
}

/// Set bit `i` (order u d l r a b c x y z s start) of a raw mask.
fn set(b: &mut u16, i: usize, v: bool) {
    if v {
        *b |= 1 << i;
    } else {
        *b &= !(1 << i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Android's key codes land on the slots gilrs' buttons do, and a hat or
    /// an analog trigger holds the same ones.
    #[test]
    fn android_pads_use_the_same_slots() {
        use gilrs::Button::*;
        for (code, b) in [
            (19, DPadUp),
            (20, DPadDown),
            (21, DPadLeft),
            (22, DPadRight),
            (96, South),
            (97, East),
            (99, West),
            (100, North),
            (102, LeftTrigger),
            (103, RightTrigger),
            (104, LeftTrigger2),
            (105, RightTrigger2),
            (108, Start),
        ] {
            assert_eq!(android_slot(code), pad_slot(b), "{code}");
        }
        assert_eq!(android_slot(109), None);
        assert!(android_pause(109) && android_pause(110));
        assert_eq!(axis_bits([0.0; 6]), 0);
        assert_eq!(axis_bits([0.0, 0.0, 1.0, -1.0, 0.0, 0.0]), 0b1001);
        assert_eq!(axis_bits([0.0, 0.0, 0.0, 0.0, 1.0, 1.0]), 1 << 12 | 1 << 6);
    }

    /// The on-screen pad is player 1's, taps shorter than a tick included.
    #[test]
    fn touch_drives_player_one() {
        let mut s = InputState::new(&config::Input::default());
        s.set_touch(1 << 4);
        s.set_touch(0);
        assert_eq!(s.raw(), [1 << 4, 0], "a short tap still lands once");
        assert_eq!(s.devices()[0], Device::Pad(PadKind::Touch));
        s.end_tick();
        assert_eq!(s.raw(), [0, 0]);
        s.set_touch(START_BIT);
        s.release_all();
        assert_eq!(s.raw(), [0, 0]);
    }

    /// Steam Deck profile: hints start on the Deck's buttons, Steam Input's
    /// virtual pads are named as the Deck; a real PlayStation pad keeps its
    /// own names, and the desktop profile changes nothing.
    #[test]
    fn the_deck_profile_starts_on_the_pad() {
        let mut s = InputState::new(&config::Input::default());
        assert_eq!(s.devices()[0], Device::Keyboard);
        s.set_deck(true);
        assert_eq!(s.devices()[0], Device::Pad(PadKind::SteamDeck));
        assert_eq!(s.devices()[1], Device::Keyboard);
        assert_eq!(deck_kind(true, PadKind::Xbox), PadKind::SteamDeck);
        assert_eq!(deck_kind(true, PadKind::Generic), PadKind::SteamDeck);
        assert_eq!(deck_kind(true, PadKind::PlayStation), PadKind::PlayStation);
        assert_eq!(deck_kind(false, PadKind::Xbox), PadKind::Xbox);
        assert_eq!(
            PadKind::from_name("Steam Deck Controller"),
            PadKind::SteamDeck
        );
        assert_eq!(
            crate::keylabel::pad_cap(PadKind::SteamDeck, 9).plain(),
            "R1"
        );
    }

    #[test]
    fn a_tap_between_two_ticks_still_counts_once() {
        // default bindings: P2 moves with the arrows
        let mut s = InputState::new(&config::Input::default());
        let right = Key::Named(NamedKey::ArrowRight);
        assert!(s.bound(&right));
        // pressed and released before the tick samples the state
        s.key(&right, true);
        s.key(&right, false);
        assert!(s.buttons()[1].r, "the tap is seen");
        s.end_tick();
        assert!(!s.buttons()[1].r, "and only once");
        // a held key stays held across ticks
        s.key(&right, true);
        s.end_tick();
        assert!(s.buttons()[1].r);
        // focus loss forgets it (its release never comes)
        s.release_all();
        assert!(!s.buttons()[1].r);
    }

    #[test]
    fn start_is_apart_from_the_s_button() {
        let mut s = InputState::new(&config::Input::default());
        // P1 START (`p`): raw START bit, never a fighter button
        s.key(&Key::Character("p".into()), true);
        assert_eq!(s.raw()[0], START_BIT);
        assert_eq!(s.buttons()[0].bits(), 0, "START never reaches the fight");
        s.key(&Key::Character("p".into()), false);
        s.end_tick();
        // P1 S (`m`): the fighter's s button
        s.key(&Key::Character("m".into()), true);
        assert!(s.buttons()[0].s);
        assert_eq!(s.raw()[0] & START_BIT, 0);
    }

    #[test]
    fn a_netplay_seat_hears_every_local_control() {
        // default bindings: P1 S is `m`, P2 S is `7`
        let mut s = InputState::new(&config::Input::default());
        for (key, name) in [
            (Key::Character("m".into()), "P1 s"),
            (Key::Character("7".into()), "P2 s"),
        ] {
            s.key(&key, true);
            let seats = seat_inputs(s.buttons());
            assert!(seats[0].s && seats[1].s, "{name} reaches both seats");
            s.key(&key, false);
            s.end_tick();
        }
        // every fighter button of the P1 layout reaches the P2 seat
        let p1 = config::PlayerKeys::p1();
        for (i, name) in p1.names()[..11].iter().enumerate() {
            let key = parse_key(name);
            s.key(&key, true);
            let seat2 = seat_inputs(s.buttons())[1];
            assert_eq!(seat2.bits(), 1 << i, "{name}");
            s.key(&key, false);
            s.end_tick();
        }
    }
}

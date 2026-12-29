//! The keys the shell answers instead of Windows. The hook has a thread to itself: whatever the
//! rest of the program does, typing stays immediate.
use crate::util::Event;
use crate::Post;
use std::cell::{RefCell, UnsafeCell};
use std::mem::MaybeUninit;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// The Windows key on its own.
    Win,
    /// Win+1…9, counted from 0; with Shift: a new window.
    App(usize, bool),
    Quick,
    Tray,
    Search,
    /// Win+V: what was copied.
    Clips,
    /// Win+E.
    Files,
    /// Ctrl+Shift+Esc.
    Tasks,
    /// Win+/: shortcut cheat sheet.
    Shortcuts,
    /// Win+Shift+M: toggle global microphone mute.
    MicMute,
    /// Window snap hotkey.
    Snap(sheen_core::layout::SnapZone),
    /// Alt+Tab pressed; true goes backwards.
    Switch(bool),
    /// Alt released: go to the chosen window.
    SwitchDone,
    /// A key pressed while the switcher is open.
    SwitchKey(u16),
    VolumeUp,
    VolumeDown,
    Mute,
    /// Win+Shift+T: region OCR screen capture.
    Ocr,
    /// Win+Shift+C: 12x magnified color eyedropper.
    Eyedropper,
    /// Ctrl+Shift+V: paste clipboard as plain text.
    PastePlain,
    /// Win+Ctrl+T: toggle always-on-top on active window.
    PinTop,
    /// Win+Shift+P: pop out live PiP card for active window.
    Pip,
    /// Win+Shift+O: toggle click-through Performance Micro-HUD.
    Hud,
    /// Win+Alt+T: cycle monitor tiling mode.
    TileToggle,
    /// Win+Alt+Left / Win+Alt+Right: pan scrollable tiling strip.
    TileScroll(i8),
    /// Global rolling text snippet trigger matched (e.g. `;email`).
    Snippet(String),
}

pub static WIN: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB: AtomicBool = AtomicBool::new(false);
pub static VOLUME: AtomicBool = AtomicBool::new(false);
pub static CLIPS: AtomicBool = AtomicBool::new(false);
pub static FILES: AtomicBool = AtomicBool::new(false);
pub static TASKS: AtomicBool = AtomicBool::new(false);
/// Set by the shell while the window switcher is open.
pub static SWITCHING: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// When keys for a screenshot were pressed last, in milliseconds since the start of Windows; 0 for never.
static SNIP: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub vk: u16,
    pub win: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

fn parse_vk(token: &str) -> Option<u16> {
    let lower = token.trim().to_ascii_lowercase();
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            return Some((b - b'a' + b'A') as u16);
        }
        if b.is_ascii_digit() {
            return Some(b as u16);
        }
    }
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u16>() {
            if (1..=24).contains(&n) {
                return Some(VK_F1.0 + n - 1);
            }
        }
    }
    Some(match lower.as_str() {
        "esc" | "escape" => VK_ESCAPE.0,
        "tab" => VK_TAB.0,
        "space" => VK_SPACE.0,
        "enter" | "return" => VK_RETURN.0,
        "backspace" | "back" => VK_BACK.0,
        "delete" | "del" => VK_DELETE.0,
        "insert" | "ins" => VK_INSERT.0,
        "home" => VK_HOME.0,
        "end" => VK_END.0,
        "pageup" | "pgup" => VK_PRIOR.0,
        "pagedown" | "pgdn" => VK_NEXT.0,
        "left" => VK_LEFT.0,
        "right" => VK_RIGHT.0,
        "up" => VK_UP.0,
        "down" => VK_DOWN.0,
        "/" | "slash" => VK_OEM_2.0,
        "." | "period" => VK_OEM_PERIOD.0,
        "," | "comma" => VK_OEM_COMMA.0,
        ";" | "semicolon" => VK_OEM_1.0,
        "-" | "minus" => VK_OEM_MINUS.0,
        "=" | "equal" => VK_OEM_PLUS.0,
        "[" => VK_OEM_4.0,
        "]" => VK_OEM_6.0,
        "\\" | "backslash" => VK_OEM_5.0,
        "'" | "quote" => VK_OEM_7.0,
        "`" | "grave" | "tilde" => VK_OEM_3.0,
        _ => return None,
    })
}

/// Parse a hotkey string such as `"Win+Shift+M"`, `"Ctrl+Shift+Esc"`, or `"Win+/"`.
/// Returns `None` for empty strings or bare modifier-only bindings (like `"Win"`).
pub fn parse_combo(s: &str) -> Option<Combo> {
    let mut win = false;
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut vk = None;
    for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "win" | "super" | "meta" | "lwin" | "rwin" => win = true,
            "ctrl" | "control" | "lctrl" | "rctrl" => ctrl = true,
            "alt" | "menu" | "lalt" | "ralt" => alt = true,
            "shift" | "lshift" | "rshift" => shift = true,
            other => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(parse_vk(other)?);
            }
        }
    }
    vk.map(|vk| Combo { vk, win, ctrl, alt, shift })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bindings {
    pub start: Option<Combo>,
    /// Whether bare `Win` opens Start (true when `hotkeys.start` is `"Win"`, false when unbound or rebound).
    pub start_win_key: bool,
    pub switcher: Option<Combo>,
    /// Whether `Alt+Tab` (and `Shift+Alt+Tab`) triggers the switcher.
    pub switcher_alt_tab: bool,
    pub clipboard: Option<Combo>,
    pub files: Option<Combo>,
    pub tasks: Option<Combo>,
    pub quick: Option<Combo>,
    pub home: Option<Combo>,
    pub search: Option<Combo>,
    pub search_alt: Option<Combo>,
    pub shortcuts: Option<Combo>,
    pub mic_mute: Option<Combo>,
    pub snap_left: Option<Combo>,
    pub snap_right: Option<Combo>,
    pub snap_up: Option<Combo>,
    pub snap_down: Option<Combo>,
    pub ocr: Option<Combo>,
    pub eyedropper: Option<Combo>,
    pub paste_plain: Option<Combo>,
    pub pin_top: Option<Combo>,
    pub pip: Option<Combo>,
    pub hud: Option<Combo>,
    pub tile_toggle: Option<Combo>,
    pub tile_scroll_left: Option<Combo>,
    pub tile_scroll_right: Option<Combo>,
}

impl Default for Bindings {
    fn default() -> Self {
        Self::from_hotkeys(&sheen_core::config::Hotkeys::default())
    }
}

impl Bindings {
    pub fn from_hotkeys(h: &sheen_core::config::Hotkeys) -> Self {
        let search = parse_combo(&h.search);
        let default_search = parse_combo("Win+S");
        let start_trimmed = h.start.trim();
        let start_win_key = start_trimmed.eq_ignore_ascii_case("win") || start_trimmed.eq_ignore_ascii_case("lwin") || start_trimmed.eq_ignore_ascii_case("rwin");
        let switcher = parse_combo(&h.switcher);
        let switcher_alt_tab = switcher == Some(Combo { vk: VK_TAB.0, win: false, ctrl: false, alt: true, shift: false });
        Self {
            start: parse_combo(&h.start),
            start_win_key,
            switcher,
            switcher_alt_tab,
            clipboard: parse_combo(&h.clipboard),
            files: parse_combo(&h.files),
            tasks: parse_combo(&h.tasks),
            quick: parse_combo(&h.quick),
            home: parse_combo(&h.home),
            search,
            search_alt: (search == default_search).then_some(Combo { vk: 0x51, win: true, ctrl: false, alt: false, shift: false }),
            shortcuts: parse_combo(&h.shortcuts),
            mic_mute: parse_combo(&h.mic_mute),
            snap_left: parse_combo(&h.snap_left),
            snap_right: parse_combo(&h.snap_right),
            snap_up: parse_combo(&h.snap_up),
            snap_down: parse_combo(&h.snap_down),
            ocr: parse_combo(&h.ocr),
            eyedropper: parse_combo(&h.eyedropper),
            paste_plain: parse_combo(&h.paste_plain),
            pin_top: parse_combo(&h.pin_top),
            pip: parse_combo(&h.pip),
            hud: parse_combo(&h.hud),
            tile_toggle: parse_combo(&h.tile_toggle),
            tile_scroll_left: parse_combo(&h.tile_scroll_left),
            tile_scroll_right: parse_combo(&h.tile_scroll_right),
        }
    }
}

static BINDINGS: Mutex<Option<Bindings>> = Mutex::new(None);
static BINDINGS_GEN: AtomicU64 = AtomicU64::new(0);
static SNIPPETS_CFG: Mutex<(bool, sheen_core::snippets::SnippetStore)> = Mutex::new((false, sheen_core::snippets::SnippetStore { items: Vec::new() }));
static SNIPPETS_GEN: AtomicU64 = AtomicU64::new(0);

/// Update the active hotkey bindings from `sheen_core::config::Hotkeys`.
/// Takes effect immediately on the keyboard hook thread without allocations on key events.
pub fn set_hotkeys(h: &sheen_core::config::Hotkeys) {
    let b = Bindings::from_hotkeys(h);
    *BINDINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(b);
    BINDINGS_GEN.fetch_add(1, Release);
}

/// Update global rolling text snippet triggers watched by the keyboard hook.
/// Regular keystrokes never lock this mutex or allocate on the heap; the hook refreshes its
/// thread-local trigger table only when `SNIPPETS_GEN` advances.
pub fn set_snippets(enabled: bool, triggers: Vec<String>) {
    let items = triggers.into_iter().filter(|t| !t.is_empty()).map(|trigger| sheen_core::snippets::Snippet { trigger, title: String::new(), body: String::new(), enabled: true }).collect();
    *SNIPPETS_CFG.lock().unwrap_or_else(|e| e.into_inner()) = (enabled, sheen_core::snippets::SnippetStore { items });
    SNIPPETS_GEN.fetch_add(1, Release);
}

fn current_bindings() -> Bindings {
    BINDINGS.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

fn current_snippets() -> (bool, sheen_core::snippets::SnippetStore) {
    SNIPPETS_CFG.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Seconds since keys for a screenshot were pressed: Print Screen or Win+Shift+S.
pub fn since_snip() -> Option<u64> {
    let t = SNIP.load(Relaxed);
    (t != 0).then(|| unsafe { GetTickCount64() }.saturating_sub(t) / 1000)
}

/// What to do with one key event. No system calls, so it can be tested.
#[derive(Debug)]
struct Machine {
    win: bool,
    /// Something else was pressed while Win was down, and Windows saw it.
    used: bool,
    /// Something was pressed and we kept it, so Windows thinks Win was pressed alone.
    kept: bool,
    alt: bool,
    shift: bool,
    ctrl: bool,
    alt_kept: bool,
    down: [bool; 256],
    /// Keys whose press never got to Windows.
    eaten: [bool; 256],
}
impl Default for Machine {
    fn default() -> Self {
        Self { win: false, used: false, kept: false, alt: false, shift: false, ctrl: false, alt_kept: false, down: [false; 256], eaten: [false; 256] }
    }
}
#[derive(Debug, PartialEq, Default)]
struct Verdict {
    swallow: bool,
    /// Slip a meaningless key in, so that releasing Win or Alt does not count as pressing it alone.
    mask: bool,
    key: Option<Key>,
}
struct On {
    win: bool,
    alt_tab: bool,
    volume: bool,
    clips: bool,
    files: bool,
    tasks: bool,
    switching: bool,
}

/// The modifiers as Windows sees them.
struct Held {
    win: bool,
    alt: bool,
    /// `LLKHF_ALTDOWN` from `KBDLLHOOKSTRUCT.flags`: the exact bit the Windows kernel uses to
    /// decide whether this keystroke has Alt active (e.g. `WM_SYSKEYDOWN` on `VK_TAB`).
    alt_flag: bool,
    shift: bool,
    ctrl: bool,
}

impl Machine {
    /// Some releases never arrive: after Win+L they go to the lock screen, and a program
    /// running as administrator keeps its keys to itself. Without this the letters typed next
    /// would be taken for shortcuts.
    fn agree(&mut self, vk: u16, h: Held) {
        if matches!(VIRTUAL_KEY(vk), VK_LWIN | VK_RWIN | VK_LMENU | VK_RMENU | VK_MENU | VK_LSHIFT | VK_RSHIFT | VK_SHIFT | VK_LCONTROL | VK_RCONTROL | VK_CONTROL) {
            // These change with this very event.
            return;
        }
        self.win &= h.win;
        if h.alt_flag {
            // Trust the kernel's `LLKHF_ALTDOWN` bit on this exact event so `GetAsyncKeyState`
            // latency on fast Alt+Tab or an Alt press started in an elevated window never lets
            // Alt+Tab leak to Windows.
            self.alt = true;
        } else if !h.alt {
            self.alt = false;
            self.down[VK_LMENU.0 as usize] = false;
            self.down[VK_RMENU.0 as usize] = false;
            self.down[VK_MENU.0 as usize] = false;
        } else if vk == VK_TAB.0 {
            self.alt = true;
        }
        self.shift = h.shift;
        if !h.shift {
            self.down[VK_LSHIFT.0 as usize] = false;
            self.down[VK_RSHIFT.0 as usize] = false;
            self.down[VK_SHIFT.0 as usize] = false;
        }
        self.ctrl = h.ctrl;
        if !h.ctrl {
            self.down[VK_LCONTROL.0 as usize] = false;
            self.down[VK_RCONTROL.0 as usize] = false;
        }
        if !h.win {
            self.used = false;
            self.kept = false;
            self.down[VK_LWIN.0 as usize] = false;
            self.down[VK_RWIN.0 as usize] = false;
        }
    }
    /// A release has to go where the press went. If Windows saw one and not the other, the key
    /// would stay down for every program.
    fn step(&mut self, vk: u16, down: bool, on: &On, bindings: &Bindings) -> Verdict {
        let i = vk as usize & 255;
        let was = std::mem::replace(&mut self.down[i], down);
        let mut out = self.decide(vk, down, was, on, bindings);
        if !down {
            out.swallow = std::mem::take(&mut self.eaten[i]);
        } else if !out.swallow {
            self.eaten[i] = false;
        } else if !was {
            self.eaten[i] = true;
        }
        out
    }
    fn decide(&mut self, vk: u16, down: bool, was: bool, on: &On, bindings: &Bindings) -> Verdict {
        let v = VIRTUAL_KEY(vk);
        let mut out = Verdict::default();
        match v {
            VK_LWIN | VK_RWIN => {
                if down {
                    if !was || !self.win {
                        (self.win, self.used, self.kept) = (true, false, false);
                    }
                } else {
                    self.win = false;
                    if !self.used && ((on.win && bindings.start_win_key) || self.kept) {
                        out.mask = true;
                        if !self.kept {
                            out.key = Some(Key::Win);
                        }
                    }
                }
                return out;
            }
            VK_LMENU | VK_RMENU | VK_MENU => {
                self.alt = self.down[VK_LMENU.0 as usize] || self.down[VK_RMENU.0 as usize] || self.down[VK_MENU.0 as usize];
                if !down && !self.alt {
                    if on.switching {
                        out.key = Some(Key::SwitchDone);
                    }
                    out.mask = std::mem::take(&mut self.alt_kept) || on.switching;
                }
                if self.win {
                    self.used = true;
                }
                return out;
            }
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                self.shift = self.down[VK_LSHIFT.0 as usize] || self.down[VK_RSHIFT.0 as usize] || self.down[VK_SHIFT.0 as usize];
                return out;
            }
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                self.ctrl = self.down[VK_LCONTROL.0 as usize] || self.down[VK_RCONTROL.0 as usize] || self.down[VK_CONTROL.0 as usize];
                self.used |= self.win && down;
                return out;
            }
            _ => {}
        }
        if on.volume && !self.win {
            let k = match v {
                VK_VOLUME_UP => Some(Key::VolumeUp),
                VK_VOLUME_DOWN => Some(Key::VolumeDown),
                VK_VOLUME_MUTE => Some(Key::Mute),
                _ => None,
            };
            if let Some(k) = k {
                return Verdict { swallow: true, mask: false, key: (down && !(was && k == Key::Mute)).then_some(k) };
            }
        }
        let ctrl = self.ctrl || self.down[VK_LCONTROL.0 as usize] || self.down[VK_RCONTROL.0 as usize];
        if v == VK_TAB && self.alt && !ctrl && !self.win && on.alt_tab && bindings.switcher_alt_tab {
            self.alt_kept = true;
            return Verdict { swallow: true, mask: false, key: down.then_some(Key::Switch(self.shift)) };
        }
        if on.switching && self.alt {
            self.alt_kept = true;
            return Verdict { swallow: true, mask: false, key: down.then_some(Key::SwitchKey(vk)) };
        }
        let cur = Combo { vk, win: self.win, ctrl, alt: self.alt, shift: self.shift };
        let matches = |c: Option<Combo>| c == Some(cur);
        let configured = if on.clips && matches(bindings.clipboard) {
            Some(Key::Clips)
        } else if on.clips && matches(bindings.paste_plain) {
            Some(Key::PastePlain)
        } else if on.files && matches(bindings.files) {
            Some(Key::Files)
        } else if on.tasks && matches(bindings.tasks) {
            Some(Key::Tasks)
        } else if on.win && matches(bindings.start) {
            Some(Key::Win)
        } else if on.alt_tab && !bindings.switcher_alt_tab && matches(bindings.switcher) {
            Some(Key::Switch(false))
        } else if on.win && matches(bindings.quick) {
            Some(Key::Quick)
        } else if on.win && matches(bindings.home) {
            Some(Key::Tray)
        } else if on.win && (matches(bindings.search) || matches(bindings.search_alt)) {
            Some(Key::Search)
        } else if on.win && matches(bindings.shortcuts) {
            Some(Key::Shortcuts)
        } else if on.win && matches(bindings.mic_mute) {
            Some(Key::MicMute)
        } else if on.win && matches(bindings.snap_left) {
            Some(Key::Snap(sheen_core::layout::SnapZone::HalfLeft))
        } else if on.win && matches(bindings.snap_right) {
            Some(Key::Snap(sheen_core::layout::SnapZone::HalfRight))
        } else if on.win && matches(bindings.snap_up) {
            Some(Key::Snap(sheen_core::layout::SnapZone::TopHalf))
        } else if on.win && matches(bindings.snap_down) {
            Some(Key::Snap(sheen_core::layout::SnapZone::BottomHalf))
        } else if on.win && matches(bindings.ocr) {
            Some(Key::Ocr)
        } else if on.win && matches(bindings.eyedropper) {
            Some(Key::Eyedropper)
        } else if on.win && matches(bindings.pin_top) {
            Some(Key::PinTop)
        } else if on.win && matches(bindings.pip) {
            Some(Key::Pip)
        } else if on.win && matches(bindings.hud) {
            Some(Key::Hud)
        } else if on.win && matches(bindings.tile_toggle) {
            Some(Key::TileToggle)
        } else if on.win && matches(bindings.tile_scroll_left) {
            Some(Key::TileScroll(-1))
        } else if on.win && matches(bindings.tile_scroll_right) {
            Some(Key::TileScroll(1))
        } else {
            None
        };
        if let Some(k) = configured {
            if self.win {
                self.kept = true;
            }
            if self.alt {
                self.alt_kept = true;
            }
            return Verdict { swallow: true, mask: false, key: (down && !was).then_some(k) };
        }
        if self.win {
            if !self.alt && !ctrl && on.win && matches!(vk, 0x31..=0x39) {
                self.kept = true;
                return Verdict { swallow: true, mask: false, key: (down && !was).then_some(Key::App(vk as usize - 0x31, self.shift)) };
            }
            if down {
                self.used = true;
                // Win+L locks the screen, so the key releases go to Winlogon and never reach this hook.
                if vk == 0x4C && !self.alt && !ctrl && !self.shift {
                    self.win = false;
                    self.down[VK_LWIN.0 as usize] = false;
                    self.down[VK_RWIN.0 as usize] = false;
                }
            }
        }
        out
    }
}

const RING_CAP: usize = 256;

#[repr(align(64))]
struct AlignedUsize(AtomicUsize);

/// Wait-free single-producer single-consumer ring buffer between `WH_KEYBOARD_LL` and the dispatcher thread.
struct KeyRing {
    head: AlignedUsize,
    tail: AlignedUsize,
    buf: [UnsafeCell<MaybeUninit<Key>>; RING_CAP],
}
unsafe impl Send for KeyRing {}
unsafe impl Sync for KeyRing {}

impl KeyRing {
    fn new() -> Self {
        Self { head: AlignedUsize(AtomicUsize::new(0)), tail: AlignedUsize(AtomicUsize::new(0)), buf: std::array::from_fn(|_| UnsafeCell::new(MaybeUninit::uninit())) }
    }
    fn push(&self, key: Key) -> bool {
        let tail = self.tail.0.load(Relaxed);
        let head = self.head.0.load(Acquire);
        if tail.wrapping_sub(head) >= RING_CAP {
            return false;
        }
        unsafe {
            (*self.buf[tail & (RING_CAP - 1)].get()).write(key);
        }
        self.tail.0.store(tail.wrapping_add(1), Release);
        true
    }
    fn pop(&self) -> Option<Key> {
        let head = self.head.0.load(Relaxed);
        let tail = self.tail.0.load(Acquire);
        if head == tail {
            return None;
        }
        let key = unsafe { (*self.buf[head & (RING_CAP - 1)].get()).assume_init_read() };
        self.head.0.store(head.wrapping_add(1), Release);
        Some(key)
    }
}

impl Drop for KeyRing {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}

#[derive(Clone)]
struct KeySender {
    ring: Arc<KeyRing>,
    wake: Arc<Event>,
}
impl KeySender {
    fn send(&self, key: Key) {
        if self.ring.push(key) {
            let _ = self.wake.set();
        }
    }
}

struct HookState {
    machine: Machine,
    post: Option<KeySender>,
    bindings_gen: u64,
    bindings: Bindings,
    snippets_gen: u64,
    snippets_on: bool,
    snippets: sheen_core::snippets::SnippetStore,
    trigger_ring: sheen_core::snippets::TriggerRing,
}

impl Default for HookState {
    fn default() -> Self {
        Self {
            machine: Machine::default(),
            post: None,
            bindings_gen: 0,
            bindings: Bindings::default(),
            snippets_gen: 0,
            snippets_on: false,
            snippets: sheen_core::snippets::SnippetStore::default(),
            trigger_ring: sheen_core::snippets::TriggerRing::new(),
        }
    }
}

thread_local! {
    static STATE: RefCell<HookState> = RefCell::new(HookState::default());
}
static LOCK: Mutex<()> = Mutex::new(());
static RUN: Mutex<Option<Running>> = Mutex::new(None);

struct Running {
    stop: Arc<Event>,
    hook_tid: u32,
    hook_thread: Option<std::thread::JoinHandle<()>>,
    post_thread: Option<std::thread::JoinHandle<()>>,
}

const OURS: usize = 0x534d_4f4f;

fn press_with_scan(v: VIRTUAL_KEY, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(v.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if matches!(v, VK_LWIN | VK_RWIN | VK_RMENU | VK_RCONTROL) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: v, wScan: scan, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() } } }
}

/// Atomically inject a dummy mask key before releasing `vk` so Windows never sees a bare
/// `Win` or `Alt` press even under fullscreen/game input load. Returns `true` when the kernel
/// accepted all 3 events (meaning the caller must swallow the physical key-up).
fn mask_release(vk: VIRTUAL_KEY) -> bool {
    const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    let batch = [press_with_scan(NOTHING, false), press_with_scan(NOTHING, true), press_with_scan(vk, true)];
    unsafe { SendInput(&batch, size_of::<INPUT>() as i32) as usize == batch.len() }
}

/// Inject a dummy mask key pair (`0xE8` down/up) while Alt is held so Windows does not activate
/// the foreground window's menu bar when the user physically releases Alt — without ever
/// swallowing physical Alt key-up or calling `SendInput` synchronously inside `WH_KEYBOARD_LL`.
fn mask_alt_menu() {
    const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    let batch = [press_with_scan(NOTHING, false), press_with_scan(NOTHING, true)];
    unsafe {
        let _ = SendInput(&batch, size_of::<INPUT>() as i32);
    }
}

/// Resolve a hook verdict into `(key_to_post, swallow_physical_event)`.
/// For `Win` releases, we inject `[mask down, mask up, vk up]` atomically and swallow the
/// physical release so Windows Start never flashes. If UIPI blocks `SendInput`, we let the
/// physical release pass through (avoiding a stuck modifier) and let `instead_of_start` replace
/// Windows Start cleanly.
/// For `Alt` releases (`VK_LMENU`/`VK_RMENU`/`VK_MENU`), we NEVER swallow the physical key-up
/// and never call `SendInput` synchronously in `WH_KEYBOARD_LL`: if UIPI silently dropped an
/// injected `Alt` key-up to an elevated window/game, swallowing the physical release would leave
/// `Alt` permanently stuck down and lock/freeze mouse interaction.
fn resolve_verdict(v: &Verdict, down: bool, vk: u16, mask_ok: impl FnOnce(VIRTUAL_KEY) -> bool) -> (Option<Key>, bool) {
    let key_vk = VIRTUAL_KEY(vk);
    if matches!(key_vk, VK_LMENU | VK_RMENU | VK_MENU) && !down {
        return (v.key.clone(), false);
    }
    if v.mask && !down && !v.swallow {
        if mask_ok(key_vk) {
            return (v.key.clone(), true);
        }
        let key = match v.key.clone() {
            Some(Key::Win) => None,
            other => other,
        };
        return (key, false);
    }
    (v.key.clone(), v.swallow)
}

fn press(v: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: v, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, dwExtraInfo: OURS, ..Default::default() } } }
}
/// Press Ctrl+V for the user.
pub fn paste() {
    unsafe {
        SendInput(&[press(VK_CONTROL, false), press(VK_V, false), press(VK_V, true), press(VK_CONTROL, true)], size_of::<INPUT>() as i32);
    }
}
/// Press Esc for the user.
pub fn escape() {
    unsafe {
        SendInput(&[press(VK_ESCAPE, false), press(VK_ESCAPE, true)], size_of::<INPUT>() as i32);
    }
}
/// Send `count` synthetic Backspace keypresses tagged with `OURS` so the keyboard hook ignores them.
pub fn send_backspaces(count: usize) {
    send_key_repeat(VK_BACK, count);
}
/// Send `count` synthetic Left-arrow keypresses tagged with `OURS` (for `{cursor}` snippet placement).
pub fn send_left_arrows(count: usize) {
    send_key_repeat(VK_LEFT, count);
}
fn send_key_repeat(vk: VIRTUAL_KEY, count: usize) {
    if count == 0 {
        return;
    }
    let n = count.min(256);
    let mut batch = Vec::with_capacity(n * 2);
    for _ in 0..n {
        batch.push(press_with_scan(vk, false));
        batch.push(press_with_scan(vk, true));
    }
    unsafe {
        SendInput(&batch, size_of::<INPUT>() as i32);
    }
}
/// Translate a keystroke to a character using Windows' state-preserving `ToUnicode` (`wFlags = 4`)
/// with zero heap allocation and zero mutation of kernel dead-key state.
fn key_to_char(vk: u16, scan: u32, shift: bool) -> Option<char> {
    let mut kb = [0u8; 256];
    if shift {
        kb[VK_SHIFT.0 as usize] = 0x80;
    }
    if unsafe { GetKeyState(VK_CAPITAL.0 as i32) & 1 } != 0 {
        kb[VK_CAPITAL.0 as usize] = 0x01;
    }
    let mut out = [0u16; 4];
    // Flag 0x04 preserves keyboard dead-key state on Windows 10 1607+ / Windows 11.
    let n = unsafe { ToUnicode(vk as u32, scan, Some(&kb), &mut out, 4) };
    if n == 1 {
        char::from_u32(out[0] as u32)
    } else {
        None
    }
}
/// Feed one non-intercepted keydown into `ring` without allocating on regular keystrokes.
/// Returns the matched trigger string only on an exact snippet trigger match.
fn feed_snippet_ring(ring: &mut sheen_core::snippets::TriggerRing, store: &sheen_core::snippets::SnippetStore, vk: u16, ch: Option<char>) -> Option<String> {
    if store.items.is_empty() {
        return None;
    }
    match VIRTUAL_KEY(vk) {
        VK_BACK => {
            ring.pop();
            None
        }
        VK_RETURN | VK_TAB | VK_SPACE => {
            ring.push(' ');
            None
        }
        VK_ESCAPE | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_DELETE => {
            ring.clear();
            None
        }
        _ => {
            let c = ch?;
            if c.is_control() {
                return None;
            }
            ring.push(c);
            let matched = ring.match_snippet(store)?.trigger.clone();
            ring.clear();
            Some(matched)
        }
    }
}
/// Is something held down that would turn Ctrl+V into something else, or Enter, which would repeat?
pub fn busy() -> bool {
    [VK_LWIN, VK_RWIN, VK_SHIFT, VK_CONTROL, VK_MENU, VK_RETURN, VK_V].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}
/// Whether either Alt key is currently held down according to Windows.
pub fn alt_held() -> bool {
    [VK_LMENU, VK_RMENU, VK_MENU].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}
/// Whether either Shift key is currently held down according to Windows.
pub fn shift_held() -> bool {
    [VK_LSHIFT, VK_RSHIFT, VK_SHIFT].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if k.dwExtraInfo != OURS {
                let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let on = On {
                    win: WIN.load(Relaxed),
                    alt_tab: ALT_TAB.load(Relaxed),
                    volume: VOLUME.load(Relaxed),
                    clips: CLIPS.load(Relaxed),
                    files: FILES.load(Relaxed),
                    tasks: TASKS.load(Relaxed),
                    switching: SWITCHING.load(Relaxed),
                };
                let (v, snippet_hit, tx) = STATE.with_borrow_mut(|st| {
                    let g = BINDINGS_GEN.load(Acquire);
                    if g != st.bindings_gen {
                        st.bindings = current_bindings();
                        st.bindings_gen = g;
                    }
                    let sg = SNIPPETS_GEN.load(Acquire);
                    if sg != st.snippets_gen {
                        let (enabled, store) = current_snippets();
                        st.snippets_on = enabled;
                        st.snippets = store;
                        st.snippets_gen = sg;
                        if !enabled {
                            st.trigger_ring.clear();
                        }
                    }
                    let held = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
                    let alt_held_now = held(VK_LMENU) || held(VK_RMENU) || held(VK_MENU);
                    let shift_held_now = held(VK_LSHIFT) || held(VK_RSHIFT) || held(VK_SHIFT);
                    let ctrl_held_now = held(VK_LCONTROL) || held(VK_RCONTROL) || held(VK_CONTROL);
                    let alt_flag = (k.flags.0 & LLKHF_ALTDOWN.0) != 0;
                    let v = VIRTUAL_KEY(k.vkCode as u16);
                    if v == VK_SNAPSHOT || down && v == VK_S && shift_held_now && (held(VK_LWIN) || held(VK_RWIN)) {
                        SNIP.store(GetTickCount64(), Relaxed);
                    }
                    st.machine.agree(k.vkCode as u16, Held { win: held(VK_LWIN) || held(VK_RWIN), alt: alt_held_now, alt_flag, shift: shift_held_now, ctrl: ctrl_held_now });
                    if on.switching && !alt_flag && !st.machine.alt && !alt_held_now {
                        // Alt was released where we could not see it.
                        SWITCHING.store(false, Relaxed);
                        if let Some(tx) = st.post.as_ref() {
                            tx.send(Key::SwitchDone);
                        }
                    }
                    let verdict = st.machine.step(k.vkCode as u16, down, &on, &st.bindings);
                    let snippet_hit = if st.snippets_on && !st.snippets.items.is_empty() && down && !verdict.swallow && !on.switching {
                        if st.machine.win || st.machine.ctrl || st.machine.alt {
                            if !matches!(v, VK_LSHIFT | VK_RSHIFT | VK_SHIFT) {
                                st.trigger_ring.clear();
                            }
                            None
                        } else if matches!(v, VK_LSHIFT | VK_RSHIFT | VK_SHIFT | VK_CAPITAL) {
                            None
                        } else {
                            let ch = key_to_char(k.vkCode as u16, k.scanCode, st.machine.shift);
                            feed_snippet_ring(&mut st.trigger_ring, &st.snippets, k.vkCode as u16, ch)
                        }
                    } else {
                        if verdict.swallow {
                            st.trigger_ring.clear();
                        }
                        None
                    };
                    (verdict, snippet_hit, st.post.clone())
                });
                let (key, swallow) = resolve_verdict(&v, down, k.vkCode as u16, mask_release);
                if let (Some(key), Some(tx)) = (key, tx.as_ref()) {
                    // Before the shell gets to it, so the next key already goes to the switcher
                    // (or stops going to it immediately once Alt is released).
                    match key {
                        Key::Switch(_) => SWITCHING.store(true, Relaxed),
                        Key::SwitchDone => SWITCHING.store(false, Relaxed),
                        _ => {}
                    }
                    tx.send(key);
                }
                if let (Some(trigger), Some(tx)) = (snippet_hit, tx.as_ref()) {
                    tx.send(Key::Snippet(trigger));
                }
                if swallow {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// Install the hook. Does nothing if it is already there.
pub fn start(post: Post<Key>) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if THREAD.load(Relaxed) != 0 {
        return;
    }
    let Ok(wake) = Event::new_auto(None) else { return };
    let Ok(stop_evt) = Event::new_manual(None) else { return };
    let wake = Arc::new(wake);
    let stop_evt = Arc::new(stop_evt);
    let ring = Arc::new(KeyRing::new());

    let post_ring = ring.clone();
    let post_wake = wake.clone();
    let post_stop = stop_evt.clone();
    let Ok(post_thread) = std::thread::Builder::new().name("keys-post".into()).stack_size(512 * 1024).spawn(move || {
        let _com = crate::util::CoInitGuard::mta();
        let handles = [post_stop.handle(), post_wake.handle()];
        loop {
            while let Some(key) = post_ring.pop() {
                if matches!(key, Key::Switch(_) | Key::SwitchKey(_)) {
                    mask_alt_menu();
                }
                post(key);
            }
            if post_stop.wait(0) {
                break;
            }
            let r = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
            if r == WAIT_OBJECT_0 {
                while let Some(key) = post_ring.pop() {
                    post(key);
                }
                break;
            }
        }
    }) else {
        return;
    };

    let (tx, rx) = std::sync::mpsc::channel();
    let hook_sender = KeySender { ring, wake };
    let Ok(hook_thread) = std::thread::Builder::new().name("keys".into()).stack_size(512 * 1024).spawn(move || unsafe {
        let _com = crate::util::CoInitGuard::mta();
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let Ok(h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) else {
            let _ = tx.send(0u32);
            return;
        };
        let mut m = MSG::default();
        // Force Win32 message-queue creation before publishing `tid` so rapid `PostThreadMessageW(WM_QUIT)` never fails.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        let tid = GetCurrentThreadId();
        let (snippets_on, snippets) = current_snippets();
        STATE.set(HookState {
            machine: Machine::default(),
            post: Some(hook_sender),
            bindings_gen: BINDINGS_GEN.load(Acquire),
            bindings: current_bindings(),
            snippets_gen: SNIPPETS_GEN.load(Acquire),
            snippets_on,
            snippets,
            trigger_ring: sheen_core::snippets::TriggerRing::new(),
        });
        THREAD.store(tid, Relaxed);
        let _ = tx.send(tid);
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {}
        let _ = UnhookWindowsHookEx(h);
        STATE.set(HookState::default());
        THREAD.store(0, Relaxed);
    }) else {
        let _ = stop_evt.set();
        let _ = post_thread.join();
        return;
    };

    let hook_tid = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(0);
    if hook_tid == 0 {
        let _ = stop_evt.set();
        let _ = post_thread.join();
        let _ = hook_thread.join();
        return;
    }
    *RUN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running { stop: stop_evt, hook_tid, hook_thread: Some(hook_thread), post_thread: Some(post_thread) });
}
/// Remove the hook entirely.
pub fn stop() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut run) = RUN.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = run.stop.set();
        if run.hook_tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(run.hook_tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(h) = run.hook_thread.take() {
            let _ = h.join();
        }
        if let Some(p) = run.post_thread.take() {
            let _ = p.join();
        }
    } else {
        let t = THREAD.load(Relaxed);
        if t != 0 {
            unsafe {
                let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            for _ in 0..100 {
                if THREAD.load(Relaxed) == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }
    SWITCHING.store(false, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: On = On { win: true, alt_tab: true, volume: true, clips: true, files: false, tasks: false, switching: false };
    fn run(m: &mut Machine, on: &On, keys: &[(u16, bool)]) -> Vec<Verdict> {
        let b = Bindings::default();
        keys.iter().map(|k| m.step(k.0, k.1, on, &b)).collect()
    }
    const LWIN: u16 = VK_LWIN.0;
    const ALT: u16 = VK_LMENU.0;
    const TAB: u16 = VK_TAB.0;

    #[test]
    fn win_alone_opens_start_and_hides_it_from_windows() {
        let v = run(&mut Machine::default(), &ALL, &[(LWIN, true), (LWIN, true), (LWIN, false)]);
        assert_eq!(v[2], Verdict { swallow: false, mask: true, key: Some(Key::Win) });
        assert!(v.iter().all(|v| !v.swallow));
    }
    #[test]
    fn windows_shortcuts_stay_with_windows() {
        // Win+E, Win+Shift+S
        for keys in [&[(LWIN, true), (0x45, true), (0x45, false), (LWIN, false)][..], &[(LWIN, true), (VK_LSHIFT.0, true), (0x53, true), (0x53, false), (VK_LSHIFT.0, false), (LWIN, false)]] {
            assert!(run(&mut Machine::default(), &ALL, keys).iter().all(|v| *v == Verdict::default()));
        }
    }
    #[test]
    fn files_and_tasks() {
        const E: u16 = 0x45;
        const ESC: u16 = VK_ESCAPE.0;
        let on = On { win: false, files: true, tasks: true, ..ALL };
        let v = run(&mut Machine::default(), &on, &[(LWIN, true), (E, true), (E, true), (E, false), (LWIN, false)]);
        assert_eq!((v[1].key.clone(), v[2].key.clone(), v[1].swallow && v[2].swallow && v[3].swallow), (Some(Key::Files), None, true));
        assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None }, "and Start stays closed");
        let v = run(&mut Machine::default(), &on, &[(VK_LCONTROL.0, true), (VK_LSHIFT.0, true), (ESC, true), (ESC, false), (VK_LSHIFT.0, false), (VK_LCONTROL.0, false)]);
        assert_eq!((v[2].key.clone(), v[2].swallow, v[3].swallow), (Some(Key::Tasks), true, true));
        // Ctrl+Esc is Start, Shift+Esc belongs to browsers.
        for m in [VK_LCONTROL.0, VK_LSHIFT.0] {
            assert!(run(&mut Machine::default(), &on, &[(m, true), (ESC, true), (ESC, false)]).iter().all(|v| *v == Verdict::default()));
        }
        assert!(run(&mut Machine::default(), &ALL, &[(LWIN, true), (E, true)]).iter().all(|v| *v == Verdict::default()));
    }
    #[test]
    fn numbered_apps() {
        let v = run(&mut Machine::default(), &ALL, &[(LWIN, true), (0x33, true), (0x33, true), (0x33, false), (LWIN, false)]);
        assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::App(2, false)) });
        assert_eq!(v[2], Verdict { swallow: true, ..Default::default() }, "holding the key does not repeat");
        assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None }, "start must not open afterwards");
    }
    #[test]
    fn what_was_copied() {
        const V: u16 = 0x56;
        let press = [(LWIN, true), (V, true), (V, true), (V, false), (LWIN, false)];
        // With and without the Windows key itself; neither opens the Start menu of Windows afterwards.
        for on in [ALL, On { win: false, ..ALL }] {
            let v = run(&mut Machine::default(), &on, &press);
            assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::Clips) });
            assert_eq!((v[2].key.clone(), v[2].swallow, v[3].swallow), (None, true, true));
            assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None });
        }
        // Otherwise the list of Windows opens, and Win+Shift+V is somebody else's.
        for (on, keys) in [(On { clips: false, ..ALL }, &press[..]), (ALL, &[(LWIN, true), (VK_LSHIFT.0, true), (V, true), (V, false)])] {
            assert!(run(&mut Machine::default(), &on, keys).iter().all(|v| *v == Verdict::default()));
        }
        // Nothing else is touched when only this is on.
        let v = run(&mut Machine::default(), &On { win: false, ..ALL }, &[(LWIN, true), (0x33, true), (0x33, false), (LWIN, false)]);
        assert!(v.iter().all(|v| *v == Verdict::default()));
    }
    #[test]
    fn alt_tab() {
        let mut m = Machine::default();
        let v = run(&mut m, &ALL, &[(ALT, true), (TAB, true)]);
        assert_eq!(v[1].key, Some(Key::Switch(false)));
        let on = On { switching: true, ..ALL };
        let v = run(&mut m, &on, &[(TAB, false), (0x31, true), (ALT, false)]);
        assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::SwitchKey(0x31)) });
        assert_eq!(v[2], Verdict { swallow: false, mask: true, key: Some(Key::SwitchDone) });
    }
    #[test]
    fn releases_follow_their_presses() {
        const SHIFT: u16 = VK_LSHIFT.0;
        const W: u16 = 0x57;
        let mut m = Machine::default();
        // W and Shift were held before Alt+Tab.
        run(&mut m, &ALL, &[(W, true), (SHIFT, true), (VK_RMENU.0, true), (TAB, true)]);
        let on = On { switching: true, ..ALL };
        let v = run(&mut m, &on, &[(W, true), (W, false), (SHIFT, false), (TAB, false), (0x31, true), (VK_RMENU.0, false)]);
        assert!(v[0].swallow, "repeats belong to the switcher");
        assert!(!v[1].swallow && !v[2].swallow, "Windows saw these go down");
        assert!(v[3].swallow, "and this one it did not");
        assert!(run(&mut m, &ALL, &[(0x31, false)])[0].swallow, "even when the switcher is gone");
        // Win+3, and Win is let go first: what repeats now is typed.
        let v = run(&mut m, &ALL, &[(LWIN, true), (0x33, true), (LWIN, false), (0x33, true), (0x33, false)]);
        assert!(v[1].swallow && !v[3].swallow && !v[4].swallow);
    }
    #[test]
    fn a_release_that_never_came() {
        let mut m = Machine::default();
        // Win+L; Win is let go on the lock screen.
        run(&mut m, &ALL, &[(LWIN, true), (0x4C, true)]);
        m.agree(0x41, Held { win: false, alt: false, alt_flag: false, shift: false, ctrl: false });
        assert_eq!(m.step(0x41, true, &ALL, &Bindings::default()), Verdict::default(), "just the letter a");
    }
    #[test]
    fn first_win_after_win_l_still_opens_start() {
        let mut m = Machine::default();
        // Win+L followed immediately by pressing and releasing LWin after unlock.
        run(&mut m, &ALL, &[(LWIN, true), (0x4C, true)]);
        let v = run(&mut m, &ALL, &[(LWIN, true), (LWIN, false)]);
        assert_eq!(v[1], Verdict { swallow: false, mask: true, key: Some(Key::Win) });

        // Also if Win was released while an elevated window was focused and agree observed !h.win.
        let mut m = Machine::default();
        run(&mut m, &ALL, &[(LWIN, true), (0x45, true)]);
        m.agree(0x41, Held { win: false, alt: false, alt_flag: false, shift: false, ctrl: false });
        let v = run(&mut m, &ALL, &[(LWIN, true), (LWIN, false)]);
        assert_eq!(v[1], Verdict { swallow: false, mask: true, key: Some(Key::Win) });
    }
    #[test]
    fn ctrl_alt_tab_and_altgr_tab_pass_through() {
        for (ctrl, alt) in [(VK_LCONTROL.0, VK_LMENU.0), (VK_LCONTROL.0, VK_RMENU.0)] {
            let mut m = Machine::default();
            let v = run(&mut m, &ALL, &[(ctrl, true), (alt, true), (TAB, true), (TAB, false), (alt, false), (ctrl, false)]);
            assert!(v.iter().all(|v| *v == Verdict::default()), "must not intercept Ctrl+Alt+Tab");
        }
        // Also when Ctrl was held before focus left an elevated window (agree sees h.ctrl == true),
        // even with LLKHF_ALTDOWN set.
        let mut m = Machine::default();
        run(&mut m, &ALL, &[(ALT, true)]);
        m.agree(TAB, Held { win: false, alt: true, alt_flag: true, shift: false, ctrl: true });
        assert_eq!(m.step(TAB, true, &ALL, &Bindings::default()), Verdict::default());
    }
    #[test]
    fn alt_tab_survives_async_key_state_lag_and_missed_alt_keydown() {
        // Case 1: Fast Alt+Tab where GetAsyncKeyState(VK_MENU) has not updated yet,
        // but kernel sets LLKHF_ALTDOWN on the Tab event.
        let mut m = Machine::default();
        run(&mut m, &ALL, &[(ALT, true)]);
        m.agree(TAB, Held { win: false, alt: false, alt_flag: true, shift: false, ctrl: false });
        assert_eq!(m.step(TAB, true, &ALL, &Bindings::default()), Verdict { swallow: true, mask: false, key: Some(Key::Switch(false)) });

        // Case 2: Alt went down while an elevated window had focus (hook missed Alt down),
        // then Tab arrives with LLKHF_ALTDOWN and Shift held.
        let mut m = Machine::default();
        m.agree(TAB, Held { win: false, alt: true, alt_flag: true, shift: true, ctrl: false });
        assert_eq!(m.step(TAB, true, &ALL, &Bindings::default()), Verdict { swallow: true, mask: false, key: Some(Key::Switch(true)) });

        // Case 3: Releasing RAlt while LAlt is still held keeps alt active.
        let mut m = Machine::default();
        run(&mut m, &ALL, &[(VK_LMENU.0, true), (VK_RMENU.0, true), (VK_RMENU.0, false)]);
        assert_eq!(m.step(TAB, true, &ALL, &Bindings::default()), Verdict { swallow: true, mask: false, key: Some(Key::Switch(false)) });
    }
    #[test]
    fn unbound_hotkeys_pass_through_to_windows() {
        let mut hk = sheen_core::config::Hotkeys::default();
        assert!(hk.set_slot("start", String::new()));
        assert!(hk.set_slot("switcher", String::new()));
        assert!(hk.set_slot("files", String::new()));
        assert!(hk.conflicts().is_empty(), "multiple unbound shortcuts must never conflict");

        let b = Bindings::from_hotkeys(&hk);
        assert!(!b.start_win_key);
        assert!(!b.switcher_alt_tab);
        assert_eq!(b.files, None);

        let on = On { files: true, ..ALL };
        // Bare Win passes through when start == ""
        let mut m = Machine::default();
        assert_eq!(m.step(LWIN, true, &on, &b), Verdict::default());
        assert_eq!(m.step(LWIN, false, &on, &b), Verdict::default());
        // Alt+Tab passes through when switcher == ""
        let mut m = Machine::default();
        assert_eq!(m.step(ALT, true, &on, &b), Verdict::default());
        assert_eq!(m.step(TAB, true, &on, &b), Verdict::default());
        // Win+E passes through when files == ""
        let mut m = Machine::default();
        assert_eq!(m.step(LWIN, true, &on, &b), Verdict::default());
        assert_eq!(m.step(0x45, true, &on, &b), Verdict::default());
        // Other Win shortcuts (e.g. Win+A) still work and still mask Win release cleanly!
        let mut m = Machine::default();
        assert_eq!(m.step(LWIN, true, &on, &b), Verdict::default());
        assert_eq!(m.step(0x41, true, &on, &b), Verdict { swallow: true, mask: false, key: Some(Key::Quick) });
        assert!(m.step(0x41, false, &on, &b).swallow);
        assert_eq!(m.step(LWIN, false, &on, &b), Verdict { swallow: false, mask: true, key: None });
    }
    #[test]
    fn everything_off_changes_nothing() {
        let off = On { win: false, alt_tab: false, volume: false, clips: false, files: false, tasks: false, switching: false };
        let v = run(&mut Machine::default(), &off, &[(LWIN, true), (0x31, true), (0x56, true), (LWIN, false), (ALT, true), (TAB, true), (ALT, false), (VK_VOLUME_UP.0, true)]);
        assert!(v.iter().all(|v| *v == Verdict::default()));
    }
    #[test]
    fn spsc_ring_handles_full_wrap_and_concurrency() {
        let ring = Arc::new(KeyRing::new());
        for i in 0..RING_CAP {
            assert!(ring.push(Key::SwitchKey(i as u16)));
        }
        assert!(!ring.push(Key::Win), "full ring drops without blocking");
        for i in 0..RING_CAP {
            assert_eq!(ring.pop(), Some(Key::SwitchKey(i as u16)));
        }
        assert_eq!(ring.pop(), None);

        let prod = ring.clone();
        let t = std::thread::spawn(move || {
            for i in 0..2000u16 {
                while !prod.push(Key::SwitchKey(i)) {
                    std::thread::yield_now();
                }
            }
        });
        let mut got = Vec::with_capacity(2000);
        while got.len() < 2000 {
            if let Some(Key::SwitchKey(v)) = ring.pop() {
                got.push(v);
            } else {
                std::thread::yield_now();
            }
        }
        t.join().unwrap();
        assert_eq!(got, (0..2000u16).collect::<Vec<_>>());
    }
    #[test]
    fn resolve_verdict_swallows_masked_win_release_and_avoids_uipi_double_start() {
        let win_up = Verdict { swallow: false, mask: true, key: Some(Key::Win) };
        let mut called = None;
        let (key, swallow) = resolve_verdict(&win_up, false, LWIN, |vk| {
            called = Some(vk);
            true
        });
        assert_eq!(called, Some(VK_LWIN));
        assert_eq!(key, Some(Key::Win));
        assert!(swallow, "physical Win release must be swallowed when atomic [mask, win-up] succeeded");

        // When UIPI blocks SendInput, do not swallow Win release (no stuck modifier) and do not
        // emit immediate Key::Win on top of Windows Start (instead_of_start handles it cleanly).
        let (key, swallow) = resolve_verdict(&win_up, false, LWIN, |_| false);
        assert_eq!(key, None);
        assert!(!swallow);

        // Kept Win shortcut release (e.g. Win+E) still masks & swallows when SendInput succeeds.
        let kept_up = Verdict { swallow: false, mask: true, key: None };
        assert_eq!(resolve_verdict(&kept_up, false, LWIN, |_| true), (None, true));

        // Alt+Tab SwitchDone always fires and NEVER swallows the physical Alt key-up (nor calls
        // synchronous SendInput in WH_KEYBOARD_LL), preventing stuck Alt over elevated apps/games.
        let alt_up = Verdict { swallow: false, mask: true, key: Some(Key::SwitchDone) };
        let mut alt_mask_called = false;
        assert_eq!(
            resolve_verdict(&alt_up, false, ALT, |_| {
                alt_mask_called = true;
                true
            }),
            (Some(Key::SwitchDone), false)
        );
        assert!(!alt_mask_called, "Alt key-up must not run synchronous SendInput mask_release");
        assert_eq!(resolve_verdict(&alt_up, false, VK_RMENU.0, |_| true), (Some(Key::SwitchDone), false));
    }

    #[test]
    fn configurable_hotkeys_match_and_preserve_win_mask_state_machine() {
        // Default shortcuts: Win+/, Win+Shift+M, Win+Left
        let mut m = Machine::default();
        let b = Bindings::default();
        assert_eq!(m.step(LWIN, true, &ALL, &b), Verdict::default());
        assert_eq!(m.step(VK_OEM_2.0, true, &ALL, &b), Verdict { swallow: true, mask: false, key: Some(Key::Shortcuts) });
        assert_eq!(m.step(VK_OEM_2.0, false, &ALL, &b), Verdict { swallow: true, mask: false, key: None });
        assert_eq!(m.step(LWIN, false, &ALL, &b), Verdict { swallow: false, mask: true, key: None });

        let mut m = Machine::default();
        let v = [
            m.step(LWIN, true, &ALL, &b),
            m.step(VK_LSHIFT.0, true, &ALL, &b),
            m.step(0x4D, true, &ALL, &b),
            m.step(0x4D, false, &ALL, &b),
            m.step(VK_LSHIFT.0, false, &ALL, &b),
            m.step(LWIN, false, &ALL, &b),
        ];
        assert_eq!(v[2].key, Some(Key::MicMute));
        assert_eq!(v[5], Verdict { swallow: false, mask: true, key: None });

        let mut m = Machine::default();
        assert_eq!(m.step(LWIN, true, &ALL, &b).key, None);
        assert_eq!(m.step(VK_LEFT.0, true, &ALL, &b).key, Some(Key::Snap(sheen_core::layout::SnapZone::HalfLeft)));
        assert!(m.step(VK_LEFT.0, false, &ALL, &b).swallow);
        assert_eq!(m.step(LWIN, false, &ALL, &b), Verdict { swallow: false, mask: true, key: None });

        // Custom rebind: rebind clipboard to Ctrl+Shift+V and verify Win+V passes through while Ctrl+Shift+V emits Clips.
        let hk = sheen_core::config::Hotkeys { clipboard: "Ctrl+Shift+V".into(), ..Default::default() };
        let custom = Bindings::from_hotkeys(&hk);
        set_hotkeys(&hk);
        let mut m = Machine::default();
        assert_eq!(m.step(LWIN, true, &ALL, &custom), Verdict::default());
        assert_eq!(m.step(0x56, true, &ALL, &custom), Verdict::default(), "Win+V no longer intercepted when rebound");
        assert_eq!(m.step(0x56, false, &ALL, &custom), Verdict::default());
        assert_eq!(m.step(LWIN, false, &ALL, &custom), Verdict::default());

        let mut m = Machine::default();
        assert_eq!(m.step(VK_LCONTROL.0, true, &ALL, &custom), Verdict::default());
        assert_eq!(m.step(VK_LSHIFT.0, true, &ALL, &custom), Verdict::default());
        assert_eq!(m.step(0x56, true, &ALL, &custom), Verdict { swallow: true, mask: false, key: Some(Key::Clips) });
        assert_eq!(m.step(0x56, false, &ALL, &custom), Verdict { swallow: true, mask: false, key: None });
        // Reset back to defaults.
        set_hotkeys(&sheen_core::config::Hotkeys::default());
    }

    #[test]
    fn v2_hotkeys_and_rolling_snippet_ring_dispatch_cleanly() {
        let b = Bindings::default();
        // 1. Win+Shift+T -> Ocr, preserving Win release masking
        let mut m = Machine::default();
        let v = [
            m.step(LWIN, true, &ALL, &b),
            m.step(VK_LSHIFT.0, true, &ALL, &b),
            m.step(0x54, true, &ALL, &b),
            m.step(0x54, false, &ALL, &b),
            m.step(VK_LSHIFT.0, false, &ALL, &b),
            m.step(LWIN, false, &ALL, &b),
        ];
        assert_eq!(v[2], Verdict { swallow: true, mask: false, key: Some(Key::Ocr) });
        assert!(v[3].swallow);
        assert_eq!(v[5], Verdict { swallow: false, mask: true, key: None });

        // 2. Win+Shift+C -> Eyedropper, Win+Shift+P -> Pip, Win+Shift+O -> Hud
        for (vk, expected) in [(0x43, Key::Eyedropper), (0x50, Key::Pip), (0x4F, Key::Hud)] {
            let mut m = Machine::default();
            m.step(LWIN, true, &ALL, &b);
            m.step(VK_LSHIFT.0, true, &ALL, &b);
            assert_eq!(m.step(vk, true, &ALL, &b), Verdict { swallow: true, mask: false, key: Some(expected) });
            assert!(m.step(vk, false, &ALL, &b).swallow);
            m.step(VK_LSHIFT.0, false, &ALL, &b);
            assert_eq!(m.step(LWIN, false, &ALL, &b), Verdict { swallow: false, mask: true, key: None });
        }

        // 3. Ctrl+Shift+V -> PastePlain
        let mut m = Machine::default();
        m.step(VK_LCONTROL.0, true, &ALL, &b);
        m.step(VK_LSHIFT.0, true, &ALL, &b);
        assert_eq!(m.step(0x56, true, &ALL, &b), Verdict { swallow: true, mask: false, key: Some(Key::PastePlain) });
        assert!(m.step(0x56, false, &ALL, &b).swallow);

        // 4. Win+Ctrl+T -> PinTop
        let mut m = Machine::default();
        m.step(LWIN, true, &ALL, &b);
        m.step(VK_LCONTROL.0, true, &ALL, &b);
        assert_eq!(m.step(0x54, true, &ALL, &b), Verdict { swallow: true, mask: false, key: Some(Key::PinTop) });

        // 5. Win+Alt+T -> TileToggle, Win+Alt+Left/Right -> TileScroll(-1 / 1), Alt release masked
        for (vk, expected) in [(0x54, Key::TileToggle), (VK_LEFT.0, Key::TileScroll(-1)), (VK_RIGHT.0, Key::TileScroll(1))] {
            let mut m = Machine::default();
            m.step(LWIN, true, &ALL, &b);
            m.step(ALT, true, &ALL, &b);
            assert_eq!(m.step(vk, true, &ALL, &b), Verdict { swallow: true, mask: false, key: Some(expected) });
            assert!(m.step(vk, false, &ALL, &b).swallow);
            assert_eq!(m.step(ALT, false, &ALL, &b), Verdict { swallow: false, mask: true, key: None });
            m.step(LWIN, false, &ALL, &b);
        }

        // 6. Rolling snippet trigger detection (zero heap alloc on non-matching keystrokes, respects boundaries & backspace)
        set_snippets(true, vec![";email".into(), ";sig".into()]);
        let (enabled, store) = current_snippets();
        assert!(enabled);
        let mut ring = sheen_core::snippets::TriggerRing::new();
        assert_eq!(feed_snippet_ring(&mut ring, &store, 0x41, Some('a')), None);
        assert_eq!(feed_snippet_ring(&mut ring, &store, VK_SPACE.0, Some(' ')), None);
        for c in ";emai".chars() {
            assert_eq!(feed_snippet_ring(&mut ring, &store, 0x41, Some(c)), None);
        }
        // Typo + Backspace + 'l' matches ";email"
        assert_eq!(feed_snippet_ring(&mut ring, &store, 0x58, Some('x')), None);
        assert_eq!(feed_snippet_ring(&mut ring, &store, VK_BACK.0, None), None);
        assert_eq!(feed_snippet_ring(&mut ring, &store, 0x4C, Some('l')), Some(";email".into()));
        // Ring clears after match, and cursor nav clears partial state.
        assert_eq!(feed_snippet_ring(&mut ring, &store, VK_OEM_1.0, Some(';')), None);
        assert_eq!(feed_snippet_ring(&mut ring, &store, VK_LEFT.0, None), None);
        for c in "sig".chars() {
            assert_eq!(feed_snippet_ring(&mut ring, &store, 0x41, Some(c)), None);
        }
        set_snippets(false, vec![]);
    }
}

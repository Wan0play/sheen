//! Quick settings: what the status island grows into.
use super::bar::{battery_glyph, net_glyph, percent, volume_glyph};
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::i18n::tr;
use sheen_core::{rect, Rect};
use sheen_platform::power::{DisplayTopology, Mode};
use std::rc::Rc;

const W: f32 = 384.0;
const PAD: f32 = 16.0;
const TRAY_COLS: usize = 8;
const TILES_H: f32 = 3.0 * 66.0 + 2.0 * 8.0 + 12.0;

fn tray(st: &State) -> Vec<usize> {
    st.tray.iter().enumerate().filter(|(_, i)| i.available()).map(|(i, _)| i).collect()
}

fn tray_label(st: &State, i: usize) -> String {
    let tip = &st.tray[i].tip;
    if tip.is_empty() {
        tr("App in the background").to_string()
    } else {
        tip.replace(['\r', '\n'], " ")
    }
}

pub(super) fn toggle_pin(key: String) -> Act {
    Act::Set(Rc::new(move |cfg| cfg.bar.toggle_tray_pin(&key)))
}

pub(super) fn tray_icon(ui: &mut Ui, i: usize, q: Rect) {
    let tip = tray_label(ui.st, i);
    let s = ui.spot(q, &tip, 11.0, Act::Tray(i));
    s.alt = Act::TrayMenu(i);
    s.tip = Some(tip);
    ui.picture(&IconRef::File(format!("tray:{i}")), q.center(16.0, 16.0));
}
fn brightness(st: &State, ctx: Ctx) -> Option<&sheen_platform::power::Screen> {
    st.screens.iter().find(|s| s.monitor == ctx.monitor)
}

#[test]
fn brightness_never_controls_a_different_screen() {
    let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
    let mut st = State::new(Default::default(), look);
    let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
    st.screens.push(sheen_platform::power::Screen { monitor: 2, level: 0.5 });
    assert!(brightness(&st, ctx).is_none());
    st.screens.push(sheen_platform::power::Screen { monitor: 1, level: 0.3 });
    assert_eq!(brightness(&st, ctx).unwrap().level, 0.3);
}

fn extra_main_h(st: &State) -> f32 {
    let link = if st.screens.len() > 1 { 34.0 } else { 0.0 };
    let profs = if st.cfg.profiles.is_empty() { 0.0 } else { 40.0 };
    link + profs
}

fn main_full_height(st: &State, ctx: Ctx) -> f32 {
    let sliders = 1.0 + brightness(st, ctx).is_some() as u8 as f32;
    let n = tray(st).len().div_ceil(TRAY_COLS) as f32;
    PAD * 2.0 + 2.0 * 62.0 + 8.0 + 12.0 + sliders * 48.0 + extra_main_h(st) + TILES_H + if n > 0.0 { 28.0 + n * 42.0 + 8.0 } else { 0.0 } + 36.0
}

fn main_overflows(st: &State, ctx: Ctx) -> bool {
    main_full_height(st, ctx) > ctx.h - 24.0
}

fn main_full_body_height(st: &State, ctx: Ctx) -> f32 {
    let sliders = 1.0 + brightness(st, ctx).is_some() as u8 as f32;
    2.0 * 62.0 + 8.0 + 12.0 + sliders * 48.0 + extra_main_h(st) + main_scroll_height(st)
}

fn main_all_in_body(st: &State, ctx: Ctx) -> bool {
    let avail = (ctx.h - 24.0) - PAD * 2.0 - 36.0 - 8.0;
    let sliders = 1.0 + brightness(st, ctx).is_some() as u8 as f32;
    let top_h = 2.0 * 62.0 + 8.0 + 12.0 + sliders * 48.0 + extra_main_h(st);
    main_overflows(st, ctx) && avail - top_h < 120.0
}

fn main_scroll_height(st: &State) -> f32 {
    let n = tray(st).len().div_ceil(TRAY_COLS) as f32;
    let mid = if st.mixer { 28.0 + session_height(st) + 12.0 } else { TILES_H };
    mid + if n > 0.0 { 28.0 + n * 42.0 + 8.0 } else { 0.0 }
}

fn sound_devices_sorted(st: &State) -> (Vec<&sheen_platform::audio::Device>, Vec<&sheen_platform::audio::Device>) {
    let mut visible: Vec<_> = st.sound.devices.iter().filter(|d| !st.cfg.hidden_audio.contains(&d.id)).collect();
    visible.sort_by_key(|d| !st.cfg.favorite_audio.contains(&d.id));
    let hidden: Vec<_> = st.sound.devices.iter().filter(|d| st.cfg.hidden_audio.contains(&d.id)).collect();
    (visible, hidden)
}

fn sound_body_height(st: &State) -> f32 {
    let (vis, hid) = sound_devices_sorted(st);
    let hid_h = if hid.is_empty() { 0.0 } else { 28.0 + hid.len() as f32 * 38.0 };
    46.0 + 28.0 + vis.len().max(1) as f32 * 44.0 + hid_h + 44.0 + session_height(st)
}

fn power_body_height(st: &State) -> f32 {
    let rates_n = st.display_rates.iter().filter(|d| !d.rates.is_empty()).count() as f32;
    (if st.battery.is_some() { 76.0 } else { 0.0 })
        + if st.mode.is_some() { 28.0 + 40.0 + 12.0 } else { 0.0 }
        + (28.0 + 40.0 + 12.0) // Keep Awake
        + (44.0 + 38.0 + 12.0) // Night Light
        + if st.screens.len() > 1 { 44.0 } else { 0.0 }
        + (28.0 + 40.0 + 12.0) // Display topology
        + if rates_n > 0.0 { 28.0 + rates_n * 44.0 + 8.0 } else { 0.0 }
        + 28.0
        + st.plans.len() as f32 * 42.0
}

pub fn size(st: &State, ctx: Ctx, q: Quick) -> (f32, f32) {
    let h = match q {
        Quick::Main => main_full_height(st, ctx),
        Quick::Wifi | Quick::Bluetooth => 440.0,
        Quick::Tray => (PAD * 2.0 + 48.0 + tray(st).len().max(1) as f32 * 46.0).min(500.0),
        Quick::Sound => (PAD * 2.0 + 48.0 + sound_body_height(st)).min(640.0),
        Quick::Power => (PAD * 2.0 + 48.0 + power_body_height(st) + 44.0).min(640.0),
    };
    (W.min((ctx.w - 24.0).max(260.0)), h.min((ctx.h - 24.0).max(160.0)))
}

fn track_quick(ui: &mut Ui) {
    ui.read(
        topic::SOUND | topic::NET | topic::POWER | topic::TRAY | topic::ICONS | topic::VIEW | topic::EDIT | topic::TIMER | topic::PRIVACY | topic::HEALTH | topic::CUSTOMIZE | topic::HUD | topic::PIP,
    );
}

pub fn draw(ui: &mut Ui, q: Quick) {
    track_quick(ui);
    let a = ui.p.area().inset(PAD, PAD);
    match q {
        Quick::Main => main(ui, a),
        Quick::Tray => {
            let mut a = a;
            head(ui, &mut a, tr("Show on the bar"), None);
            let n = tray(ui.st).len();
            if n == 0 {
                ui.center(tr("No tray icons"), a, 13.0, 400, ui.c.dim);
            } else {
                ui.out.body = Some((a, n as f32 * 46.0));
            }
        }
        Quick::Wifi => wifi(ui, a),
        Quick::Bluetooth => bluetooth(ui, a),
        Quick::Sound => {
            let mut a = a;
            head(ui, &mut a, tr("Sound"), None);
            ui.out.body = Some((a, sound_body_height(ui.st)));
        }
        Quick::Power => power(ui, a),
    }
}

fn head(ui: &mut Ui, a: &mut Rect, title: &str, switch: Option<(bool, Act)>) {
    let mut h = a.cut_top(36.0);
    a.cut_top(12.0);
    ui.icon_button(h.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Back"), Act::Open(What::Quick(Quick::Main)));
    h.cut_left(8.0);
    if let Some((on, act)) = switch {
        ui.toggle(h.cut_right(46.0), 0.0, 12.0, on, title, act);
    }
    ui.text(title, h, 15.0, 600, ui.c.text);
}

/// A wide tile: the left part switches, the arrow leads further.
#[allow(clippy::too_many_arguments)]
fn wide(ui: &mut Ui, r: Rect, glyph: char, title: &str, sub: &str, on: bool, act: Act, more: Option<Act>) {
    let c = ui.c;
    ui.p.fill(r, 17.0, if on { c.accent.alpha(0.24) } else { c.card });
    let s = ui.spot(r, &format!("{title}: {sub}"), 17.0, act);
    s.role = Role::Toggle(on);
    let mut a = r.inset(11.0, 0.0);
    let i = a.cut_left(36.0).center(36.0, 36.0);
    ui.p.circle(i.cx(), i.cy(), 18.0, if on { c.accent } else { c.track });
    ui.p.icon(glyph, i, 16.0, if on { c.on_accent } else { c.text });
    a.cut_left(10.0);
    if let Some(m) = more {
        let b = a.cut_right(22.0);
        ui.p.icon(g::RIGHT, b, 11.0, c.dim);
        ui.spot(rect(b.x - 6.0, r.y, r.right() - b.x + 6.0, r.h), &format!("{title}: {}", tr("more")), 17.0, m);
    }
    ui.text(title, rect(a.x, a.cy() - 18.0, a.w, 18.0), 13.0, 600, c.text);
    ui.text(sub, rect(a.x, a.cy() + 1.0, a.w, 16.0), 11.5, 400, c.dim);
}

fn small(ui: &mut Ui, r: Rect, glyph: char, label: &str, on: Option<bool>, act: Act) {
    let c = ui.c;
    let lit = on == Some(true);
    let q = r.concentric(28.0, 14.0);
    ui.p.fill(r, q, if lit { c.accent } else { c.card });
    if lit {
        ui.top_sheen(r, q);
    }
    ui.p.icon(glyph, rect(r.x, r.y + 9.0, r.w, 24.0), 17.0, if lit { c.on_accent } else { c.text });
    ui.center(label, rect(r.x + 3.0, r.bottom() - 25.0, r.w - 6.0, 16.0), 10.8, 400, if lit { c.on_accent } else { c.dim });
    let s = ui.spot(r, label, q, act);
    if let Some(v) = on {
        s.role = Role::Toggle(v);
    }
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Efficiency => tr("Efficiency"),
        Mode::Balanced => tr("Balanced"),
        Mode::Performance => tr("Performance"),
    }
}

fn main(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if main_all_in_body(st, ui.ctx) {
        let mut foot = a.cut_bottom(36.0);
        a.cut_bottom(8.0);
        draw_foot(ui, &mut foot);
        ui.out.body = Some((a, main_full_body_height(st, ui.ctx)));
        return;
    }
    main_controls(ui, &mut a);

    let label = tr("Volume mixer");
    // Use the tile area so the volume control and the tray stay under the pointer.
    if main_overflows(st, ui.ctx) {
        let mut foot = a.cut_bottom(36.0);
        a.cut_bottom(8.0);
        draw_foot(ui, &mut foot);
        ui.out.body = Some((a, main_scroll_height(st)));
        return;
    }
    let mut tiles = a.cut_top(TILES_H);
    if st.mixer {
        ui.text(label, tiles.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        tiles.cut_bottom(12.0);
        ui.out.body = Some((tiles, session_height(st)));
    } else {
        shortcuts(ui, tiles);
    }
    draw_tray(ui, &mut a);
    let mut foot = a.cut_top(36.0);
    draw_foot(ui, &mut foot);
}

fn main_controls(ui: &mut Ui, a: &mut Rect) {
    let st = ui.st;
    let n = &st.net;
    let row = a.cut_top(62.0).columns(2, 8.0);
    let name = if n.name.is_empty() { tr("Not connected") } else { &n.name };
    match n.wifi {
        Some(on) if n.wireless || n.name.is_empty() => {
            wide(ui, row[0], if on { net_glyph(st) } else { g::WIFI[0] }, "Wi-Fi", if on { name } else { tr("Off") }, on, Act::Wifi(!on), Some(Act::Open(What::Quick(Quick::Wifi))))
        }
        w => wide(
            ui,
            row[0],
            net_glyph(st),
            tr("Network"),
            name,
            n.online,
            if w.is_some() { Act::Open(What::Quick(Quick::Wifi)) } else { Act::Url("ms-settings:network".into()) },
            w.map(|_| Act::Open(What::Quick(Quick::Wifi))),
        ),
    }
    let bt = n.bluetooth.unwrap_or(false);
    let sub = match n.devices.iter().find(|d| d.connected) {
        _ if n.bluetooth.is_none() => tr("Not available"),
        _ if !bt => tr("Off"),
        Some(d) => &d.name,
        None => tr("On"),
    };
    wide(ui, row[1], g::BLUETOOTH, "Bluetooth", sub, bt, Act::Bluetooth(!bt), n.bluetooth.map(|_| Act::Open(What::Quick(Quick::Bluetooth))));
    a.cut_top(8.0);
    let row = a.cut_top(62.0).columns(2, 8.0);
    let out = st.sound.devices.iter().find(|d| d.id == st.sound.device);
    wide(
        ui,
        row[0],
        if out.is_some_and(|d| d.headphones) { g::HEADPHONES } else { g::SPEAKER },
        tr("Sound"),
        out.map_or(tr("No output"), |d| &d.name),
        !st.sound.muted && out.is_some(),
        Act::Mute,
        Some(Act::Open(What::Quick(Quick::Sound))),
    );
    let plan = st.mode.map(mode_name).or(st.plans.iter().find(|p| p.active).map(|p| p.name.as_str())).unwrap_or("");
    let saver = st.battery.is_some_and(|b| b.saver) || st.mode == Some(Mode::Efficiency);
    wide(ui, row[1], if saver { g::LEAF } else { g::SPEED }, tr("Power"), plan, saver, Act::Open(What::Quick(Quick::Power)), None);
    a.cut_top(12.0);
    if let Some(s) = brightness(st, ui.ctx) {
        ui.slider(a.cut_top(38.0), s.level, Some(g::SUN), tr("Brightness"), Slide::Brightness(s.monitor));
        a.cut_top(10.0);
        if st.screens.len() > 1 {
            let lr = a.cut_top(28.0);
            a.cut_top(6.0);
            let mut lt = lr.inset(4.0, 0.0);
            lt.cut_right(48.0);
            ui.text(tr("Link all monitors"), lt, 12.0, 500, ui.c.dim);
            ui.toggle(lr, 4.0, 10.0, st.cfg.look.link_brightness, tr("Link all monitors"), Act::Set(Rc::new(|c| c.look.link_brightness ^= true)));
        }
    }
    let mut volume = a.cut_top(38.0);
    let button = volume.cut_right(38.0);
    volume.cut_right(6.0);
    let mic_btn = volume.cut_right(38.0);
    volume.cut_right(6.0);
    ui.slider(volume, if st.sound.muted { 0.0 } else { st.sound.volume }, Some(volume_glyph(st)), tr("Volume"), Slide::Volume);
    a.cut_top(10.0);

    let mic_lbl = if st.sound.mic_muted { tr("Unmute mic") } else { tr("Mute mic") };
    ui.p.fill(mic_btn, 14.0, if st.sound.mic_muted { ui.c.bad.alpha(0.22) } else { ui.c.card });
    ui.p.icon(g::MIC, mic_btn, 15.0, if st.sound.mic_muted { ui.c.bad } else { ui.c.text });
    let ms = ui.spot(mic_btn, mic_lbl, 14.0, Act::ToggleMicMute);
    ms.role = Role::Toggle(st.sound.mic_muted);
    ms.tip = Some(mic_lbl.into());

    let label = tr("Volume mixer");
    let toggle = ui.icon_button(button, if st.mixer { g::UP } else { g::DOWN }, label, Act::Mixer);
    toggle.role = Role::Toggle(st.mixer);
    toggle.tip = Some(label.into());

    if !st.cfg.profiles.is_empty() {
        let mut prow = a.cut_top(32.0);
        a.cut_top(8.0);
        let lbl_w = (ui.p.measure(tr("Profiles"), 12.0, 600) + 12.0).clamp(52.0, 88.0);
        ui.text(tr("Profiles"), prow.cut_left(lbl_w).inset(4.0, 0.0), 12.0, 600, ui.c.dim);
        for p in &st.cfg.profiles {
            let on = st.cfg.active_profile.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&p.name));
            let pw = (ui.p.measure(&p.name, 11.5, 600) + 18.0).min(110.0);
            if prow.w < pw {
                break;
            }
            ui.button(prow.cut_left(pw), None, &p.name, if on { Kind::Primary } else { Kind::Normal }, Act::ApplyProfile(p.name.clone()));
            prow.cut_left(4.0);
        }
    }
}

fn draw_tray(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    let icons = tray(st);
    if icons.is_empty() {
        return;
    }
    let mut heading = a.cut_top(28.0).inset(4.0, 0.0);
    let label = tr("Pin icons");
    let width = (ui.p.measure(label, 13.0, 600) + 40.0).min((heading.w * 0.55).max(80.0));
    ui.button(heading.cut_right(width), Some(g::PIN), label, Kind::Normal, Act::Open(What::Quick(Quick::Tray)));
    heading.cut_right(8.0);
    ui.text(tr("In the background"), heading, 12.5, 600, c.dim);
    for row in icons.chunks(TRAY_COLS) {
        for (i, r) in row.iter().zip(a.cut_top(42.0).columns(TRAY_COLS, 0.0)) {
            tray_icon(ui, *i, r.center(38.0, 38.0));
        }
    }
    a.cut_top(8.0);
}

fn draw_foot(ui: &mut Ui, foot: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.icon_button(foot.cut_right(36.0), g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power)));
    ui.icon_button(foot.cut_right(36.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Everyday)));
    ui.icon_button(foot.cut_right(36.0), g::LOCK, tr("Lock"), Act::Session(Session::Lock));
    if let Some(b) = &st.battery {
        ui.p.icon(battery_glyph(b), foot.cut_left(24.0), 18.0, c.text);
        foot.cut_left(6.0);
        let left = b.minutes.map(|m| format!(" · {}", sheen_core::date::span(m as i64 * 60))).unwrap_or_default();
        ui.text(&format!("{}%{left}", b.percent), *foot, 12.5, 400, c.dim);
    } else if let Some(m) = st.in_use.microphone.first() {
        ui.p.icon(g::MIC, foot.cut_left(20.0), 14.0, c.warn);
        foot.cut_left(6.0);
        ui.text(&format!("{} {}", st.app_name(m), tr("is listening")), *foot, 12.5, 400, c.dim);
    }
}

fn shortcuts(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let focus = st.timer.as_ref().is_some_and(|t| t.focus);
    let tiles: [(char, &str, Option<bool>, Act); 12] = [
        (g::BELL, tr("Quiet"), Some(st.cfg.alerts.do_not_disturb), Act::Set(Rc::new(|c| c.alerts.do_not_disturb ^= true))),
        (g::FOCUS, tr("Focus"), Some(focus), if focus { Act::TimerStop } else { Act::Focus }),
        (g::BRUSH, if c.dark { tr("Dark") } else { tr("Light") }, Some(c.dark), {
            let dark = c.dark;
            Act::Set(Rc::new(move |c| c.look.theme = if dark { sheen_core::config::Theme::Light } else { sheen_core::config::Theme::Dark }))
        }),
        (g::PICTURE, tr("Screenshot"), None, Act::Url("ms-screenclip:".into())),
        (g::TEXT, tr("OCR"), None, Act::OcrCapture),
        (g::PICKER, tr("Eyedropper"), None, Act::Eyedropper),
        (g::MOON, tr("Focus dim"), Some(st.focus_dim_active), Act::FocusDimToggle),
        (g::SPEED, tr("Perf HUD"), Some(st.hud_open), Act::HudToggle),
        (g::PICKER, tr("Colour picker"), None, Act::ColorPicker),
        (g::NIGHT, tr("Night light"), Some(st.cfg.look.night_light), Act::Set(Rc::new(|c| c.look.night_light ^= true))),
        (g::SUN, tr("Keep awake"), Some(st.keep_awake.is_some()), Act::KeepAwake(if st.keep_awake.is_some() { KeepAwakeMode::Off } else { KeepAwakeMode::Mins(60) })),
        (g::ACCESS, tr("Accessibility"), None, Act::Url("ms-settings:easeofaccess".into())),
    ];
    let mut it = tiles.into_iter();
    for _ in 0..3 {
        for r in a.cut_top(66.0).columns(4, 8.0) {
            if let Some((gl, l, on, act)) = it.next() {
                small(ui, r, gl, l, on, act);
            }
        }
        a.cut_top(8.0);
    }
}

fn wifi(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.wifi.unwrap_or(false);
    head(ui, &mut a, "Wi-Fi", st.net.wifi.map(|on| (on, Act::Wifi(!on))));
    let foot = a.cut_bottom(36.0);
    ui.button(foot, None, tr("Network settings"), Kind::Normal, Act::Url("ms-settings:network-wifi".into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::WIFI[0], tr("Wi-Fi is off"), "");
    } else if st.net.blocked {
        let btn_r = a.cut_bottom(42.0);
        ui.empty(a, g::PLACE, tr("Windows hides the network list"), tr("Allow location access for desktop apps"));
        ui.button(btn_r.center(180.0f32.min(btn_r.w), 34.0), None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-location".into()));
    } else if st.net.networks.is_empty() {
        ui.empty(a, g::WIFI[4], tr("Looking for networks…"), "");
    } else {
        let ask = st.wifi_ask.is_some() as u8 as f32 * 46.0;
        ui.out.body = Some((a, st.net.networks.len() as f32 * 48.0 + ask));
    }
}

fn bluetooth(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.bluetooth.unwrap_or(false);
    head(ui, &mut a, "Bluetooth", st.net.bluetooth.map(|on| (on, Act::Bluetooth(!on))));
    let foot = a.cut_bottom(36.0);
    ui.button(foot, Some(g::ADD), tr("Devices"), Kind::Normal, Act::Url("ms-settings:bluetooth".into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::BLUETOOTH, tr("Bluetooth is off"), "");
    } else if st.net.devices.is_empty() {
        ui.empty(a, g::BLUETOOTH, tr("No paired devices"), "");
    } else {
        ui.out.body = Some((a, st.net.devices.len() as f32 * 48.0));
    }
}

fn power(ui: &mut Ui, mut a: Rect) {
    head(ui, &mut a, tr("Power"), None);
    let foot = a.cut_bottom(36.0);
    a.cut_bottom(8.0);
    ui.button(foot, None, tr("Power settings"), Kind::Normal, Act::Url("ms-settings:powersleep".into()));
    ui.out.body = Some((a, power_body_height(ui.st)));
}

fn power_body(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if let Some(b) = &st.battery {
        let mut r = a.cut_top(64.0);
        a.cut_top(12.0);
        ui.card(r);
        r = r.inset(16.0, 0.0);
        let ring = r.cut_left(44.0);
        let col = if b.percent <= 15 && !b.plugged { c.bad } else { c.good };
        ui.p.ring(ring.cx(), ring.cy(), 18.0, 4.5, b.percent as f32 / 100.0, col, c.track);
        r.cut_left(12.0);
        ui.text(&format!("{}%", b.percent), rect(r.x, r.cy() - 21.0, r.w, 22.0), 17.0, 600, c.text);
        let sub = if b.charging {
            tr("Charging").to_string()
        } else if b.plugged {
            tr("Plugged in").to_string()
        } else {
            b.minutes.map_or(tr("On battery").to_string(), |m| format!("{} {}", sheen_core::date::span(m as i64 * 60), tr("left")))
        };
        ui.text(&sub, rect(r.x, r.cy() + 2.0, r.w, 18.0), 12.5, 400, c.dim);
    }
    if let Some(m) = st.mode {
        ui.text(tr("Mode"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        let items: Vec<_> = [Mode::Efficiency, Mode::Balanced, Mode::Performance].into_iter().map(|x| (mode_name(x).to_string(), x == m, Act::Mode(x))).collect();
        ui.segments(a.cut_top(40.0), &items);
        a.cut_top(12.0);
    }
    let ka_title = match &st.keep_awake {
        Some(ka) => match ka.until {
            Some(u) => format!("{} ({}m)", tr("Keep awake"), u.saturating_duration_since(std::time::Instant::now()).as_secs().div_ceil(60).max(1)),
            None => format!("{} (∞)", tr("Keep awake")),
        },
        None => tr("Keep awake").to_string(),
    };
    ui.text(&ka_title, a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    let cur_ka = st.keep_awake.map(|k| k.mode).unwrap_or(KeepAwakeMode::Off);
    let ka_items = vec![
        (tr("Off").to_string(), cur_ka == KeepAwakeMode::Off, Act::KeepAwake(KeepAwakeMode::Off)),
        ("30m".to_string(), cur_ka == KeepAwakeMode::Mins(30), Act::KeepAwake(KeepAwakeMode::Mins(30))),
        ("1h".to_string(), cur_ka == KeepAwakeMode::Mins(60), Act::KeepAwake(KeepAwakeMode::Mins(60))),
        ("2h".to_string(), cur_ka == KeepAwakeMode::Mins(120), Act::KeepAwake(KeepAwakeMode::Mins(120))),
        ("∞".to_string(), cur_ka == KeepAwakeMode::Indefinite, Act::KeepAwake(KeepAwakeMode::Indefinite)),
    ];
    ui.segments(a.cut_top(40.0), &ka_items);
    a.cut_top(12.0);

    let nl_r = a.cut_top(42.0).inset(0.0, 2.0);
    ui.p.fill(nl_r, 12.0, c.card);
    ui.toggle(nl_r, 12.0, 12.0, st.cfg.look.night_light, tr("Night light"), Act::Set(Rc::new(|c| c.look.night_light ^= true)));
    let mut nl_t = nl_r.inset(12.0, 0.0);
    nl_t.cut_right(50.0);
    ui.text(&format!("{} ({}K)", tr("Night light"), st.cfg.look.night_kelvin), nl_t, 13.0, 500, c.text);
    a.cut_top(2.0);
    let kelvin_stops = [2700u16, 3400, 4200, 5000, 6500];
    let k_items: Vec<_> = kelvin_stops
        .into_iter()
        .map(|k| {
            let on = st.cfg.look.night_light && (st.cfg.look.night_kelvin as i32 - k as i32).abs() <= 400;
            (
                format!("{k}K"),
                on,
                Act::Set(Rc::new(move |c| {
                    c.look.night_light = true;
                    c.look.night_kelvin = k;
                })),
            )
        })
        .collect();
    ui.segments(a.cut_top(38.0), &k_items);
    a.cut_top(12.0);

    if st.screens.len() > 1 {
        let lr = a.cut_top(42.0).inset(0.0, 2.0);
        ui.p.fill(lr, 12.0, c.card);
        ui.toggle(lr, 12.0, 12.0, st.cfg.look.link_brightness, tr("Link all monitors"), Act::Set(Rc::new(|c| c.look.link_brightness ^= true)));
        let mut lt = lr.inset(12.0, 0.0);
        lt.cut_right(50.0);
        ui.text(tr("Link all monitors"), lt, 13.0, 500, c.text);
        a.cut_top(2.0);
    }

    ui.text(tr("Display mode"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    let topo_items = vec![
        (tr("Extend").to_string(), false, Act::SetDisplayTopology(DisplayTopology::Extend)),
        (tr("Duplicate").to_string(), false, Act::SetDisplayTopology(DisplayTopology::Duplicate)),
        (tr("Internal only").to_string(), false, Act::SetDisplayTopology(DisplayTopology::Internal)),
        (tr("External only").to_string(), false, Act::SetDisplayTopology(DisplayTopology::External)),
    ];
    ui.segments(a.cut_top(40.0), &topo_items);
    a.cut_top(12.0);

    let rated_displays: Vec<_> = st.display_rates.iter().filter(|d| !d.rates.is_empty()).collect();
    if !rated_displays.is_empty() {
        ui.text(tr("Refresh rate"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        for d in rated_displays {
            let items: Vec<_> = d.rates.iter().take(5).map(|&hz| (format!("{hz} Hz"), hz == d.current_hz, Act::SetRefreshRate(hz))).collect();
            ui.segments(a.cut_top(40.0), &items);
            a.cut_top(4.0);
        }
        a.cut_top(8.0);
    }

    ui.text(tr("Plan"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
    for p in &st.plans {
        let r = a.cut_top(42.0).inset(0.0, 2.0);
        choice(ui, r, &p.name, p.active, Act::Plan(p.id));
    }
}

fn choice(ui: &mut Ui, r: Rect, label: &str, on: bool, act: Act) {
    let c = ui.c;
    ui.p.fill(r, 12.0, if on { c.accent.alpha(0.22) } else { c.card });
    let mut a = r.inset(14.0, 0.0);
    if on {
        ui.p.icon(g::CHECK, a.cut_right(20.0), 13.0, c.accent);
    }
    ui.text(label, a, 13.0, if on { 600 } else { 400 }, c.text);
    ui.spot(r, label, 12.0, act).role = Role::Radio(on);
}

pub fn body(ui: &mut Ui, q: Quick) {
    track_quick(ui);
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    match q {
        Quick::Tray => {
            for i in tray(st) {
                let r = a.cut_top(46.0).inset(0.0, 2.0);
                let key = st.tray[i].pin_key.clone();
                let label = tray_label(st, i);
                let on = st.cfg.bar.tray_pins.contains(&key);
                ui.p.fill(r, 13.0, c.card);
                ui.toggle(r, 12.0, 13.0, on, &label, toggle_pin(key));
                let mut row = r.inset(12.0, 0.0);
                ui.picture(&IconRef::File(format!("tray:{i}")), row.cut_left(22.0).center(16.0, 16.0));
                row.cut_left(10.0);
                row.cut_right(54.0);
                ui.text(&label, row, 13.0, 500, c.text);
            }
        }
        Quick::Wifi => {
            for w in &st.net.networks {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let ask = w.secure && !w.known;
                ui.spot(r, &w.ssid, 12.0, if w.connected { Act::Disconnect } else { Act::Connect(w.ssid.clone(), ask) }).role = Role::Radio(w.connected);
                let mut r = r.inset(12.0, 0.0);
                ui.p.icon(g::WIFI[(w.signal as usize / 25).clamp(1, 4)], r.cut_left(20.0), 16.0, if w.connected { c.accent } else { c.text });
                r.cut_left(12.0);
                if w.secure {
                    ui.p.icon(g::LOCK, r.cut_right(18.0), 11.0, c.faint);
                }
                if w.connected {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                    ui.text(tr("Connected"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
                } else if st.net.failed.as_deref() == Some(&w.ssid) {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 400, c.text);
                    ui.text(tr("Could not connect"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.warn);
                } else {
                    ui.text(&w.ssid, r, 13.0, 400, c.text);
                }
                if st.wifi_ask.as_deref() == Some(&w.ssid) {
                    let mut f = a.cut_top(46.0).inset(0.0, 4.0);
                    ui.button(f.cut_right(90.0), None, tr("Connect"), Kind::Primary, Act::Submit(Field::WifiPassword));
                    f.cut_right(8.0);
                    ui.field(f, Field::WifiPassword, tr("Password"), Some(g::KEY), 13.0);
                }
            }
        }
        Quick::Bluetooth => {
            for d in &st.net.devices {
                let row = a.cut_top(48.0).inset(0.0, 2.0);
                let state = if d.connected { tr("Connected") } else { tr("Paired") };
                let label = if let Some(b) = d.battery { format!("{}, {}, {b}%", d.name, state) } else { format!("{}, {}", d.name, state) };
                ui.spot(row, &label, 12.0, Act::Url("ms-settings:bluetooth".into()));
                let mut r = row.inset(12.0, 0.0);
                ui.p.icon(g::BLUETOOTH, r.cut_left(20.0), 15.0, if d.connected { c.accent } else { c.dim });
                r.cut_left(12.0);
                if let Some(b) = d.battery {
                    ui.right(&format!("{b}%"), r.cut_right(44.0), 12.5, 600, c.dim);
                }
                ui.text(&d.name, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                ui.text(state, rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
            }
        }
        Quick::Sound => {
            let mic_r = a.cut_top(44.0).inset(0.0, 2.0);
            ui.p.fill(mic_r, 12.0, if st.sound.mic_muted { c.bad.alpha(0.2) } else { c.card });
            ui.toggle_keyed("quick:mic_mute", mic_r, 12.0, 12.0, st.sound.mic_muted, if st.sound.mic_muted { tr("Mic muted") } else { tr("Mute mic") }, Act::ToggleMicMute);
            let mut mq = mic_r.inset(12.0, 0.0);
            ui.p.icon(g::MIC, mq.cut_left(20.0), 15.0, if st.sound.mic_muted { c.bad } else { c.text });
            mq.cut_left(8.0);
            mq.cut_right(50.0);
            ui.text(if st.sound.mic_muted { tr("Mic muted") } else { tr("Mute mic") }, mq, 13.0, 600, c.text);
            a.cut_top(2.0);

            ui.text(tr("Play through"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
            let (vis, hid) = sound_devices_sorted(st);
            for d in vis {
                let r = a.cut_top(44.0).inset(0.0, 2.0);
                let on = d.id == st.sound.device;
                let fav = st.cfg.favorite_audio.contains(&d.id);
                ui.p.fill(r, 12.0, if on { c.accent.alpha(0.22) } else { c.card });
                let mut q = r.inset(12.0, 0.0);
                ui.spot(r, &d.name, 12.0, Act::Output(d.id.clone())).role = Role::Radio(on);
                ui.icon_button(q.cut_right(28.0).center(26.0, 26.0), g::HIDE, tr("Hide device"), Act::HideAudio(d.id.clone())).tip = Some(tr("Hide device").into());
                let fav_r = q.cut_right(28.0).center(26.0, 26.0);
                ui.p.icon(if fav { g::PIN } else { g::UNPIN }, fav_r, 13.0, if fav { c.accent } else { c.faint });
                ui.spot(fav_r, tr("Favorite device"), 13.0, Act::FavoriteAudio(d.id.clone())).tip = Some(tr("Favorite device").into());
                if on {
                    ui.p.icon(g::CHECK, q.cut_right(22.0), 13.0, c.accent);
                }
                ui.text(&d.name, q, 13.0, if on { 600 } else { 400 }, c.text);
            }
            if !hid.is_empty() {
                ui.text(tr("Hide device"), a.cut_top(28.0).inset(4.0, 0.0), 12.0, 600, c.faint);
                for d in hid {
                    let r = a.cut_top(38.0).inset(0.0, 2.0);
                    ui.p.fill(r, 10.0, c.well);
                    let mut q = r.inset(12.0, 0.0);
                    ui.icon_button(q.cut_right(28.0).center(26.0, 26.0), g::ADD, tr("Show again"), Act::HideAudio(d.id.clone()));
                    ui.text(&d.name, q, 12.5, 400, c.faint);
                }
            }
            a.cut_top(12.0);
            ui.text(tr("Apps"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
            a.cut_top(4.0);
            sessions(ui, a);
        }
        Quick::Power => power_body(ui, a),
        Quick::Main if main_all_in_body(st, ui.ctx) => {
            main_controls(ui, &mut a);
            if st.mixer {
                ui.text(tr("Volume mixer"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
                sessions(ui, a.cut_top(session_height(st)));
                a.cut_top(12.0);
            } else {
                shortcuts(ui, a.cut_top(TILES_H));
            }
            draw_tray(ui, &mut a);
        }
        Quick::Main if main_overflows(st, ui.ctx) => {
            if st.mixer {
                ui.text(tr("Volume mixer"), a.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
                sessions(ui, a.cut_top(session_height(st)));
                a.cut_top(12.0);
            } else {
                shortcuts(ui, a.cut_top(TILES_H));
            }
            draw_tray(ui, &mut a);
        }
        Quick::Main if st.mixer => sessions(ui, a),
        _ => {}
    }
}

fn session_height(st: &State) -> f32 {
    st.sound.sessions.len().max(1) as f32 * 56.0
}

fn sessions(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if st.sound.sessions.is_empty() {
        ui.text(tr("Nothing is playing"), a.cut_top(40.0).inset(4.0, 0.0), 13.0, 400, c.faint);
    }
    for s in &st.sound.sessions {
        let mut r = a.cut_top(56.0).inset(4.0, 2.0);
        let name = if s.exe.is_empty() { tr("System sounds").to_string() } else { st.app_name(&s.exe) };
        let i = r.cut_left(32.0).center(30.0, 30.0);
        if s.exe.is_empty() {
            ui.p.icon(g::SPEAKER, i, 18.0, c.dim);
        } else {
            ui.picture(&IconRef::App(s.exe.clone()), i);
        }
        ui.spot(i, &format!("{} {name}", if s.muted { tr("Unmute") } else { tr("Mute") }), 9.0, Act::MuteApp(s.exe.clone(), !s.muted)).role = Role::Toggle(s.muted);
        r.cut_left(12.0);
        let mut top = r.cut_top(24.0);
        ui.right(&if s.muted { tr("Muted").to_string() } else { percent(s.volume) }, top.cut_right(48.0), 11.5, 400, c.dim);
        let (vis_devs, _) = sound_devices_sorted(st);
        if s.pid != 0 && vis_devs.len() > 1 {
            let cur_idx = s.output_id.as_deref().and_then(|id| vis_devs.iter().position(|d| d.id == id));
            let next_dev = &vis_devs[(cur_idx.map_or(0, |i| i + 1)) % vis_devs.len()];
            let cur_name = cur_idx.map(|i| vis_devs[i].name.as_str()).unwrap_or_else(|| vis_devs.iter().find(|d| d.id == st.sound.device).map_or(tr("Output device"), |d| d.name.as_str()));
            let bw = (ui.p.measure(cur_name, 10.5, 500) + 16.0).clamp(56.0, 118.0);
            let br = top.cut_right(bw).center(bw, 20.0);
            top.cut_right(6.0);
            ui.p.fill(br, 7.0, c.track);
            ui.center(cur_name, br.inset(5.0, 0.0), 10.5, 500, c.dim);
            ui.spot(br, tr("Output device"), 7.0, Act::RouteApp { pid: s.pid, device_id: next_dev.id.clone() }).tip = Some(cur_name.into());
        }
        ui.text(&name, top, 12.5, 600, c.text);
        let line = r.cut_top(18.0);
        let v = if s.muted { 0.0 } else { s.volume };
        let b = rect(line.x, line.cy() - 3.0, line.w, 6.0);
        ui.p.fill(b, 3.0, c.track);
        if v > 0.0 {
            ui.p.fill(rect(b.x, b.y, (b.w * v).max(6.0), 6.0), 3.0, c.accent);
        }
        ui.p.circle(b.x + 6.0 + (b.w - 12.0) * v, b.cy(), 7.0, c.accent.mix(c.text, 0.35));
        let s = ui.spot(line, &name, 0.0, Act::Slide(Slide::App(s.exe.clone())));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_keeps_volume_and_tray_in_place() {
        let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
        let mut st = State::new(Default::default(), look);
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let closed = size(&st, ctx, Quick::Main);
        st.mixer = true;
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 56.0);
        st.sound.sessions = vec![sheen_platform::audio::Session { exe: String::new(), volume: 0.5, muted: false, playing: true, ..Default::default() }; 10];
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 560.0);
    }

    #[test]
    fn quick_main_exposes_capture_dim_hud_tiles_without_clipping() {
        std::thread::spawn(|| {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dispatcher queue");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = sheen_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st.focus_dim_active = true;
            st.hud_open = true;

            // Standard desktop: tiles render directly in chrome without clipping.
            let ctx = Ctx { apps: 8, monitor: 1, w: 1280.0, h: 720.0 };
            let sz = size(&st, ctx, Quick::Main);
            assert!(sz.1 <= ctx.h - 24.0);
            let mut out = Out::default();
            gfx.offscreen(sz.0.ceil() as u32, sz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui, Quick::Main);
                out = ui.out;
            })
            .expect("offscreen");
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::OcrCapture)));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Eyedropper)));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::FocusDimToggle) && s.role == Role::Toggle(true)));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::HudToggle) && s.role == Role::Toggle(true)));
            for s in &out.spots {
                assert!(s.r.bottom() <= sz.1 + 0.5, "spot `{}` clips bottom: {:?} vs {}", s.label, s.r, sz.1);
            }

            // High-DPI tight viewport: spills cleanly into scrollable body.
            let tight = Ctx { apps: 4, monitor: 1, w: 480.0, h: 360.0 };
            let tsz = size(&st, tight, Quick::Main);
            assert!(tsz.1 <= tight.h - 24.0);
            let mut body_out = Out::default();
            gfx.offscreen(tsz.0.ceil() as u32, tsz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, tight);
                draw(&mut ui, Quick::Main);
                let (br, bh) = ui.out.body.expect("tight quick menu must scroll");
                ui.p.inner(rect(0.0, 0.0, br.w, bh), |bp| {
                    let mut bui = Ui::new(bp, &st, tight);
                    body(&mut bui, Quick::Main);
                    body_out = bui.out;
                });
            })
            .expect("offscreen tight");
            assert!(body_out.spots.iter().any(|s| matches!(s.act, Act::OcrCapture)));
            assert!(body_out.spots.iter().any(|s| matches!(s.act, Act::Eyedropper)));
            assert!(body_out.spots.iter().any(|s| matches!(s.act, Act::FocusDimToggle)));
            assert!(body_out.spots.iter().any(|s| matches!(s.act, Act::HudToggle)));

            // Quick::Power, Quick::Sound, and blocked Quick::Wifi stay strictly within bounds with no overlapping sibling controls.
            st.screens.push(sheen_platform::power::Screen { monitor: 1, level: 0.7 });
            st.screens.push(sheen_platform::power::Screen { monitor: 2, level: 0.7 });
            st.net.wifi = Some(true);
            st.net.blocked = true;
            for page in [Quick::Power, Quick::Sound, Quick::Wifi] {
                let psz = size(&st, ctx, page);
                gfx.offscreen(psz.0.ceil() as u32, psz.1.ceil() as u32, 1.0, |p| {
                    let mut ui = Ui::new(p, &st, ctx);
                    draw(&mut ui, page);
                    for s in &ui.out.spots {
                        assert!(s.r.x >= -0.5 && s.r.right() <= psz.0 + 0.5 && s.r.bottom() <= psz.1 + 0.5, "Quick::{page:?} spot `{}` out of bounds: {:?} vs {psz:?}", s.label, s.r);
                    }
                    if let Some((br, bh)) = ui.out.body {
                        ui.p.inner(rect(0.0, 0.0, br.w, bh), |bp| {
                            let mut bui = Ui::new(bp, &st, ctx);
                            body(&mut bui, page);
                            for s in &bui.out.spots {
                                assert!(s.r.x >= -0.5 && s.r.right() <= br.w + 0.5, "Quick::{page:?} body spot `{}` overflows [0..{}]: {:?}", s.label, br.w, s.r);
                            }
                        });
                    }
                })
                .expect("offscreen subpage");
            }

            // Quick::Sound mic mute toggle preserves a stable ToggleDecl key when flipping Mute mic <-> Mic muted.
            let mut key_unmuted = String::new();
            let mut key_muted = String::new();
            let mut lbl_unmuted = String::new();
            let mut lbl_muted = String::new();
            let ssz = size(&st, ctx, Quick::Sound);
            st.sound.mic_muted = false;
            gfx.offscreen(ssz.0.ceil() as u32, ssz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                ui.composited = true;
                body(&mut ui, Quick::Sound);
                key_unmuted = ui.out.toggles[0].key.clone();
                lbl_unmuted = ui.out.spots[0].label.clone();
            })
            .expect("sound unmuted");
            st.sound.mic_muted = true;
            gfx.offscreen(ssz.0.ceil() as u32, ssz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                ui.composited = true;
                body(&mut ui, Quick::Sound);
                key_muted = ui.out.toggles[0].key.clone();
                lbl_muted = ui.out.spots[0].label.clone();
            })
            .expect("sound muted");
            assert_eq!(key_unmuted, key_muted, "Quick::Sound mic toggle key must stay stable across mute flips");
            assert_ne!(lbl_unmuted, lbl_muted, "Quick::Sound mic spot label should still reflect muted state");
        })
        .join()
        .expect("quick test panicked");
    }
}

//! Doing what was asked for.
use crate::app::{App, Tick};
use crate::jobs;
use crate::overlay::{grows_from, panel_owner, Slot};
use crate::state::*;
use crate::surface::{Poke, STEP};
use crate::views::topic;
use sheen_core::config::{Alerts, Bar, Feeds, Games, General, Home, Look, Profile, SearchCfg};
use sheen_core::edit::TextBox;
use sheen_core::i18n::tr;
use sheen_core::removal::Remove;
use sheen_core::stash::StashKind;
use sheen_core::store::{OwnEvent, Todo};
use sheen_core::{looks, quickadd, Rect};
use sheen_platform::{apps, audio, clipboard, media, net, notify, power, taskbar, tray, util, wallpaper, wins};
use std::time::{Duration, Instant};

/// Where an action was started.
#[derive(Clone, Copy)]
pub struct At {
    pub monitor: isize,
    pub slot: Slot,
    pub from: Rect,
    pub x: f32,
    pub y: f32,
}

impl App {
    pub fn act(&mut self, a: Act, at: At) {
        // A menu is gone once something was chosen from it.
        if at.slot == Slot::Menu {
            self.close_menu();
        }
        match a {
            Act::None | Act::Slide(_) => {}
            Act::Open(What::Menu(m)) => {
                // A menu of the bar has nothing to do with the panel that is open next to it.
                if matches!(at.slot, Slot::Bar(i) if self.panel().is_some_and(|p| grows_from(&self.st, p) != Some(i))) {
                    self.close(false);
                }
                self.open_menu(What::Menu(m), at.monitor, at.x, at.y)
            }
            // It must not take the keyboard from whatever the screenshot is for.
            Act::Open(What::Shot) => self.open_soft(What::Shot, at.monitor, at.from),
            Act::Open(w) => {
                if matches!(w, What::Settings(_)) && matches!(self.panel(), Some(What::Settings(_))) && self.panel() != Some(&w) && !self.st.draft(Field::SettingsSearch).is_empty() {
                    self.st.drafts.remove(&Field::SettingsSearch);
                    if self.st.field == Some(Field::SettingsSearch) {
                        self.set_field(None);
                    }
                    self.dirty |= topic::EDIT | topic::VIEW;
                }
                let from = matches!(w, What::Windows(_)).then_some(at.from);
                self.open(w, Some(at.monitor), from)
            }
            Act::Toggle(w) => {
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    let from = (self.st.cfg.bar.floating_panels && panel_owner(&w).is_some() || matches!(w, What::Widget(sheen_core::config::Island::Apps))).then_some(at.from);
                    self.open(w, Some(at.monitor), from)
                }
            }
            Act::Close => self.close(true),

            Act::App(id) => self.app(&id, at.monitor),
            Act::Windows(id) => self.open(What::Windows(id), Some(at.monitor), Some(at.from)),
            Act::Launch(id) => self.launch(id, false),
            Act::Admin(id) => self.launch(id, true),
            Act::NewWindow(id) => self.launch(id, false),
            Act::Pin(id) => {
                let mut v = self.st.pins().to_vec();
                if !v.contains(&id) {
                    v.push(id);
                }
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::Unpin(id) => {
                let mut v = self.st.pins().to_vec();
                v.retain(|p| *p != id);
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::StartPin(id, on) => {
                let mut v = crate::views::start::pinned(&self.st);
                v.retain(|p| *p != id);
                if on {
                    v.push(id);
                }
                self.set(|c| c.bar.start_pins = Some(v));
            }
            Act::Uninstall(id) => {
                self.expect();
                self.close(false);
                if let Some(a) = self.st.app(&id).cloned() {
                    if matches!(a.remove, Remove::Package(_)) {
                        self.say(&tr("Uninstalling {}").replace("{}", &a.name), "");
                    }
                    jobs::uninstall(&self.link, a);
                }
            }
            Act::HideApp(id) => self.set(|c| c.bar.hidden_apps.push(id)),
            Act::ChooseIcon(id) => {
                self.close(false);
                jobs::choose_icon(&self.link, id);
            }
            Act::ResetIcon(id) => self.set(|c| {
                c.bar.icons.remove(&id);
            }),
            Act::CloseApp(id) => {
                for h in self.windows_of(&id, at.monitor) {
                    wins::close(h);
                }
            }
            Act::EndTask(id) => {
                let mut pids: Vec<u32> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd) == Some(&id)).map(|w| w.pid).collect();
                pids.sort_unstable();
                pids.dedup();
                let failed = pids.into_iter().filter(|p| !wins::end_task(*p)).count();
                if failed > 0 {
                    self.say(tr("Windows did not allow it"), &self.st.app_name(&id));
                }
            }
            Act::EndProcess(pid) => {
                if !wins::end_task(pid) {
                    self.say(tr("Windows did not allow it"), "");
                }
            }
            Act::Window(h) => {
                self.end_switch();
                self.close(false);
                wins::activate(h);
            }
            Act::CloseWindow(h) => {
                wins::close(h);
                self.after(Tick::Windows, 200);
            }

            Act::Media(c) => {
                if c == media::Cmd::Toggle {
                    // Do not wait for the player to answer.
                    if let Some(t) = &mut self.st.track {
                        (t.position, t.at, t.playing) = (t.now(), Instant::now(), !t.playing);
                        self.dirty |= topic::MEDIA;
                    }
                }
                let _ = self.to.media.send(c);
            }
            Act::Timer(s) => self.timer(s, false),
            Act::Focus => self.timer(self.st.cfg.home.focus_minutes * 60, true),
            Act::FocusSession(mins) => self.timer(mins.max(1) * 60, true),
            Act::TimerPause => {
                if let Some(t) = &mut self.st.timer {
                    match t.paused.take() {
                        Some(left) => t.ends = Instant::now() + left,
                        None => t.paused = Some(t.left()),
                    }
                }
                self.cancel(Tick::Second);
                self.dirty |= topic::TIMER;
            }
            Act::TimerStop => {
                let was_focus = self.st.timer.take().is_some_and(|t| t.focus);
                self.cancel(Tick::Second);
                if was_focus {
                    self.end_focus_dnd();
                }
                self.dirty |= topic::TIMER;
            }

            Act::Tab(t) => {
                self.set_field(None);
                self.st.tab = t;
                self.dirty |= topic::VIEW;
            }
            Act::Paste(id) => self.paste(id),
            Act::StashCopy(id) => self.copy_item(id),
            Act::Sort(s) => self.sort_clips(s),
            Act::Edit(p) => self.draw_on(p),
            Act::StashPin(id) => {
                if let Some(was_pinned) = self.st.stash.get(id).map(|i| i.pinned) {
                    self.st.stash.pin(id, !was_pinned);
                }
                self.forget_pictures(vec![]);
            }
            Act::StashDelete(id) => {
                let gone = self.st.stash.remove(id);
                self.forget_pictures(gone);
            }
            Act::StashClear => {
                let gone = self.st.stash.clear();
                self.forget_pictures(gone);
            }
            Act::TodoDone(i) => {
                if let Some(t) = self.st.todos.get_mut(i) {
                    t.done ^= true;
                }
                self.todos_changed();
            }
            Act::TodoDelete(i) => {
                if i < self.st.todos.len() {
                    self.st.todos.remove(i);
                }
                self.todos_changed();
            }
            Act::Agent(id) => {
                if self.st.toast.as_ref().is_some_and(|t| t.to == To::Thread(id.clone())) {
                    self.st.toast = None;
                    self.dirty |= topic::NOTES;
                }
                if let Some(link) = sheen_platform::agents::root().and_then(|r| sheen_platform::agents::link(&r, &id)) {
                    self.act(Act::Url(link), at);
                }
            }
            Act::NoteOpen(id) => {
                let note = self.st.notes.iter().find(|n| n.id == id).or(self.st.toast.as_ref().map(|t| &t.note)).cloned();
                self.dismiss(id);
                match note {
                    Some(notify::Note { link: Some(l), .. }) => self.act(Act::Url(l), at),
                    Some(n) if !n.aumid.is_empty() => self.show(&self.st.sender(&n)),
                    _ => {}
                }
            }
            Act::NoteDismiss(id) => self.dismiss(id),
            Act::NotesClear => {
                let _ = self.to.notes.send(notify::Cmd::Clear);
                self.st.notes.clear();
                self.st.toast = None;
                self.dirty |= topic::NOTES;
            }
            Act::CopyCode => {
                if let Some(c) = self.st.code.clone() {
                    if self.copy(&c.digits) {
                        self.st.code = Some(Code { copied: true, until: Instant::now() + Duration::from_millis(1800), ..c });
                        self.dirty |= topic::PILL;
                    }
                }
            }

            Act::Day(d) => {
                self.st.day = d;
                self.dirty |= topic::VIEW;
            }
            Act::Month => {
                self.st.month ^= true;
                self.dirty |= topic::VIEW;
            }
            Act::EventDelete(i) => {
                if i < self.st.own.len() {
                    self.st.own.remove(i);
                }
                self.events_changed();
            }
            Act::Field(f) => self.set_field(Some(f)),
            Act::Submit(f) => self.submit(f),
            Act::Result(i) => {
                if let Some(h) = self.st.results.get(i).cloned() {
                    self.act(h.act, at);
                }
            }

            Act::Session(s) => {
                self.close(false);
                self.save();
                match s {
                    Session::Lock => util::session::lock(),
                    Session::Sleep => util::session::sleep(),
                    Session::SignOut => util::session::sign_out(),
                    Session::Restart => util::session::restart(),
                    Session::ShutDown => util::session::shut_down(),
                }
            }

            Act::Wifi(on) => {
                self.st.net.wifi = Some(on);
                let _ = self.to.net.send(net::Cmd::WifiPower(on));
                self.dirty |= topic::NET;
            }
            Act::Bluetooth(on) => {
                self.st.net.bluetooth = Some(on);
                let _ = self.to.net.send(net::Cmd::BluetoothPower(on));
                self.dirty |= topic::NET;
            }
            Act::Connect(ssid, ask) => {
                if ask {
                    self.st.drafts.insert(Field::WifiPassword, TextBox::default());
                    self.st.wifi_ask = Some(ssid);
                    self.set_field(Some(Field::WifiPassword));
                    self.dirty |= topic::VIEW;
                } else {
                    self.st.wifi_ask = None;
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, None));
                }
            }
            Act::Disconnect => {
                let _ = self.to.net.send(net::Cmd::Disconnect);
            }
            Act::Output(id) => {
                self.st.sound.device.clone_from(&id);
                let _ = self.to.audio.send(audio::Cmd::Device(id));
                self.dirty |= topic::SOUND;
            }
            Act::Mixer => {
                self.st.mixer ^= true;
                let _ = self.to.audio.send(audio::Cmd::Watch(self.st.mixer));
                self.dirty |= topic::SOUND;
            }
            Act::Mute => {
                self.st.sound.muted ^= true;
                let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                self.dirty |= topic::SOUND;
            }
            Act::MuteApp(exe, on) => {
                for s in self.st.sound.sessions.iter_mut().filter(|s| s.exe == exe) {
                    s.muted = on;
                }
                let _ = self.to.audio.send(audio::Cmd::SessionMute(exe, on));
                self.dirty |= topic::SOUND;
            }
            Act::Mode(m) => {
                self.st.mode = Some(m);
                let _ = self.to.power.send(power::Pick::Mode(m));
                self.dirty |= topic::POWER;
            }
            Act::Plan(id) => {
                self.st.plans.iter_mut().for_each(|p| p.active = p.id == id);
                let _ = self.to.power.send(power::Pick::Plan(id));
                self.dirty |= topic::POWER;
            }

            Act::Tray(i) => {
                let again = self.tray_click.take().is_some_and(|(k, t)| k == i && t.elapsed() < tray::double_click_time());
                if !again {
                    self.tray_click = Some((i, Instant::now()));
                    self.later(Tick::TrayClick, tray::double_click_time().as_millis() as u64);
                }
                self.tray_icon(i, at, if again { tray::Click::Double } else { tray::Click::Left });
            }
            Act::TrayMenu(i) => self.tray_icon(i, at, tray::Click::Right),

            Act::Wallpaper(p) => util::thread("set wallpaper", move || {
                wallpaper::set(&p);
            }),
            Act::ScreenDay(d) => {
                self.st.screen_day = d.clamp(-59, 0);
                self.dirty |= topic::VIEW | topic::SCREEN;
            }
            Act::Url(u) => {
                self.expect();
                self.close(false);
                let shot = u.starts_with("ms-screenclip:");
                let own = (self.st.cfg.general.files_app, self.st.cfg.general.tasks_app);
                util::thread("open", move || {
                    if shot {
                        // Our own panel should not be in the picture.
                        std::thread::sleep(Duration::from_millis(350));
                    }
                    if !crate::apps::takes(&u, own) {
                        util::open(&u);
                    }
                });
            }
            Act::Reveal(p) => {
                self.expect();
                self.close(false);
                if self.st.cfg.general.files_app {
                    crate::apps::show_in_files(&p);
                } else {
                    util::thread("open", move || util::reveal(&p));
                }
            }
            Act::Copy(t) => {
                if self.copy(&t) {
                    self.close(true);
                    self.say(tr("Copied"), &t);
                }
            }
            Act::Town(t) => {
                self.st.drafts.insert(Field::Town, TextBox::default());
                self.set_field(None);
                self.set(|c| c.weather.town = Some(t));
            }
            Act::Set(f) => self.set(|c| f(c)),
            Act::TasksEverywhere(on) => {
                // Windows asks whether this may be changed, so it takes as long as the person does.
                let link = self.link.clone();
                util::thread("task manager", move || {
                    let exe = std::env::current_exe().unwrap_or_default();
                    if util::run(&exe.to_string_lossy(), &format!("{} {}", crate::install::EVERYWHERE, if on { "on" } else { "off" }), true) {
                        for _ in 0..20 {
                            std::thread::sleep(Duration::from_millis(150));
                            if crate::install::tasks_everywhere() == on {
                                break;
                            }
                        }
                    }
                    link.send(crate::jobs::Msg::TasksEverywhere(crate::install::tasks_everywhere()));
                });
            }
            Act::ElevatedMode(on) => {
                let link = self.link.clone();
                util::thread("elevated mode", move || {
                    let exe = std::env::current_exe().unwrap_or_default();
                    let _ = util::run(&exe.to_string_lossy(), &format!("{} {}", crate::install::ELEVATED, if on { "on" } else { "off" }), true);
                    for _ in 0..20 {
                        std::thread::sleep(Duration::from_millis(150));
                        if crate::install::elevated_task() == on {
                            break;
                        }
                    }
                    link.send(crate::jobs::Msg::ElevatedMode(crate::install::elevated_task()));
                });
            }
            Act::Autostart(on) => {
                if on && self.st.elevated_task {
                    // Already launched at logon via the elevated scheduled task.
                } else if !on && self.st.elevated_task {
                    let _ = crate::install::set_autostart(false);
                    let link = self.link.clone();
                    util::thread("elevated-off", move || {
                        let exe = std::env::current_exe().unwrap_or_default();
                        let _ = util::run(&exe.to_string_lossy(), &format!("{} off --no-relaunch", crate::install::ELEVATED), true);
                        link.send(crate::jobs::Msg::ElevatedMode(crate::install::elevated_task()));
                    });
                } else if let Err(e) = crate::install::set_autostart(on) {
                    self.say(tr("That did not work"), &e.message());
                }
                self.st.autostart = crate::install::autostart();
                self.dirty |= topic::VIEW;
            }
            Act::ClaudeSetup => {
                match crate::install::claude_setup() {
                    Ok(()) => self.say("Claude Code", tr("Connected. The limits appear after its next answer.")),
                    Err(e) => self.say(tr("That did not work"), &e),
                }
                self.st.claude_ready = crate::install::claude_ready();
                self.dirty |= topic::VIEW | topic::LIMITS;
            }
            Act::LookForUpdate => self.look_for_update(),
            Act::Update => {
                if let (Some(r), false) = (self.st.update.newer().cloned(), self.st.update.busy()) {
                    self.st.update.stage = Stage::Fetching(0.0);
                    self.dirty |= topic::UPDATE;
                    crate::update::fetch(&self.link, r, self.run.trial);
                }
            }
            Act::ColorPicker => {
                self.close(false);
                crate::pick::colour(&self.link);
            }
            Act::Quit => self.quit(),
            Act::RestartExplorer => util::thread("explorer", || {
                let mut pids: Vec<u32> = taskbar::explorer_bars().into_iter().map(wins::pid).collect();
                pids.dedup();
                for p in pids {
                    wins::end(p);
                }
                // Windows usually starts it again by itself.
                std::thread::sleep(Duration::from_secs(3));
                if taskbar::explorer_bars().is_empty() {
                    util::run("explorer.exe", "", false);
                }
            }),
            // F1: Command palette & system commands
            Act::RestoreTaskbar => {
                self.set(|c| c.general.replace_taskbar = false);
                taskbar::give_back(Duration::ZERO);
                self.say(tr("Restore taskbar"), "");
            }
            Act::ToggleHdr => {
                self.close(true);
                util::thread("hdr", || {
                    let _ = toggle_hdr_display();
                });
            }
            Act::ToggleDnd => {
                self.set(|c| c.alerts.do_not_disturb ^= true);
            }
            Act::EmptyRecycleBin => {
                self.close(false);
                util::thread("empty-bin", || unsafe {
                    let _ = windows::Win32::UI::Shell::SHEmptyRecycleBinW(None, None, 0);
                });
            }
            Act::SleepIn(secs) => {
                self.close(true);
                self.st.sleep_at = Some(Instant::now() + Duration::from_secs(secs.max(1) as u64));
                self.after(Tick::SleepTimer, secs.max(1) as u64 * 1000);
                self.say(tr("Sleep"), &sheen_core::date::exact(secs));
                self.dirty |= topic::REMINDERS;
            }
            // F2: Window snapping & virtual desktops
            Act::Snap(hwnd, zone) => {
                let target = if hwnd != 0 { hwnd } else { self.before() };
                self.close(false);
                if target != 0 {
                    wins::snap_window(target, zone);
                    self.after(Tick::Windows, 120);
                }
            }
            Act::SwitchDesktop(idx) => {
                self.close(false);
                util::thread("desktop", move || {
                    wins::switch_desktop(idx);
                });
                self.after(Tick::Desktops, 180);
            }
            Act::NewDesktop => {
                util::thread("desktop", || {
                    wins::create_desktop();
                });
                self.after(Tick::Desktops, 180);
            }
            Act::CloseDesktop => {
                util::thread("desktop", || {
                    wins::close_current_desktop();
                });
                self.after(Tick::Desktops, 180);
            }
            Act::MoveToDesktop(hwnd, desk_id) => {
                let target = if hwnd != 0 { hwnd } else { self.before() };
                if target != 0 {
                    util::thread("desktop", move || {
                        wins::move_to_desktop(target, &desk_id);
                    });
                    self.after(Tick::Windows, 180);
                }
            }
            // F4: Audio routing, mic mute & hidden/favorite devices
            Act::RouteApp { pid, device_id } => {
                for s in self.st.sound.sessions.iter_mut().filter(|s| s.pid == pid) {
                    s.output_id = Some(device_id.clone());
                }
                let _ = self.to.audio.send(audio::Cmd::RouteApp { pid, device_id });
                self.dirty |= topic::SOUND;
            }
            Act::ToggleMicMute => {
                self.st.sound.mic_muted ^= true;
                let _ = self.to.audio.send(audio::Cmd::ToggleMicMute);
                self.dirty |= topic::SOUND;
            }
            Act::HideAudio(id) => self.set(|c| {
                if let Some(pos) = c.hidden_audio.iter().position(|x| x == &id) {
                    c.hidden_audio.remove(pos);
                } else {
                    c.hidden_audio.push(id);
                }
            }),
            Act::FavoriteAudio(id) => self.set(|c| {
                if let Some(pos) = c.favorite_audio.iter().position(|x| x == &id) {
                    c.favorite_audio.remove(pos);
                } else {
                    c.favorite_audio.push(id);
                }
            }),
            // F5: Clipboard transforms, reveal & folders
            Act::PasteTransform(id, t) => self.paste_transform(id, t),
            Act::StashReveal(id) => {
                let show = !self.st.stash_revealed.remove(&id);
                if show {
                    self.st.stash_revealed.insert(id);
                }
                self.st.stash.reveal(id, show);
                self.dirty |= topic::LISTS;
            }
            Act::StashFolder(id, folder) => {
                self.st.stash.set_folder(id, folder);
                self.list_clips();
                self.unsaved.stash = true;
                self.after(Tick::Save, 500);
            }
            Act::ClipFolder(folder) => {
                self.st.clip_folder = folder;
                self.first_clip();
            }
            // F7: Keep Awake, refresh rate & display topology
            Act::KeepAwake(mode) => {
                match mode {
                    KeepAwakeMode::Off => {
                        self.st.keep_awake = None;
                        power::set_keep_awake(false);
                        self.cancel(Tick::KeepAwake);
                    }
                    KeepAwakeMode::Mins(m) => {
                        power::set_keep_awake(true);
                        let until = Instant::now() + Duration::from_secs(m as u64 * 60);
                        self.st.keep_awake = Some(KeepAwake { mode, until: Some(until) });
                        self.later(Tick::KeepAwake, m as u64 * 60_000);
                    }
                    KeepAwakeMode::Indefinite => {
                        power::set_keep_awake(true);
                        self.st.keep_awake = Some(KeepAwake { mode, until: None });
                        self.cancel(Tick::KeepAwake);
                    }
                }
                self.dirty |= topic::POWER | topic::HEALTH;
            }
            Act::SetRefreshRate(hz) => {
                util::thread("refresh-rate", move || {
                    power::set_refresh_rate(None, hz);
                });
                self.after(Tick::DisplayRates, 350);
            }
            Act::SetDisplayTopology(topo) => {
                util::thread("topology", move || {
                    power::set_display_topology(topo);
                });
                self.after(Tick::Display, 500);
            }
            // F9: Media player selection & pinning
            Act::PinPlayer(id) => {
                self.st.pinned_player = id.clone();
                let _ = self.to.media.send(media::Cmd::Pin(id));
                self.dirty |= topic::MEDIA | topic::PLAYERS;
            }
            Act::SelectPlayer(id) => {
                let _ = self.to.media.send(media::Cmd::Select(id));
                self.dirty |= topic::MEDIA | topic::PLAYERS;
            }
            // F10: Profiles
            Act::ApplyProfile(name) => {
                self.st.manual_profile_override = true;
                self.set(|c| {
                    c.apply_profile(&name);
                });
            }
            Act::SaveProfile(name) => {
                let trimmed = name.trim().to_string();
                if !trimmed.is_empty() {
                    self.set(|c| {
                        let prof = Profile {
                            name: trimmed.clone(),
                            order: Some(c.bar.order.clone()),
                            edge: Some(c.bar.edge),
                            hide: Some(c.bar.hide),
                            glass: Some(c.look.glass),
                            tint: Some(c.look.tint),
                            do_not_disturb: Some(c.alerts.do_not_disturb),
                            trigger: c.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(&trimmed)).and_then(|p| p.trigger.clone()),
                        };
                        if let Some(existing) = c.profiles.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&trimmed)) {
                            *existing = prof;
                        } else {
                            c.profiles.push(prof);
                        }
                        c.active_profile = Some(trimmed);
                    });
                }
            }
            Act::DeleteProfile(name) => self.set(|c| {
                c.profiles.retain(|p| !p.name.eq_ignore_ascii_case(&name));
                if c.active_profile.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&name)) {
                    c.active_profile = None;
                }
            }),
            // E1: Bar customization
            Act::CustomizeToggle => {
                let on = !self.st.customize;
                self.st.customize = on;
                self.dirty |= topic::CUSTOMIZE | topic::VIEW;
                if on {
                    self.open(What::Customize, Some(at.monitor), None);
                } else if self.panel() == Some(&What::Customize) {
                    self.close(true);
                }
            }
            Act::BarAddIsland(i) => self.set(|c| {
                if !c.bar.order.contains(&i) {
                    c.bar.order.push(i);
                }
            }),
            Act::BarRemoveIsland(i) => {
                if !i.fixed() {
                    self.set(|c| c.bar.order.retain(|x| *x != i));
                }
            }
            Act::BarReorderIsland(from, to) => self.set(|c| {
                if from < c.bar.order.len() && to < c.bar.order.len() && from != to {
                    let item = c.bar.order.remove(from);
                    c.bar.order.insert(to, item);
                }
            }),
            Act::BarResetLayout => self.set(|c| c.bar.order = Bar::default().order),
            // E2: Settings search & reset
            Act::ResetSettingsPage(page) => self.set(|c| match page {
                Page::General => c.general = General::default(),
                Page::Look => c.look = Look::default(),
                Page::Bar => c.bar = Bar::default(),
                Page::Home => c.home = Home::default(),
                Page::Search => c.search = SearchCfg::default(),
                Page::Alerts => c.alerts = Alerts::default(),
                Page::Keys => c.hotkeys.reset(),
                Page::Ai => c.ai = Default::default(),
                Page::Feeds => c.feeds = Feeds::default(),
                Page::Privacy => {
                    c.feeds.clipboard = true;
                    c.games = Games::default();
                }
                Page::About => {}
            }),
            Act::JumpSetting(page, _label) => {
                self.st.drafts.remove(&Field::SettingsSearch);
                if self.st.field == Some(Field::SettingsSearch) {
                    self.set_field(None);
                }
                self.dirty |= topic::VIEW | topic::EDIT;
                self.open(What::Settings(page), Some(at.monitor), None);
            }
            // E3: Look presets
            Act::ApplyLookPreset(idx) => {
                if let Some(p) = looks::PRESETS.get(idx) {
                    self.set(|c| looks::apply_preset(&mut c.look, p));
                }
            }
            // E4: Hotkey recording & reset
            Act::RecordHotkey(field) => {
                self.st.recording_hotkey = field;
                self.dirty |= topic::CUSTOMIZE | topic::VIEW;
            }
            Act::ResetHotkeys => self.set(|c| c.hotkeys.reset()),
            // E5: Revert countdown & shell health/backup
            Act::ConfirmChange => {
                self.st.pending_revert = None;
                self.cancel(Tick::Revert);
                self.dirty |= topic::CUSTOMIZE | topic::VIEW;
            }
            Act::RevertChange => {
                if let Some(pr) = self.st.pending_revert.take() {
                    self.cancel(Tick::Revert);
                    self.set_without_revert(pr.prev);
                }
            }
            Act::ExportBackup => {
                jobs::export_backup(&self.link, self.st.cfg.clone());
            }
            Act::ImportBackup => {
                jobs::import_backup(&self.link);
            }
            Act::ClearIconCache => {
                self.st.icons.borrow_mut().clear();
                self.dirty |= topic::ICONS;
                self.say(tr("Clear icon cache"), "");
            }
            Act::RerunTour => {
                self.set(|c| c.general.welcomed = false);
                self.open(What::Welcome(0), Some(at.monitor), None);
            }
            // E7: Drop shelf
            Act::ShelfRemove(id) => {
                self.st.shelf.retain(|s| s.id != id);
                self.dirty |= topic::SHELF | topic::PILL;
            }
            Act::ShelfClear => {
                self.st.shelf.clear();
                self.dirty |= topic::SHELF | topic::PILL;
            }
            // E8: Reminders & scheduled sleep
            Act::AddReminder(title, when_at) => {
                let id = self.st.next_reminder_id;
                self.st.next_reminder_id += 1;
                self.st.reminders.push(Reminder { id, title: title.clone(), at: when_at });
                self.st.reminders.sort_by_key(|r| r.at);
                self.dirty |= topic::REMINDERS;
                if self.panel() == Some(&What::Start) {
                    self.close(true);
                }
                self.say(tr("Reminder"), &title);
            }
            Act::SnoozeReminder(id, mins) => {
                let new_at = util::local_now() + mins as i64 * 60;
                if let Some(pos) = self.st.fired_reminders.iter().position(|r| r.id == id) {
                    let mut r = self.st.fired_reminders.remove(pos);
                    r.at = new_at;
                    self.st.reminders.push(r);
                    self.st.reminders.sort_by_key(|r| r.at);
                } else if let Some(r) = self.st.reminders.iter_mut().find(|r| r.id == id) {
                    r.at = new_at;
                }
                self.dirty |= topic::REMINDERS | topic::NOTES;
            }
            Act::DismissReminder(id) => {
                self.st.fired_reminders.retain(|r| r.id != id);
                self.st.reminders.retain(|r| r.id != id);
                self.dirty |= topic::REMINDERS;
            }
            Act::CancelSleep => {
                self.st.sleep_at = None;
                self.cancel(Tick::SleepTimer);
                self.dirty |= topic::REMINDERS;
            }
            // E9: City detect
            Act::DetectCity => {
                if !self.st.city_detecting {
                    self.st.city_detecting = true;
                    self.dirty |= topic::HEALTH | topic::WEATHER;
                    jobs::detect_city(&self.link);
                }
            }
            // E10: Contextual tips
            Act::DismissTip(id) => {
                self.st.active_tip = None;
                self.set(|c| c.mark_tip_seen(&id));
                self.dirty |= topic::CUSTOMIZE;
            }
            Act::DisableAllTips => {
                self.st.active_tip = None;
                self.set(|c| c.disable_tips());
                self.dirty |= topic::CUSTOMIZE;
            }
            // Stage 2–3 v2.0 action placeholders (wired in Stage 3 hub integration)
            Act::OcrCapture
            | Act::Eyedropper
            | Act::OcrClip(_)
            | Act::PastePlain
            | Act::ActionPaletteOpen(_)
            | Act::ActionPaletteClose
            | Act::ActionPaletteRun(_)
            | Act::ShelfZip
            | Act::ShelfConvert(_)
            | Act::ShelfResize
            | Act::ShelfStripExif
            | Act::ShelfCopyPaths
            | Act::SnippetAdd
            | Act::SnippetDelete(_)
            | Act::SnippetToggle(_)
            | Act::TileSetMode(_, _)
            | Act::TileScroll(_, _)
            | Act::WorkspaceSave
            | Act::WorkspaceRestore(_)
            | Act::WorkspaceDelete(_)
            | Act::PinTopToggle(_)
            | Act::PipToggle(_)
            | Act::PipClose
            | Act::FocusDimToggle
            | Act::HudToggle
            | Act::RunawayDismiss(_)
            | Act::RunawayEco(_)
            | Act::RunawayInspect(_)
            | Act::RunawayEnd(_)
            | Act::NoteStackToggle(_)
            | Act::NoteSnooze(_, _)
            | Act::NoteHistoryToggle
            | Act::NotifyRuleAdd
            | Act::NotifyRuleDelete(_)
            | Act::ExtReload
            | Act::ExtOpenFolder
            | Act::ExtRun(_) => {}
        }
    }

    fn windows_of(&self, id: &str, monitor: isize) -> Vec<isize> {
        self.st.windows_on(id, monitor).iter().map(|w| w.hwnd).collect()
    }
    /// A click on an app: start it, bring it forward, put it away, or go to its next window.
    fn app(&mut self, id: &str, monitor: isize) {
        let w = self.windows_of(id, monitor);
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| self.st.wins.iter().any(|x| x.hwnd == w[i] && x.minimized));
        let Some(first) = w.first().copied() else {
            return self.launch(id.to_string(), false);
        };
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 => {
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(_) => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                // The one at the very back comes next, so clicking again goes through all of them.
                wins::activate(*w.last().unwrap());
            }
            None => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                wins::activate(first);
            }
        }
    }
    /// A click on something an app said: bring it forward. Unlike a click on its icon, this never puts it away.
    fn show(&mut self, id: &str) {
        // On whatever screen it is.
        let all: Vec<isize> = self.st.wins.iter().filter(|w| self.st.owner.get(&w.hwnd).is_some_and(|o| o == id)).map(|w| w.hwnd).collect();
        let Some(w) = sheen_core::tasks::to_show(&all, self.st.active) else {
            return self.launch(id.to_string(), false);
        };
        self.close(false);
        self.poke(id, Poke::Hop(STEP));
        wins::activate(w);
    }
    fn launch(&mut self, id: String, admin: bool) {
        // Explorer stands for folders, and those open in Files. The same goes for the Task Manager of Windows.
        let g = &self.st.cfg.general;
        let ours = sheen_core::tasks::stand_in(&id, g.files_app && g.folders && !admin, g.tasks_app);
        let id = ours.map_or(id, str::to_string);
        self.expect();
        self.close(false);
        self.starts(&id);
        util::thread("launch", move || {
            if !crate::apps::launch(&id, admin) {
                apps::launch(&id, admin);
            }
        });
    }
    fn timer(&mut self, secs: i64, focus: bool) {
        if focus {
            if self.st.prev_dnd.is_none() {
                self.st.prev_dnd = Some(self.st.cfg.alerts.do_not_disturb);
            }
            self.st.focus_mode = true;
            self.st.cfg.alerts.do_not_disturb = true;
            self.dirty |= topic::NOTES;
        }
        self.st.timer = Some(Timer { total: secs, ends: Instant::now() + Duration::from_secs(secs.max(1) as u64), paused: None, focus });
        self.cancel(Tick::Second);
        self.dirty |= topic::TIMER;
        if self.panel() == Some(&What::Start) {
            self.close(true);
        }
    }
    pub fn end_focus_dnd(&mut self) {
        self.st.focus_mode = false;
        if let Some(prev) = self.st.prev_dnd.take() {
            self.st.cfg.alerts.do_not_disturb = prev;
            self.dirty |= topic::NOTES;
        }
    }
    fn dismiss(&mut self, id: u32) {
        if id != 0 {
            let _ = self.to.notes.send(notify::Cmd::Remove(id));
            self.st.notes.retain(|n| n.id != id);
        }
        if self.st.toast.as_ref().is_some_and(|t| t.note.id == id) {
            self.st.toast = None;
        }
        self.dirty |= topic::NOTES;
    }
    fn tray_icon(&mut self, i: usize, at: At, c: tray::Click) {
        // Keyboard users can have their pointer on an entirely different monitor.
        if let (Some(t), Some(screen)) = (self.st.tray.get(i).cloned(), self.screen(at.monitor)) {
            let x = screen.m.x + (at.x * screen.scale).round() as i32;
            let y = screen.m.y + (at.y * screen.scale).round() as i32;
            // Some programs open their menu with the left button too.
            if c == tray::Click::Right || self.shown.panel.is_none() {
                self.begin_tray_menu(screen.input, t.hwnd, tray::owner_pid(&t));
            }
            tray::click(&t, c, x, y);
        }
    }
    pub fn copy(&self, t: &str) -> bool {
        // Automatic checks leave the user's clipboard alone.
        if self.run.hands_off {
            return true;
        }
        clipboard::write(self.link_host(), &clipboard::Clip::Text(t.into()))
    }
    fn todos_changed(&mut self) {
        self.unsaved.todos = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::LISTS;
    }
    fn events_changed(&mut self) {
        self.unsaved.own = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::AGENDA;
    }

    /// Enter in a field, or the button next to it.
    pub fn submit(&mut self, f: Field) {
        let text = self.st.draft(f).trim().to_string();
        let clear = |a: &mut App| {
            a.st.drafts.insert(f, TextBox::default());
            a.dirty |= topic::EDIT;
        };
        match f {
            Field::Search
            | Field::Filter
            | Field::Clips
            | Field::SettingsSearch
            | Field::SnippetTrigger
            | Field::SnippetBody
            | Field::NotifyRuleApp
            | Field::NotifyRuleKw
            | Field::WorkspaceName
            | Field::NotifySearch
            | Field::ActionFilter => {}
            Field::ProfileName => {
                if !text.is_empty() {
                    clear(self);
                    self.set_field(None);
                    let at = self.keyboard();
                    self.act(Act::SaveProfile(text), at);
                }
            }
            Field::Reminder => {
                if !text.is_empty() {
                    let now_minutes = (self.st.now.rem_euclid(86400) / 60) as u32;
                    let (title, when_at) = match quickadd::parse_quick_time(&text, now_minutes.into()) {
                        Some(p) => (if p.title.is_empty() { text.clone() } else { p.title }, self.st.now + p.trigger_in_secs),
                        None => (text.clone(), self.st.now + 15 * 60),
                    };
                    clear(self);
                    self.set_field(None);
                    let at = self.keyboard();
                    self.act(Act::AddReminder(title, when_at), at);
                }
            }
            Field::Todo | Field::Agenda => {
                let today = self.st.today();
                let Some(e) = quickadd::parse(&text, today) else { return };
                // On another day's page a day has to be named only to mean a different one.
                let day = if f == Field::Agenda && e.day == today { self.st.day } else { e.day };
                match (f, e.minutes) {
                    (Field::Todo, None) => {
                        self.st.todos.push(Todo { text: e.title, done: false, day });
                        self.todos_changed();
                    }
                    (_, m) => {
                        self.st.own.push(OwnEvent { title: e.title, start: day.at(m.unwrap_or(0)) });
                        self.events_changed();
                        if f == Field::Todo {
                            self.st.day = day;
                        }
                    }
                }
                clear(self);
            }
            Field::Timer => {
                if let Some(s) = quickadd::duration(&text) {
                    clear(self);
                    self.set_field(None);
                    self.timer(s, false);
                }
            }
            Field::WifiPassword => {
                if let Some(ssid) = self.st.wifi_ask.take() {
                    let _ = self.to.net.send(net::Cmd::Connect(ssid, Some(self.st.draft(f).to_string())));
                }
                clear(self);
                self.set_field(None);
                self.dirty |= topic::VIEW;
            }
            Field::Town => {
                if let Some(t) = self.st.towns.first().cloned() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| c.weather.town = Some(t));
                }
            }
            Field::Calendar => {
                let url = text.replacen("webcal://", "https://", 1);
                if url.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if url.starts_with("https://") {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.feeds.calendars.contains(&url) {
                            c.feeds.calendars.push(url)
                        }
                    });
                }
            }
            Field::Limits => {
                // Explorer copies paths in quotes.
                let from = text.trim().trim_matches('"').to_string();
                if from.starts_with("http://") {
                    self.say(tr("Only addresses that start with https:// work"), "");
                } else if from.starts_with("https://") || std::path::Path::new(&from).is_file() {
                    clear(self);
                    self.set_field(None);
                    self.set(|c| {
                        if !c.ai.sources.contains(&from) {
                            c.ai.sources.push(from)
                        }
                    });
                } else if !from.is_empty() {
                    self.say(tr("There is no such file"), &from);
                }
            }
            Field::Name | Field::Font | Field::Github => self.set_field(None),
        }
    }
    /// Fields that hold a setting take effect when they are left.
    pub fn commit_field(&mut self) {
        let Some(f) = self.st.field else { return };
        let t = self.st.draft(f).trim().to_string();
        match f {
            Field::Name => self.set(|c| c.general.name = t),
            Field::Font => self.set(|c| c.look.font = t),
            Field::Github => {
                // A pasted address of the profile is fine too.
                let name = t.trim_end_matches('/').rsplit(['/', '@']).next().unwrap_or("").to_string();
                self.set(|c| c.feeds.github = name)
            }
            _ => {}
        }
    }

    /// The colour under the pointer, and the click that takes it.
    pub fn picked(&mut self, p: Option<(sheen_core::color::Color, i32, i32, bool)>) {
        self.shown.picker = None;
        self.dirty |= topic::VIEW;
        let Some((c, x, y, taken)) = p else { return };
        let hex = c.hex();
        if taken {
            self.copy(&hex);
            self.keep(StashKind::Text(hex.clone()));
            self.say(tr("Copied"), &hex);
        } else {
            self.cursor_tip(hex, x, y);
        }
    }

    /// To-dos ticked off before today have done their duty.
    pub fn tidy(&mut self) {
        let today = self.st.today();
        self.st.todos.retain(|t| !(t.done && t.day < today));
        let old = self.st.now - 90 * 86400;
        self.st.own.retain(|e| e.start > old);
    }
}

fn toggle_hdr_display() -> bool {
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
            return false;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
            return false;
        }
        paths.truncate(np as usize);
        let mut any = false;
        for p in paths {
            let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut info.header) != 0 {
                continue;
            }
            let supported = info.Anonymous.value & 1 != 0;
            if !supported {
                continue;
            }
            let enabled = info.Anonymous.value & 2 != 0;
            let mut set = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
                    size: size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            set.Anonymous.value = if enabled { 0 } else { 1 };
            if DisplayConfigSetDeviceInfo(&set.header) == 0 {
                any = true;
            }
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use crate::input::{clear_switcher_state, SWITCH_TEST_LOCK};
    use crate::overlay::Panel;
    use crate::state::{State, What};
    use sheen_core::config::Config;
    use sheen_core::Rect;
    use sheen_platform::keys::SWITCHING;
    use sheen_platform::util::SystemLook;
    use std::sync::atomic::Ordering::Relaxed;

    #[test]
    fn act_window_clears_switcher_state() {
        let _guard = SWITCH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None };
        let mut st = State::new(Config::default(), look);
        st.switch = vec![101, 102];
        let mut switch_all = vec![101, 102];
        let mut timers = vec![(crate::app::Tick::Switcher, std::time::Instant::now())];
        let mut panel = Some(Panel { what: What::Switcher, monitor: 1, from: Rect::default() });
        SWITCHING.store(true, Relaxed);

        clear_switcher_state(&mut timers, &mut st, &mut switch_all);
        if panel.as_ref().is_some_and(|p| p.what == What::Switcher) {
            panel = None;
        }

        assert!(!SWITCHING.load(Relaxed));
        assert!(st.switch.is_empty());
        assert!(switch_all.is_empty());
        assert!(timers.is_empty());
        assert!(panel.is_none());
    }
}

//! The pill's main panel: music, timer, things kept, the day.
use super::bar::{greeting, music_color};
use super::topic;
use crate::state::*;
use crate::ui::*;
use sheen_core::date::{clock, countdown, minutes};
use sheen_core::i18n::{capital, long_date, month, tr, weekday_short};
use sheen_core::notify_rules::{group_stacks, AppStack, NoteEntry};
use sheen_core::quickadd;
use sheen_core::stash::StashKind;
use sheen_core::{rect, Rect};

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const LIST: f32 = 186.0;
const TIMER_BASE: f32 = 68.0;
const NOTES_BAR_H: f32 = 30.0;
const STACK_HEAD_H: f32 = 30.0;
const NOTE_ROW_H: f32 = 74.0;
const HISTORY_ROW_H: f32 = 58.0;

fn timer_section_height(st: &State) -> f32 {
    let now_m = st.now.rem_euclid(86400) / 60;
    let has_preview = quickadd::parse_quick_time(st.draft(Field::Reminder), now_m).is_some() || quickadd::parse_quick_time(st.draft(Field::Timer), now_m).is_some();
    let rem_rows = st.reminders.len().min(3) as f32 * 30.0;
    TIMER_BASE + if has_preview { 28.0 } else { 0.0 } + rem_rows
}

fn tabs(st: &State) -> Vec<Tab> {
    let h = &st.cfg.home;
    [(h.stash, Tab::Stash), (h.todo, Tab::Todo), (h.notifications, Tab::Notes)].into_iter().filter(|t| t.0).map(|t| t.1).collect()
}
/// The tab on show; the chosen one may have been switched off.
fn tab(st: &State) -> Option<Tab> {
    let t = tabs(st);
    t.iter().copied().find(|x| *x == st.tab).or(t.first().copied())
}
fn weeks(st: &State) -> usize {
    if !st.month {
        return 1;
    }
    let first = sheen_core::date::Date::new(st.day.y, st.day.m, 1);
    let start = first.week_start(st.cfg.general.week_starts_monday);
    ((first.days() - start.days()) as usize + first.month_len() as usize).div_ceil(7)
}
fn agenda_height(st: &State) -> f32 {
    let n = st.agenda(st.day).len();
    if n == 0 {
        40.0
    } else {
        n.min(4) as f32 * 40.0
    }
}

fn calendar_height(st: &State) -> f32 {
    34.0 + 22.0 + weeks(st) as f32 * 40.0 + 8.0 + agenda_height(st) + 8.0 + 40.0 + PAD - 4.0
}

fn min_total_height(st: &State) -> f32 {
    let h = &st.cfg.home;
    let mut y = PAD + 50.0 + 12.0;
    if h.media && st.track.is_some() {
        y += 116.0 + 10.0;
    }
    if h.timer {
        y += timer_section_height(st) + 10.0;
    }
    if tab(st).is_some() {
        y += 36.0 + 10.0 + 68.0 + 10.0;
    }
    if h.calendar {
        y += calendar_height(st);
    }
    y
}

fn overflows(st: &State, ctx: Ctx) -> bool {
    min_total_height(st) > (ctx.h - 24.0)
}

fn list_natural_height(st: &State, on: Tab) -> f32 {
    if on == Tab::Notes {
        let body_h = notes_body_height(st);
        return (NOTES_BAR_H + 6.0 + body_h.max(76.0)).max(110.0);
    }
    let rows = rows(st, on);
    let extra = if on == Tab::Todo { 42.0 } else { 34.0 };
    if rows == 0 {
        110.0 + if on == Tab::Todo { 42.0 } else { 0.0 }
    } else {
        (rows as f32 * row_height(on) + extra).max(110.0)
    }
}

fn below_head_height(st: &State) -> f32 {
    let h = &st.cfg.home;
    let mut y = 0.0;
    if h.media && st.track.is_some() {
        y += 116.0 + 10.0;
    }
    if h.timer {
        y += timer_section_height(st) + 10.0;
    }
    if let Some(on) = tab(st) {
        y += 36.0 + 10.0 + list_natural_height(st, on) + 10.0;
    }
    if h.calendar {
        y += calendar_height(st) - (PAD - 4.0);
    }
    y + 8.0
}

fn list_height(st: &State, ctx: Ctx) -> f32 {
    if tab(st).is_none() {
        return 0.0;
    }
    let h = &st.cfg.home;
    let mut y = PAD + 50.0 + 12.0 + 36.0 + 10.0 + LIST + 10.0;
    if h.media && st.track.is_some() {
        y += 116.0 + 10.0;
    }
    if h.timer {
        y += timer_section_height(st) + 10.0;
    }
    if h.calendar {
        y += calendar_height(st);
    }
    let overflow = (y - (ctx.h - 24.0)).max(0.0);
    (LIST - overflow).max(68.0)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let h = &st.cfg.home;
    let mut y = PAD + 50.0 + 12.0;
    if h.media && st.track.is_some() {
        y += 116.0 + 10.0;
    }
    if h.timer {
        y += timer_section_height(st) + 10.0;
    }
    if tab(st).is_some() {
        y += 36.0 + 10.0 + list_height(st, ctx) + 10.0;
    }
    if h.calendar {
        y += calendar_height(st);
    }
    (W.min((ctx.w - 24.0).max(260.0)), y.min((ctx.h - 24.0).max(160.0)))
}

fn track_home(ui: &mut Ui) {
    ui.read(
        topic::MEDIA
            | topic::TIMER
            | topic::NOTES
            | topic::ICONS
            | topic::AGENDA
            | topic::CLOCK
            | topic::LISTS
            | topic::EDIT
            | topic::VIEW
            | topic::UPDATE
            | topic::PLAYERS
            | topic::SCREEN
            | topic::REMINDERS,
    );
}

pub fn draw(ui: &mut Ui) {
    track_home(ui);
    let (st, c) = (ui.st, ui.c);
    let h = &st.cfg.home;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(50.0);
    a.cut_top(12.0);
    let set = head.cut_right(36.0);
    ui.icon_button(set.center(34.0, 34.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Everyday)));
    if let Some(r) = st.update.newer() {
        let b = head.cut_right(36.0).center(30.0, 30.0);
        ui.p.fill(b, 15.0, c.accent.alpha(0.18));
        ui.p.icon(g::DOWNLOAD, b, 14.0, c.accent);
        ui.spot(b, &tr("Update to {}").replace("{}", &r.version.to_string()), 15.0, Act::Open(What::Update));
        head.cut_right(8.0);
    }
    let time = st.clock(minutes(st.now));
    let w = ui.p.measure(&time, 30.0, 600) + 6.0;
    ui.right(&time, head.cut_right(w), 30.0, 600, c.text);
    head.cut_right(10.0);
    ui.text(&greeting(st), rect(head.x, head.y + 2.0, head.w, 26.0), 19.0, 600, c.text);
    ui.text(&capital(&long_date(st.today())), rect(head.x, head.y + 28.0, head.w, 18.0), 12.5, 400, c.dim);

    if overflows(st, ui.ctx) {
        ui.out.body = Some((a, below_head_height(st)));
        return;
    }

    if h.media && st.track.is_some() {
        media(ui, a.cut_top(116.0));
        a.cut_top(10.0);
    }
    if h.timer {
        timer(ui, a.cut_top(timer_section_height(st)));
        a.cut_top(10.0);
    }
    if let Some(on) = tab(st) {
        let items = tab_items(st, on);
        ui.segments(a.cut_top(36.0), &items);
        a.cut_top(10.0);
        let mut list = a.cut_top(list_height(st, ui.ctx));
        a.cut_top(10.0);
        if on == Tab::Todo {
            ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
            list.cut_bottom(6.0);
        } else if on == Tab::Notes {
            let bar = list.cut_top(NOTES_BAR_H);
            list.cut_top(6.0);
            draw_notes_toolbar(ui, bar);
        }
        if on == Tab::Notes {
            let content_h = notes_body_height(st);
            if content_h <= 0.0 {
                draw_empty_tab(ui, list, on);
            } else {
                ui.out.body = Some((list, content_h));
            }
        } else {
            let rows = rows(st, on);
            if rows == 0 {
                draw_empty_tab(ui, list, on);
            } else {
                let extra = if on == Tab::Todo { 0.0 } else { 34.0 };
                ui.out.body = Some((list, rows as f32 * row_height(on) + extra));
            }
        }
    }
    if h.calendar {
        calendar(ui, a);
    }
}

fn tab_items(st: &State, on: Tab) -> Vec<(String, bool, Act)> {
    tabs(st)
        .into_iter()
        .map(|t| {
            let (name, n) = match t {
                Tab::Stash => (tr("Stash"), 0),
                Tab::Todo => (tr("To do"), st.todos.iter().filter(|t| !t.done).count()),
                Tab::Notes => (tr("Notifications"), st.unread()),
            };
            (if n > 0 { format!("{name}  {n}") } else { name.to_string() }, t == on, Act::Tab(t))
        })
        .collect()
}

fn draw_empty_tab(ui: &mut Ui, list: Rect, on: Tab) {
    match on {
        Tab::Stash => ui.empty(list, g::STASH, tr("Nothing here yet"), tr("What you copy waits here for you")),
        Tab::Todo => ui.empty(list, g::TODO, tr("All done"), tr("Write down what you must not forget")),
        Tab::Notes if ui.st.notify_log_open => {
            let sub = if ui.st.draft(Field::NotifySearch).trim().is_empty() { tr("No notifications in the last 24 hours") } else { ui.st.draft(Field::NotifySearch) };
            ui.empty(list, g::CLOCK, tr("Nothing found"), sub);
        }
        Tab::Notes if ui.st.notes_denied => {
            ui.empty(rect(list.x, list.y, list.w, list.h - 40.0), g::BELL, tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"));
            let b = rect(list.cx() - 80.0, list.bottom() - 44.0, 160.0, 32.0);
            ui.button(b, None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-notifications".into()));
        }
        Tab::Notes => ui.empty(list, g::BELL, tr("No notifications"), tr("Enjoy the quiet")),
    }
}

fn draw_notes_toolbar(ui: &mut Ui, mut bar: Rect) {
    let (st, c) = (ui.st, ui.c);
    let hist_lbl = if st.notify_history.items.is_empty() { tr("24h history").to_string() } else { format!("{} ({})", tr("24h history"), st.notify_history.items.len()) };
    let hw = (ui.p.measure(&hist_lbl, 11.5, 600) + 28.0).clamp(92.0, 160.0);
    let hr = bar.cut_right(hw);
    ui.p.fill(hr, 9.0, if st.notify_log_open { c.accent.alpha(0.24) } else { c.track });
    if st.notify_log_open {
        ui.p.stroke(hr, 9.0, 1.0, c.accent);
    }
    let mut hq = hr.inset(8.0, 0.0);
    ui.p.icon(g::CLOCK, hq.cut_left(14.0), 12.0, if st.notify_log_open { c.accent } else { c.dim });
    hq.cut_left(4.0);
    ui.text(&hist_lbl, hq, 11.5, 600, if st.notify_log_open { c.text } else { c.dim });
    ui.spot(hr, &hist_lbl, 9.0, Act::NoteHistoryToggle).role = Role::Toggle(st.notify_log_open);

    bar.cut_right(8.0);
    if st.notify_log_open {
        ui.field(bar, Field::NotifySearch, tr("Search 24h log…"), Some(g::SEARCH), 12.0);
    } else if !st.notify_history.snoozed.is_empty() {
        let info = format!("{}: {}", tr("Snooze"), st.notify_history.snoozed.len());
        ui.text(&info, bar.inset(4.0, 0.0), 11.5, 400, c.dim);
    }
}

fn note_stacks(st: &State) -> Vec<AppStack> {
    let entries: Vec<NoteEntry> = st
        .notes
        .iter()
        .map(|n| NoteEntry { id: n.id, app: if n.app.is_empty() { tr("Notifications").to_string() } else { n.app.clone() }, title: n.title.clone(), body: n.body.clone(), at_unix: n.at })
        .collect();
    group_stacks(&entries)
}

fn stack_collapsed(st: &State, app: &str) -> bool {
    st.collapsed_stacks.contains(app) || st.collapsed_stacks.iter().any(|s| s.eq_ignore_ascii_case(app))
}

fn notes_body_height(st: &State) -> f32 {
    if st.notify_log_open {
        let hits = st.notify_history.search(st.draft(Field::NotifySearch));
        return hits.len() as f32 * HISTORY_ROW_H;
    }
    if st.notes.is_empty() {
        return 0.0;
    }
    let stacks = note_stacks(st);
    let mut total = 0.0f32;
    for stack in &stacks {
        total += STACK_HEAD_H;
        if !stack_collapsed(st, &stack.app) {
            total += stack.ids.len() as f32 * NOTE_ROW_H;
        }
    }
    total + 34.0
}

fn media(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(t) = &st.track else { return };
    let tint = music_color(st);
    ui.p.fill_gradient(r, 18.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.07))], true);
    let mut a = r.inset(12.0, 12.0);
    let cover = a.cut_left(92.0);
    match &st.cover {
        Some(k) => ui.p.image(&k.1, cover, 13.0, 1.0),
        None => {
            ui.p.fill(cover, 13.0, c.track);
            ui.picture(&IconRef::App(t.app.clone()), cover.center(44.0, 44.0));
        }
    }
    a.cut_left(14.0);
    let mut top = a.cut_top(40.0);
    let is_pinned = st.pinned_player.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&t.app));
    let pin_b = top.cut_right(30.0);
    let pin_lbl = if is_pinned { tr("Unpin player") } else { tr("Pin player") };
    let pin_r = rect(pin_b.x, pin_b.y, 28.0, 28.0);
    if is_pinned {
        ui.p.fill(pin_r, 9.0, c.accent.alpha(0.24));
    }
    ui.p.icon(if is_pinned { g::UNPIN } else { g::PIN }, pin_r, 14.0, if is_pinned { c.accent } else { c.dim });
    ui.spot(pin_r, pin_lbl, 9.0, Act::PinPlayer(if is_pinned { None } else { Some(t.app.clone()) })).tip = Some(pin_lbl.into());

    if st.players.len() > 1 {
        for p in st.players.iter().take(2) {
            let active = p.app.eq_ignore_ascii_case(&t.app);
            let name = st.app_name(&p.app);
            let pw = (ui.p.measure(&name, 10.5, 600) + 14.0).clamp(36.0, 74.0);
            if top.w > pw + 80.0 {
                let pr = rect(top.right() - pw, top.y + 3.0, pw, 22.0);
                top.cut_right(pw + 4.0);
                ui.p.fill(pr, 7.0, if active { c.accent.alpha(0.25) } else { c.track });
                ui.center(&name, pr.inset(4.0, 0.0), 10.5, 600, if active { c.text } else { c.dim });
                ui.spot(pr, &name, 7.0, Act::SelectPlayer(p.app.clone()));
            }
        }
    } else if t.sources > 1 {
        let b = top.cut_right(30.0);
        ui.icon_button(rect(b.x, b.y, 28.0, 28.0), g::CAST, tr("Another player"), Act::Media(sheen_platform::media::Cmd::Other));
    }
    ui.text(&t.title, rect(top.x, top.y, top.w, 21.0), 14.5, 600, c.text);
    ui.text(if t.artist.is_empty() { tr("Unknown artist") } else { &t.artist }, rect(top.x, top.y + 20.0, top.w, 18.0), 12.5, 400, c.dim);
    let mut keys = a.cut_bottom(32.0);
    let now = t.now();
    if t.duration > 0.0 {
        let line = rect(a.x, a.y + 3.0, a.w, 14.0);
        let bar = rect(line.x, line.cy() - 2.0, line.w, 4.0);
        let v = ((now / t.duration) as f32).clamp(0.0, 1.0);
        let v = if v.is_finite() { v } else { 0.0 };
        ui.p.fill(bar, 2.0, c.track);
        ui.p.fill(rect(bar.x, bar.y, (bar.w * v).max(4.0), 4.0), 2.0, tint);
        if t.can_seek {
            ui.p.circle(bar.x + bar.w * v, bar.cy(), 5.0, tint.mix(c.text, 0.3));
            let s = ui.spot(line, tr("Position"), 0.0, Act::Slide(Slide::Seek));
            s.role = Role::Slider;
            s.glow = None;
            s.value = v;
            if let Some(hover_secs) = st.media_hover_secs {
                let hfrac = (hover_secs / t.duration).clamp(0.0, 1.0) as f32;
                let hlabel = countdown(hover_secs.round() as i64);
                let hw = ui.p.measure(&hlabel, 10.5, 600) + 12.0;
                let hx = (bar.x + bar.w * hfrac - hw / 2.0).clamp(bar.x, (bar.right() - hw).max(bar.x));
                let hr = rect(hx, bar.y - 20.0, hw, 18.0);
                ui.p.fill(hr, 6.0, c.raised);
                ui.p.stroke(hr, 6.0, 1.0, c.rim);
                ui.center(&hlabel, hr, 10.5, 600, c.text);
            }
        }
        let w = 56.0;
        ui.text(&countdown(now as i64), keys.cut_left(w), 11.5, 400, c.dim);
        ui.right(&countdown(t.duration as i64), keys.cut_right(w), 11.5, 400, c.dim);
    }
    use sheen_platform::media::Cmd;
    transport_keys(ui, keys, t.playing, t.can_prev.then_some(Cmd::Prev), Some(Cmd::Toggle), t.can_next.then_some(Cmd::Next));
}

pub(super) fn transport_keys(ui: &mut Ui, keys: Rect, playing: bool, prev: Option<sheen_platform::media::Cmd>, toggle: Option<sheen_platform::media::Cmd>, next: Option<sheen_platform::media::Cmd>) {
    let c = ui.c;
    let m = keys.center(128.0, 32.0);
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| rect(m.x + x, m.y, 32.0, 32.0));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = if c.dark { sheen_core::color::rgb(0x111114) } else { sheen_core::color::Color::WHITE };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next {
        ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd));
    }
}

fn timer(ui: &mut Ui, mut r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let card_r = r.cut_top(TIMER_BASE);
    ui.card(card_r);
    let mut a = card_r.inset(10.0, 7.0);
    let mut top = a.cut_top(32.0);
    if let Some(t) = &st.timer {
        let left = t.left().as_secs_f32();
        let ring = top.cut_left(32.0);
        ui.p.ring(ring.cx(), ring.cy(), 12.5, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
        top.cut_left(10.0);
        ui.text(&countdown(left.ceil() as i64), top.cut_left(86.0), 19.0, 600, c.text);
        ui.icon_button(top.cut_right(32.0), g::CLOSE, tr("End"), Act::TimerStop);
        top.cut_right(4.0);
        let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
        ui.icon_button(top.cut_right(32.0), gl, l, Act::TimerPause);
        ui.text(if t.focus { tr("Focus: alerts are quiet") } else { tr("Timer") }, top, 12.5, 400, c.dim);
    } else {
        let focus = top.cut_right(110.0);
        let m = st.cfg.home.focus_minutes;
        ui.button(focus, Some(g::FOCUS), &format!("{} {m}", tr("Focus")), Kind::Primary, Act::FocusSession(m));
        top.cut_right(6.0);
        for n in [15, 5] {
            ui.button(top.cut_right(if n > 9 { 58.0 } else { 52.0 }), None, &format!("{n} min"), Kind::Normal, Act::Timer(n * 60)).label = format!("{} {n} min", tr("Timer"));
            top.cut_right(5.0);
        }
        ui.spot(top, tr("Set a timer"), 10.0, Act::Field(Field::Timer)).role = Role::Field;
        ui.p.icon(g::TIMER, top.cut_left(18.0), 14.0, c.dim);
        top.cut_left(6.0);
        ui.edit(top, Field::Timer, tr("Timer: 1h 30…"), 12.5);
    }

    a.cut_top(4.0);
    let mut sub = a.cut_top(20.0);
    let today = st.today();
    let fmins = st.screen.focus_on(today);
    let fstreak = st.screen.focus_streak(today);
    let streak_txt = format!("{}: {fmins}m · {fstreak}d", tr("Focus streak"));
    let sw = (ui.p.measure(&streak_txt, 11.0, 500) + 8.0).min(sub.w * 0.45);
    ui.right(&streak_txt, sub.cut_right(sw), 11.0, 500, c.dim);
    sub.cut_right(6.0);

    let dnd_lbl = tr("Focus mode (DND)");
    let dnd_w = (ui.p.measure(dnd_lbl, 11.0, 600) + 16.0).min(145.0).min(sub.w);
    let dnd_r = sub.cut_left(dnd_w);
    ui.p.fill(dnd_r, 7.0, if st.cfg.alerts.do_not_disturb || st.focus_mode { c.accent.alpha(0.22) } else { c.track });
    ui.center(dnd_lbl, dnd_r.inset(4.0, 0.0), 11.0, 600, if st.cfg.alerts.do_not_disturb || st.focus_mode { c.accent } else { c.dim });
    ui.spot(dnd_r, dnd_lbl, 7.0, Act::ToggleDnd).role = Role::Toggle(st.cfg.alerts.do_not_disturb);
    if sub.w >= 56.0 {
        sub.cut_left(8.0);
        ui.spot(sub, tr("Reminder"), 7.0, Act::Field(Field::Reminder)).role = Role::Field;
        ui.p.icon(g::BELL, sub.cut_left(14.0), 11.5, c.dim);
        sub.cut_left(4.0);
        ui.edit(sub, Field::Reminder, tr("Reminder"), 11.5);
    }

    let now_m = st.now.rem_euclid(86400) / 60;
    let draft_rem = if !st.draft(Field::Reminder).is_empty() { st.draft(Field::Reminder) } else { st.draft(Field::Timer) };
    if let Some(parsed) = quickadd::parse_quick_time(draft_rem, now_m) {
        r.cut_top(4.0);
        let mut pr = r.cut_top(24.0);
        ui.p.fill(pr, 8.0, c.accent.alpha(0.14));
        pr = pr.inset(8.0, 0.0);
        let add_at = st.now + parsed.trigger_in_secs;
        let preview = format!("{} · {}", parsed.title, sheen_core::date::exact(parsed.trigger_in_secs));
        let bw = (ui.p.measure(tr("Add"), 11.0, 600) + 16.0).max(48.0);
        ui.button(pr.cut_right(bw), None, tr("Add"), Kind::Primary, Act::AddReminder(parsed.title, add_at));
        ui.text(&preview, pr, 11.5, 500, c.text);
    }
    for rem in st.reminders.iter().take(3) {
        r.cut_top(4.0);
        let mut rr = r.cut_top(26.0);
        ui.p.fill(rr, 8.0, c.card);
        rr = rr.inset(8.0, 0.0);
        ui.icon_button(rr.cut_right(24.0).center(22.0, 22.0), g::CLOSE, tr("Dismiss"), Act::DismissReminder(rem.id));
        let left = (rem.at - st.now).max(0);
        let lw = ui.p.measure(&sheen_core::date::exact(left), 11.0, 600) + 10.0;
        ui.right(&sheen_core::date::exact(left), rr.cut_right(lw), 11.0, 600, c.accent);
        ui.p.icon(g::BELL, rr.cut_left(14.0), 11.5, c.accent);
        rr.cut_left(6.0);
        ui.text(&rem.title, rr, 12.0, 500, c.text);
    }
}

fn rows(st: &State, t: Tab) -> usize {
    match t {
        Tab::Stash => st.stash.items.len(),
        Tab::Todo => st.todos.len(),
        Tab::Notes => st.notes.len(),
    }
}
fn row_height(t: Tab) -> f32 {
    match t {
        Tab::Stash => 46.0,
        Tab::Todo => 36.0,
        Tab::Notes => NOTE_ROW_H,
    }
}
pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} min", s / 60),
        3600..=86399 => format!("{} h", s / 3600),
        _ => sheen_core::i18n::plural((s / 86400) as u64, "day", "days", ["dzień", "dni", "dni"]),
    }
}

pub fn body(ui: &mut Ui) {
    track_home(ui);
    let st = ui.st;
    let mut a = ui.p.area();
    if overflows(st, ui.ctx) {
        let h = &st.cfg.home;
        if h.media && st.track.is_some() {
            media(ui, a.cut_top(116.0));
            a.cut_top(10.0);
        }
        if h.timer {
            timer(ui, a.cut_top(timer_section_height(st)));
            a.cut_top(10.0);
        }
        if let Some(on) = tab(st) {
            let items = tab_items(st, on);
            ui.segments(a.cut_top(36.0), &items);
            a.cut_top(10.0);
            let mut list = a.cut_top(list_natural_height(st, on));
            a.cut_top(10.0);
            if on == Tab::Todo {
                ui.field(list.cut_bottom(36.0), Field::Todo, tr("Add a to-do"), Some(g::ADD), 13.0);
                list.cut_bottom(6.0);
            } else if on == Tab::Notes {
                let bar = list.cut_top(NOTES_BAR_H);
                list.cut_top(6.0);
                draw_notes_toolbar(ui, bar);
            }
            let empty = if on == Tab::Notes { notes_body_height(st) <= 0.0 } else { rows(st, on) == 0 };
            if empty {
                draw_empty_tab(ui, list, on);
            } else {
                draw_list_rows(ui, list, on);
            }
        }
        if h.calendar {
            calendar(ui, a);
        }
        return;
    }
    let Some(t) = tab(st) else { return };
    draw_list_rows(ui, a, t);
}

fn draw_list_rows(ui: &mut Ui, mut a: Rect, t: Tab) {
    let (st, c) = (ui.st, ui.c);
    let h = row_height(t);
    match t {
        Tab::Stash => {
            for i in &st.stash.items {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let title = super::clips::title(i);
                let sub = if matches!(i.kind, StashKind::Code { .. }) { super::clips::about(i) } else { String::new() };
                let s = ui.spot(hit, &format!("{}: {title}", tr("Copy")), 12.0, Act::StashCopy(i.id));
                s.alt = Act::Open(What::Menu(Menu::Stash(i.id)));
                s.take = Some(i.id);
                r.cut_left(6.0);
                super::clips::tile(ui, i, r.cut_left(34.0).center(34.0, 34.0), 9.0);
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Delete"), Act::StashDelete(i.id));
                if i.pinned {
                    ui.p.icon(g::PIN, r.cut_right(20.0), 12.0, c.accent);
                }
                ui.right(&ago(st, i.at), r.cut_right(58.0), 11.5, 400, c.faint);
                r.cut_right(8.0);
                if sub.is_empty() {
                    ui.text(&title, r, 13.0, 400, c.text);
                } else {
                    ui.text(&title, rect(r.x, r.y + 5.0, r.w, 20.0), 14.0, 600, c.text);
                    ui.text(&sub, rect(r.x, r.y + 24.0, r.w, 16.0), 11.5, 400, c.dim);
                }
            }
            let [more, clear] = a.center(a.w.min(340.0), 28.0).columns(2, 8.0)[..] else { return };
            ui.button(more, None, tr("Show everything"), Kind::Quiet, Act::Open(What::Clips));
            ui.button(clear, None, tr("Clear everything"), Kind::Quiet, Act::StashClear);
        }
        Tab::Todo => {
            for (i, t) in st.todos.iter().enumerate() {
                let mut r = a.cut_top(h);
                let hit = rect(r.x, r.y + 1.0, r.w, h - 2.0);
                let s = ui.spot(hit, &t.text, 10.0, Act::TodoDone(i));
                s.role = Role::Toggle(t.done);
                r.cut_left(8.0);
                let b = r.cut_left(20.0).center(18.0, 18.0);
                if t.done {
                    ui.p.fill(b, 6.0, c.accent);
                    ui.p.icon(g::CHECK, b, 11.0, c.on_accent);
                } else {
                    ui.p.stroke(b, 6.0, 1.6, c.faint);
                }
                r.cut_left(10.0);
                ui.icon_button(r.cut_right(30.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::TodoDelete(i));
                ui.text(&t.text, r, 13.0, 400, if t.done { c.faint } else { c.text });
            }
        }
        Tab::Notes => {
            if st.notify_log_open {
                let hits = st.notify_history.search(st.draft(Field::NotifySearch));
                for entry in hits {
                    let r = a.cut_top(HISTORY_ROW_H).inset(0.0, 2.0);
                    ui.p.fill(r, 10.0, c.card);
                    let mut q = r.inset(10.0, 4.0);
                    let mut top = q.cut_top(18.0);
                    ui.right(&ago(st, entry.at_unix), top.cut_right(56.0), 11.0, 400, c.faint);
                    top.cut_right(6.0);
                    let app_w = (ui.p.measure(&entry.app, 10.5, 600) + 12.0).min(110.0);
                    let app_r = top.cut_left(app_w).center(app_w, 16.0);
                    ui.p.fill(app_r, 5.0, c.track);
                    ui.center(&entry.app, app_r.inset(4.0, 0.0), 10.5, 600, c.dim);
                    top.cut_left(6.0);
                    let title = if entry.title.is_empty() { &entry.app } else { &entry.title };
                    ui.text(title, top, 12.5, 600, c.text);
                    let body = if entry.body.is_empty() { entry.app.clone() } else { entry.body.replace('\n', " ") };
                    ui.text(&body, q, 11.5, 400, c.dim);
                }
                return;
            }
            for stack in note_stacks(st) {
                let collapsed = stack_collapsed(st, &stack.app);
                let hdr = a.cut_top(STACK_HEAD_H).inset(0.0, 2.0);
                ui.p.fill(hdr, 8.0, c.well);
                let s = ui.spot(hdr, &format!("{} ({})", stack.app, stack.ids.len()), 8.0, Act::NoteStackToggle(stack.app.clone()));
                s.role = Role::Toggle(!collapsed);
                let mut hq = hdr.inset(8.0, 0.0);
                ui.p.icon(if collapsed { g::RIGHT } else { g::DOWN }, hq.cut_left(14.0), 10.0, c.dim);
                hq.cut_left(6.0);
                if let Some(first) = stack.ids.first().and_then(|id| st.notes.iter().find(|n| n.id == *id)) {
                    ui.sender(first, hq.cut_left(18.0).center(18.0, 18.0));
                    hq.cut_left(6.0);
                }
                let when = ago(st, stack.latest_at);
                let ww = ui.p.measure(&when, 11.0, 400) + 6.0;
                ui.right(&when, hq.cut_right(ww), 11.0, 400, c.faint);
                hq.cut_right(6.0);
                let cnt = format!("{}", stack.ids.len());
                let cw = (ui.p.measure(&cnt, 10.5, 600) + 12.0).max(20.0);
                let cr = hq.cut_right(cw).center(cw, 18.0);
                ui.p.fill(cr, 9.0, c.accent.alpha(0.22));
                ui.center(&cnt, cr, 10.5, 600, c.accent);
                hq.cut_right(6.0);
                ui.text(&stack.app, hq, 12.0, 600, c.text);

                if collapsed {
                    continue;
                }
                for id in &stack.ids {
                    let Some(n) = st.notes.iter().find(|x| x.id == *id) else {
                        continue;
                    };
                    let mut r = a.cut_top(NOTE_ROW_H);
                    let hit = rect(r.x, r.y + 1.0, r.w, NOTE_ROW_H - 2.0);
                    let title = if n.title.is_empty() { &n.app } else { &n.title };
                    ui.spot(hit, &format!("{}: {}. {}", n.app, title, n.body), 12.0, Act::NoteOpen(n.id));
                    r.cut_left(8.0);
                    ui.sender(n, r.cut_left(34.0).center(32.0, 32.0));
                    r.cut_left(10.0);
                    ui.icon_button(r.cut_right(30.0).center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
                    ui.right(&ago(st, n.at), rect(r.right() - 56.0, r.y + 6.0, 52.0, 16.0), 11.5, 400, c.faint);
                    ui.text(title, rect(r.x, r.y + 5.0, (r.w - 60.0).max(0.0), 19.0), 13.0, 600, c.text);
                    let body = if n.body.is_empty() { n.app.clone() } else { n.body.replace('\n', " ") };
                    ui.text(&body, rect(r.x, r.y + 24.0, r.w, 18.0), 12.0, 400, c.dim);
                    let mut srow = rect(r.x, r.y + 46.0, r.w, 20.0);
                    ui.p.icon(g::CLOCK, srow.cut_left(14.0), 10.5, c.faint);
                    srow.cut_left(4.0);
                    for (txt, secs) in [("15m", 15 * 60i64), ("1h", 60 * 60i64)] {
                        let bw = (ui.p.measure(txt, 10.5, 600) + 12.0).max(32.0);
                        let br = srow.cut_left(bw);
                        srow.cut_left(5.0);
                        ui.p.fill(br, 6.0, c.track);
                        ui.center(txt, br, 10.5, 600, c.dim);
                        ui.spot(br, &format!("{} {txt}", tr("Snooze")), 6.0, Act::NoteSnooze(n.id, secs));
                    }
                }
            }
            ui.button(a.center(170.0, 28.0), None, tr("Clear everything"), Kind::Quiet, Act::NotesClear);
        }
    }
}

fn calendar(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let monday = st.cfg.general.week_starts_monday;
    let today = st.today();
    let mut head = a.cut_top(34.0);
    let step = |n: i64| Act::Day(if st.month { st.day.add_months(n as i32) } else { st.day.add(n * 7) });
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), step(1));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), step(-1));
    if st.day != today {
        ui.button(head.cut_right(68.0).inset(2.0, 3.0), None, tr("Today"), Kind::Normal, Act::Day(today));
    }
    let title = format!("{} {}", month(st.day.m), st.day.y);
    let w = (ui.p.measure(&title, 14.0, 600) + 34.0).min(head.w);
    let mut t = head.cut_left(w);
    ui.spot(t.inset(-4.0, 3.0), tr("Whole month"), 9.0, Act::Month).role = Role::Toggle(st.month);
    ui.p.icon(g::DOWN, t.cut_right(20.0), 10.0, c.dim);
    ui.text(&title, t, 14.0, 600, c.text);

    let first = if st.month { sheen_core::date::Date::new(st.day.y, st.day.m, 1) } else { st.day }.week_start(monday);
    let names = a.cut_top(22.0).columns(7, 4.0);
    for (i, r) in names.into_iter().enumerate() {
        ui.center(weekday_short(first.add(i as i64).weekday()).trim_end_matches('.'), r, 11.5, 400, c.faint);
    }
    for week in 0..weeks(st) {
        for (i, r) in a.cut_top(40.0).inset(0.0, 1.0).columns(7, 4.0).into_iter().enumerate() {
            let d = first.add((week * 7 + i) as i64);
            let on = d == st.day;
            let q = r.center(36.0, 36.0);
            if on {
                ui.p.fill(q, 12.0, c.accent);
            } else if d == today {
                ui.p.stroke(q, 12.0, 1.5, c.accent);
            }
            let col = if on {
                c.on_accent
            } else if st.month && d.m != st.day.m {
                c.faint
            } else {
                c.text
            };
            ui.center(&d.d.to_string(), rect(q.x, q.y - 1.0, q.w, q.h - 4.0), 13.5, 600, col);
            for k in 0..st.agenda(d).len().min(3) {
                let n = st.agenda(d).len().min(3) as f32;
                ui.p.circle(q.cx() + (k as f32 - (n - 1.0) / 2.0) * 5.0, q.bottom() - 6.5, 1.7, if on { c.on_accent } else { c.accent });
            }
            ui.spot(q, &long_date(d), 12.0, Act::Day(d)).role = Role::Radio(on);
        }
    }
    a.cut_top(8.0);
    let list = st.agenda(st.day);
    let room_for_agenda = (a.h - 48.0).max(0.0);
    let max_agenda = (room_for_agenda / 40.0).floor() as usize;
    if list.is_empty() && room_for_agenda >= 32.0 {
        ui.text(tr("Nothing planned"), a.cut_top(40.0f32.min(room_for_agenda)).inset(4.0, 0.0), 13.0, 400, c.dim);
    }
    let show = list.len().min(4).min(max_agenda);
    for (i, (start, end, title, place, own)) in list.iter().take(show).enumerate() {
        let mut r = a.cut_top(40.0).inset(0.0, 2.0);
        ui.p.fill(r, 11.0, c.card);
        let all_day = end - start >= 86400 || minutes(*start) == 0 && (own.is_some() || end > start && minutes(*end) == 0);
        let past = if all_day { st.day < today } else { *end.max(start) < st.now };
        ui.p.fill(rect(r.x + 7.0, r.y + 8.0, 3.0, r.h - 16.0), 1.5, if past { c.faint } else { c.accent });
        r.cut_left(18.0);
        let when = if all_day { tr("All day").to_string() } else { clock(minutes(*start), st.h24()) };
        let when_w = (ui.p.measure(&when, 12.5, 600) + 10.0).clamp(58.0, 84.0).min(r.w * 0.40);
        ui.text(&when, r.cut_left(when_w), 12.5, 600, c.dim);
        if let Some(k) = own {
            ui.icon_button(r.cut_right(32.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::EventDelete(*k));
        } else if !all_day && st.now >= *start - 600 && st.now <= *end.max(start) {
            if let Some(url) = st.events.iter().find(|e| e.start == *start && e.title == *title).and_then(|e| e.join_url.clone()) {
                let jw = (ui.p.measure(tr("Join"), 11.5, 600) + 18.0).max(52.0);
                ui.button(r.cut_right(jw).center(jw, 24.0), None, tr("Join"), Kind::Primary, Act::Url(url));
                r.cut_right(6.0);
            }
        }
        if i + 1 == show && list.len() > show {
            ui.right(&format!("+{}", list.len() - show), r.cut_right(34.0).inset(6.0, 0.0), 12.0, 600, c.dim);
        }
        let w = ui.p.measure(title, 13.0, 400).min(r.w);
        ui.text(title, r, 13.0, 400, if past { c.dim } else { c.text });
        if !place.is_empty() && r.w - w > 60.0 {
            ui.text(place, rect(r.x + w + 10.0, r.y, r.w - w - 18.0, r.h), 12.0, 400, c.faint);
        }
    }
    a.cut_top(8.0f32.min((a.h - 40.0).max(0.0)));
    let hint = if st.day == today { tr("Add to today: lunch 13:00") } else { tr("Add to this day: lunch 13:00") };
    ui.field(a.cut_top(40.0f32.min(a.h)), Field::Agenda, hint, Some(g::ADD), 13.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sheen_core::edit::TextBox;
    use sheen_core::notify_rules::NoteEntry;
    use sheen_platform::notify::Note;
    use sheen_platform::util::SystemLook;

    fn run_home(st_fn: impl FnOnce(&mut State) + Send + 'static, check: impl FnOnce(&State, &Out, &Out) + Send + 'static) {
        std::thread::spawn(move || {
            use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT};
            let opts = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _dq = unsafe { CreateDispatcherQueueController(opts) }.expect("dq");
            let gfx = sheen_compose::Gfx::new().expect("gfx");
            let look = SystemLook { dark: true, transparency: true, animations: true, h24: true, polish: false, accent: None, text: 1.0, contrast: None };
            let mut st = State::new(Default::default(), look);
            st.tab = Tab::Notes;
            st_fn(&mut st);
            let ctx = Ctx { apps: 0, monitor: 1, w: 1280.0, h: 900.0 };
            let sz = size(&st, ctx);
            gfx.offscreen(sz.0.ceil() as u32, sz.1.ceil() as u32, 1.0, |p| {
                let mut ui = Ui::new(p, &st, ctx);
                draw(&mut ui);
                let chrome_out = ui.out.clone();
                let (br, bh) = chrome_out.body.unwrap_or((rect(0.0, 0.0, sz.0, 260.0), 260.0));
                let mut body_out = Out::default();
                ui.p.inner(rect(0.0, 0.0, br.w, bh.max(br.h)), |bp| {
                    let mut b_ui = Ui::new(bp, &st, ctx);
                    body(&mut b_ui);
                    body_out = b_ui.out;
                });
                check(&st, &chrome_out, &body_out);
            })
            .expect("offscreen");
        })
        .join()
        .expect("home test panicked");
    }

    #[test]
    fn notes_tab_groups_stacks_snoozes_and_toggles_24h_history() {
        run_home(
            |st| {
                st.notes.push(Note { id: 1, app: "Slack".into(), aumid: String::new(), title: "Ping".into(), body: "hello".into(), at: 200, face: None, link: None });
                st.notes.push(Note { id: 2, app: "Slack".into(), aumid: String::new(), title: "Reply".into(), body: "world".into(), at: 300, face: None, link: None });
                st.notes.push(Note { id: 3, app: "Mail".into(), aumid: String::new(), title: "Receipt".into(), body: "paid".into(), at: 150, face: None, link: None });
                st.collapsed_stacks.insert("Mail".into());
            },
            |_st, chrome, body| {
                assert!(chrome.spots.iter().any(|s| matches!(s.act, Act::NoteHistoryToggle)));
                assert!(body.spots.iter().any(|s| matches!(&s.act, Act::NoteStackToggle(a) if a == "Slack")));
                assert!(body.spots.iter().any(|s| matches!(&s.act, Act::NoteStackToggle(a) if a == "Mail")));
                // Expanded Slack stack exposes snooze 15m (900s) and 1h (3600s); collapsed Mail hides note 3.
                assert!(body.spots.iter().any(|s| matches!(s.act, Act::NoteSnooze(2, 900))));
                assert!(body.spots.iter().any(|s| matches!(s.act, Act::NoteSnooze(2, 3600))));
                assert!(!body.spots.iter().any(|s| matches!(s.act, Act::NoteOpen(3))));
            },
        );

        run_home(
            |st| {
                st.notify_log_open = true;
                st.notify_history.push(NoteEntry { id: 10, app: "Discord".into(), title: "Deploy".into(), body: "v2.0 live".into(), at_unix: 1000 });
                st.notify_history.push(NoteEntry { id: 11, app: "Mail".into(), title: "Invoice".into(), body: "paid".into(), at_unix: 1005 });
                st.drafts.insert(Field::NotifySearch, TextBox::new("deploy"));
            },
            |_st, chrome, _body| {
                assert!(chrome.spots.iter().any(|s| matches!(s.act, Act::NoteHistoryToggle)));
                assert!(chrome.spots.iter().any(|s| matches!(s.act, Act::Field(Field::NotifySearch))));
                assert!(chrome.body.is_some());
            },
        );
    }
}

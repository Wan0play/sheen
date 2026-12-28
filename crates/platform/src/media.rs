//! What is playing, from whichever app plays it.
use crate::image::{self, Pixels};
use crate::util::{Actor, InboxItem, InboxSender};
use crate::Post;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::*;
use windows::Win32::System::Threading::INFINITE;

type Session = GlobalSystemMediaTransportControlsSession;
type Manager = GlobalSystemMediaTransportControlsSessionManager;

#[derive(Clone, Debug)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixels>>,
    pub playing: bool,
    /// Seconds at the moment `at`.
    pub position: f64,
    pub duration: f64,
    pub at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    /// How many apps offer something to play.
    pub sources: usize,
}
impl Track {
    pub fn now(&self) -> f64 {
        let p = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        if self.duration > 0.0 {
            p.min(self.duration)
        } else {
            p
        }
    }
}
impl PartialEq for Track {
    fn eq(&self, o: &Self) -> bool {
        let same_cover = match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        same_cover
            && (&self.app, &self.title, &self.artist, self.playing, self.duration, self.can_next, self.can_prev, self.can_seek, self.sources)
                == (&o.app, &o.title, &o.artist, o.playing, o.duration, o.can_next, o.can_prev, o.can_seek, o.sources)
            && (self.now() - o.now()).abs() < 1.5
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Sessions came or went; look again.
    Sessions,
    /// Something about the current one changed.
    Changed,
    /// Title or cover changed.
    Song,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    /// Follow the next app that has something to play.
    Other,
    /// Pin a preferred player (`Some(app)`) or unpin (`None`).
    Pin(Option<String>),
    /// Select a specific player session by app ID.
    Select(String),
    /// Set the active player's audio session volume (`0.0..=1.0`).
    SessionVolume(f32),
    /// Adjust the active player's audio session volume by delta (`-1.0..=1.0`).
    DeltaVolume(f32),
    Players,
    Preview(u64, Button),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Pause,
    Next,
}

/// Window previews need only the transport state, even for players that are not current.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub key: u64,
    pub app: String,
    pub playing: bool,
    pub can_play_pause: bool,
    pub can_prev: bool,
    pub can_next: bool,
}

enum Internal {
    User(Cmd),
    ManagerReady(Manager),
    SongReady { gen: u64, title: String, artist: String, cover: Option<Pixels> },
}

static MEDIA_ACTOR: Mutex<Option<Actor<Internal>>> = Mutex::new(None);
static PINNED_PLAYER: Mutex<Option<String>> = Mutex::new(None);
static ACTIVE_PLAYERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Currently pinned preferred player app ID, if any.
pub fn pinned() -> Option<String> {
    PINNED_PLAYER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Currently active SMTC player app IDs.
pub fn players() -> Vec<String> {
    ACTIVE_PLAYERS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn app_matches(candidate: &str, target: &str) -> bool {
    if candidate.eq_ignore_ascii_case(target) {
        return true;
    }
    fn stem(s: &str) -> &str {
        let s = s.rsplit(['\\', '/']).next().unwrap_or(s);
        let s = s.split('!').next().unwrap_or(s);
        s.strip_suffix(".exe").or_else(|| s.strip_suffix(".EXE")).unwrap_or(s)
    }
    let a = stem(candidate);
    let b = stem(target);
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Choose which session index to follow: pinned player first (if active), then user-picked,
/// then OS current session, then first available session.
pub fn pick_session_index(apps: &[String], pinned: Option<&str>, picked: Option<&str>, current: Option<&str>) -> Option<usize> {
    if let Some(pin) = pinned.filter(|p| !p.is_empty()) {
        if let Some(i) = apps.iter().position(|a| app_matches(a, pin)) {
            return Some(i);
        }
    }
    if let Some(pick) = picked.filter(|p| !p.is_empty()) {
        if let Some(i) = apps.iter().position(|a| app_matches(a, pick)) {
            return Some(i);
        }
    }
    if let Some(cur) = current.filter(|c| !c.is_empty()) {
        if let Some(i) = apps.iter().position(|a| app_matches(a, cur)) {
            return Some(i);
        }
    }
    (!apps.is_empty()).then_some(0)
}

fn adjust_session_volume(app: &str, set: Option<f32>, delta: Option<f32>) {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    if app.is_empty() {
        return;
    }
    unsafe {
        let Ok(e): Result<IMMDeviceEnumerator> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return };
        let Ok(d) = e.GetDefaultAudioEndpoint(eRender, eMultimedia) else { return };
        let Ok(m): Result<IAudioSessionManager2> = d.Activate(CLSCTX_ALL, None) else { return };
        let Ok(list) = m.GetSessionEnumerator() else { return };
        let count = list.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = list.GetSession(i) else { continue };
            let Ok(c2): Result<IAudioSessionControl2> = ctrl.cast() else { continue };
            if c2.GetState().ok() == Some(AudioSessionStateExpired) {
                continue;
            }
            let pid = c2.GetProcessId().unwrap_or(0);
            let exe = if pid != 0 { crate::util::process_path(pid).unwrap_or_default() } else { String::new() };
            if exe.is_empty() || !app_matches(&exe, app) {
                continue;
            }
            let Ok(vol): Result<ISimpleAudioVolume> = c2.cast() else { continue };
            let next = if let Some(v) = set {
                v.clamp(0.0, 1.0)
            } else if let Some(d_vol) = delta {
                (vol.GetMasterVolume().unwrap_or(1.0) + d_vol).clamp(0.0, 1.0)
            } else {
                continue;
            };
            let _ = vol.SetMasterVolume(next, std::ptr::null());
            if next > 0.001 {
                let _ = vol.SetMute(false, std::ptr::null());
            }
        }
    }
}

struct Transport {
    key: u64,
    app: String,
    session: Session,
    token: i64,
}
impl Transport {
    fn new(key: u64, session: Session, tx: &InboxSender<Internal>) -> Result<Self> {
        let app = session.SourceAppUserModelId()?.to_string();
        let tx = tx.clone();
        let token = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Some(Internal::User(Cmd::Players)));
            Ok(())
        }))?;
        Ok(Self { key, app, session, token })
    }

    fn state(&self) -> Result<Player> {
        let info = self.session.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        Ok(Player {
            key: self.key,
            app: self.app.clone(),
            playing,
            can_play_pause: c.IsPlayPauseToggleEnabled()? || if playing { c.IsPauseEnabled()? } else { c.IsPlayEnabled()? },
            can_prev: c.IsPreviousEnabled()?,
            can_next: c.IsNextEnabled()?,
        })
    }

    fn press(&self, button: Button) -> Result<()> {
        let s = &self.session;
        let info = s.GetPlaybackInfo()?;
        let c = info.Controls()?;
        let playing = info.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
        match button {
            Button::Previous if c.IsPreviousEnabled()? => {
                s.TrySkipPreviousAsync()?;
            }
            Button::Next if c.IsNextEnabled()? => {
                s.TrySkipNextAsync()?;
            }
            Button::Pause if playing && c.IsPauseEnabled()? => {
                s.TryPauseAsync()?;
            }
            Button::Play if !playing && c.IsPlayEnabled()? => {
                s.TryPlayAsync()?;
            }
            Button::Play | Button::Pause if playing == (button == Button::Pause) && c.IsPlayPauseToggleEnabled()? => {
                s.TryTogglePlayPauseAsync()?;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.token);
    }
}

const TICKS: f64 = 1e7;

fn cover(r: &IRandomAccessStreamReference) -> Option<Pixels> {
    let s = r.OpenReadAsync().ok()?.join().ok()?;
    let n = s.Size().ok()?;
    if n == 0 || n > 20_000_000 {
        return None;
    }
    let rd = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    rd.LoadAsync(n as u32).ok()?.join().ok()?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b).ok()?;
    image::decode(&b, 400).ok()
}

fn fetch_song_async(session: Session, gen: u64, tx: &InboxSender<Internal>) {
    let tx = tx.clone();
    // Run WinRT `.join()` + thumbnail decoding off the media actor thread so transport commands and `stop()` never stall.
    crate::util::thread("media-song", move || {
        let Ok(p) = session.TryGetMediaPropertiesAsync().and_then(|a| a.join()) else { return };
        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
        let artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
        let cov = p.Thumbnail().ok().and_then(|t| cover(&t));
        let _ = tx.send(Some(Internal::SongReady { gen, title, artist, cover: cov }));
    });
}

struct Watch {
    session: Session,
    tokens: [i64; 3],
}
impl Watch {
    fn new(session: Session, tx: &InboxSender<Internal>) -> Result<Watch> {
        let send = |c: Cmd| {
            let tx = tx.clone();
            move || {
                let _ = tx.send(Some(Internal::User(c.clone())));
                Ok(())
            }
        };
        let (a, b, c) = (send(Cmd::Song), send(Cmd::Changed), send(Cmd::Changed));
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| a()))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| b()))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| c()))?,
        ];
        Ok(Watch { session, tokens })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn read(s: &Session, song: &(String, String, Option<Arc<Pixels>>), sources: usize) -> Result<Track> {
    let i = s.GetPlaybackInfo()?;
    let c = i.Controls()?;
    let t = s.GetTimelineProperties()?;
    let playing = i.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let end = t.EndTime()?.Duration as f64 / TICKS - t.StartTime()?.Duration as f64 / TICKS;
    // The position is as old as its timestamp says.
    let stamp = t.LastUpdatedTime()?.UniversalTime as f64 / TICKS - 11_644_473_600.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let age = if playing && stamp > 1e9 { (now - stamp).clamp(0.0, 6.0 * 3600.0) } else { 0.0 };
    Ok(Track {
        app: s.SourceAppUserModelId()?.to_string(),
        title: song.0.clone(),
        artist: song.1.clone(),
        cover: song.2.clone(),
        playing,
        position: (t.Position()?.Duration as f64 / TICKS + age).max(0.0),
        duration: end.max(0.0),
        at: Instant::now(),
        can_next: c.IsNextEnabled()?,
        can_prev: c.IsPreviousEnabled()?,
        can_seek: c.IsPlaybackPositionEnabled()? && end > 0.0,
        sources,
    })
}

pub fn start(post: Post<Option<Track>>, post_players: Post<Vec<Player>>) -> Sender<Cmd> {
    stop();
    let Ok((actor, user_tx)) = Actor::<Internal>::spawn_mapped("media", Internal::User, move |own, inbox, stop_evt| {
        let tx_m = own.clone();
        crate::util::thread("media-init", move || {
            if let Ok(m) = Manager::RequestAsync().and_then(|a| a.join()) {
                let _ = tx_m.send(Some(Internal::ManagerReady(m)));
            }
        });

        let mut manager: Option<Manager> = None;
        let mut cur_token = None;
        let mut ses_token = None;
        let mut watch: Option<Watch> = None;
        let mut picked: Option<String> = None;
        let mut pinned_player: Option<String> = pinned();
        let mut song: (String, String, Option<Arc<Pixels>>) = (String::new(), String::new(), None);
        let mut song_gen = 0u64;
        let mut last: Option<Track> = None;
        let mut transports: Vec<Transport> = Vec::new();
        let mut players: Vec<Player> = Vec::new();
        let mut sequence = 0u64;
        let mut all: Vec<Session> = vec![];

        while !stop_evt.wait(0) {
            let mut msg = match inbox.recv(&stop_evt, INFINITE) {
                InboxItem::Item(c) => c,
                InboxItem::Closed | InboxItem::Stopped | InboxItem::Timeout => break,
            };
            // Coalesce bursty `Changed` notifications without dropping other commands.
            let mut stop_now = false;
            while matches!(msg, Internal::User(Cmd::Changed)) {
                match inbox.try_recv() {
                    Some(Some(c)) => msg = c,
                    Some(None) => {
                        stop_now = true;
                        break;
                    }
                    None => break,
                }
            }
            if stop_now || stop_evt.wait(0) {
                break;
            }

            let mut cmd = match msg {
                Internal::ManagerReady(m) => {
                    let send1 = own.clone();
                    cur_token = m
                        .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                            let _ = send1.send(Some(Internal::User(Cmd::Sessions)));
                            Ok(())
                        }))
                        .ok();
                    let send2 = own.clone();
                    ses_token = m
                        .SessionsChanged(&TypedEventHandler::new(move |_, _| {
                            let _ = send2.send(Some(Internal::User(Cmd::Sessions)));
                            Ok(())
                        }))
                        .ok();
                    manager = Some(m);
                    Cmd::Sessions
                }
                Internal::SongReady { gen, title, artist, cover: new } => {
                    if gen == song_gen {
                        let keep = song.0 == title && song.1 == artist && song.2.as_deref() == new.as_ref();
                        if !keep {
                            song = (title, artist, new.map(Arc::new));
                        }
                    }
                    Cmd::Changed
                }
                Internal::User(c) => c,
            };

            let Some(m) = manager.as_ref() else { continue };

            if matches!(cmd, Cmd::Sessions) {
                all = m.GetSessions().map(|v| v.into_iter().collect()).unwrap_or_default();
                // A stale preview click must never control a replacement session.
                transports = all
                    .iter()
                    .filter_map(|s| {
                        sequence += 1;
                        Transport::new(sequence, s.clone(), &own).ok()
                    })
                    .collect();
            }
            if let Cmd::Preview(key, button) = cmd {
                if let Some(p) = transports.iter().find(|p| p.key == key) {
                    let _ = p.press(button);
                }
            }
            if matches!(cmd, Cmd::Sessions | Cmd::Players) {
                let next: Vec<_> = transports.iter().filter_map(|p| p.state().ok()).collect();
                *ACTIVE_PLAYERS.lock().unwrap_or_else(|e| e.into_inner()) = next.iter().map(|p| p.app.clone()).collect();
                if players != next {
                    players = next;
                    post_players(players.clone());
                }
            }
            let name = |s: &Session| s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
            match &cmd {
                Cmd::Other if all.len() > 1 => {
                    let at = watch.as_ref().and_then(|w| all.iter().position(|s| name(s) == name(&w.session))).unwrap_or(0);
                    picked = Some(name(&all[(at + 1) % all.len()]));
                }
                Cmd::Pin(p) => {
                    pinned_player = p.clone().filter(|s| !s.trim().is_empty());
                    *PINNED_PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = pinned_player.clone();
                    if let Some(p) = &pinned_player {
                        picked = Some(p.clone());
                    }
                }
                Cmd::Select(app) => {
                    picked = Some(app.clone());
                }
                _ => {}
            }
            let select_changed = matches!(cmd, Cmd::Sessions | Cmd::Other | Cmd::Pin(_) | Cmd::Select(_));
            if select_changed || watch.is_none() {
                let apps: Vec<String> = all.iter().map(name).collect();
                let cur_name = m.GetCurrentSession().ok().map(|s| name(&s));
                let chosen = pick_session_index(&apps, pinned_player.as_deref(), picked.as_deref(), cur_name.as_deref()).and_then(|i| all.get(i).cloned());
                let same = matches!((&watch, &chosen), (Some(w), Some(c)) if w.session == *c);
                if !same {
                    watch = chosen.and_then(|c| Watch::new(c, &own).ok());
                    song = Default::default();
                    song_gen = song_gen.wrapping_add(1);
                    cmd = Cmd::Song;
                }
            }
            if let Some(w) = &watch {
                let s = &w.session;
                let _ = match cmd {
                    Cmd::Toggle => s.TryTogglePlayPauseAsync().map(|_| ()),
                    Cmd::Next => s.TrySkipNextAsync().map(|_| ()),
                    Cmd::Prev => s.TrySkipPreviousAsync().map(|_| ()),
                    Cmd::Seek(t) => s.TryChangePlaybackPositionAsync((t * TICKS) as i64).map(|_| ()),
                    Cmd::SessionVolume(v) => {
                        adjust_session_volume(&name(s), Some(v), None);
                        Ok(())
                    }
                    Cmd::DeltaVolume(d) => {
                        adjust_session_volume(&name(s), None, Some(d));
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if cmd == Cmd::Song {
                    song_gen = song_gen.wrapping_add(1);
                    fetch_song_async(s.clone(), song_gen, &own);
                }
            } else {
                song = Default::default();
            }
            let now = watch.as_ref().and_then(|w| read(&w.session, &song, all.len()).ok()).filter(|t| !t.title.is_empty());
            if now != last {
                last = now.clone();
                post(now);
            }
        }
        transports.clear();
        drop(watch);
        if let Some(m) = manager {
            if let Some(t) = cur_token {
                let _ = m.RemoveCurrentSessionChanged(t);
            }
            if let Some(t) = ses_token {
                let _ = m.RemoveSessionsChanged(t);
            }
        }
    }) else {
        return std::sync::mpsc::channel().0;
    };

    *MEDIA_ACTOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(actor);
    user_tx
}

/// Stop the media session actor and join its thread deterministically.
pub fn stop() {
    if let Some(mut a) = MEDIA_ACTOR.lock().unwrap_or_else(|e| e.into_inner()).take() {
        a.stop();
    }
    ACTIVE_PLAYERS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_player_stays_prioritized_over_transient_browser_tabs() {
        let apps = vec!["msedge.exe".into(), "Spotify.exe".into(), "chrome.exe".into()];
        // Even if Edge is OS current and user previously picked chrome, pinned Spotify wins.
        assert_eq!(pick_session_index(&apps, Some("Spotify.exe"), Some("chrome.exe"), Some("msedge.exe")), Some(1));
        assert_eq!(pick_session_index(&apps, Some("spotify"), Some("chrome.exe"), Some("msedge.exe")), Some(1));
        // When pinned player closes, falls back to picked, then OS current.
        let without_spotify = vec!["msedge.exe".into(), "chrome.exe".into()];
        assert_eq!(pick_session_index(&without_spotify, Some("Spotify.exe"), Some("chrome.exe"), Some("msedge.exe")), Some(1));
        assert_eq!(pick_session_index(&without_spotify, None, None, Some("msedge.exe")), Some(0));
        assert_eq!(pick_session_index(&[], Some("Spotify.exe"), None, None), None);
    }
}

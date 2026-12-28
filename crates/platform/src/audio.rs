//! Volume, outputs, per-app volume, and the live levels behind the music animation.
#![allow(non_snake_case)] // for `IPolicyConfig`, whose names are not ours
use crate::util::{process_path, take, Actor, Event, InboxItem, InboxSender, WatchGuard};
use crate::Post;
use std::f32::consts::TAU;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::*;
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::{PROPERTYKEY, S_OK, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};
use windows::Win32::System::WinRT::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub headphones: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Session {
    /// Program path, or empty for system sounds.
    pub exe: String,
    pub pid: u32,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
    pub output_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sound {
    pub volume: f32,
    pub muted: bool,
    pub mic_muted: bool,
    pub has_mic: bool,
    /// Id of the output in use; empty when there is none.
    pub device: String,
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    Volume(f32),
    /// Change by hundredths.
    Step(i32),
    ToggleMute,
    ToggleMicMute,
    SetMicMute(bool),
    Device(String),
    RouteApp {
        pid: u32,
        device_id: String,
    },
    Session(String, f32),
    SessionMute(String, bool),
    /// Keep the per-app list fresh; only while someone is looking at it.
    Watch(bool),
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[interface("ab3d4648-e242-459f-b02f-541c70306324")]
unsafe trait IAudioPolicyConfigWin11: IUnknown {
    fn i0(&self) -> HRESULT;
    fn i1(&self) -> HRESULT;
    fn i2(&self) -> HRESULT;
    fn r0(&self) -> HRESULT;
    fn r1(&self) -> HRESULT;
    fn r2(&self) -> HRESULT;
    fn r3(&self) -> HRESULT;
    fn r4(&self) -> HRESULT;
    fn r5(&self) -> HRESULT;
    fn r6(&self) -> HRESULT;
    fn r7(&self) -> HRESULT;
    fn r8(&self) -> HRESULT;
    fn r9(&self) -> HRESULT;
    fn r10(&self) -> HRESULT;
    fn r11(&self) -> HRESULT;
    fn r12(&self) -> HRESULT;
    fn r13(&self) -> HRESULT;
    fn r14(&self) -> HRESULT;
    fn r15(&self) -> HRESULT;
    fn r16(&self) -> HRESULT;
    fn r17(&self) -> HRESULT;
    fn r18(&self) -> HRESULT;
    fn SetPersistedDefaultAudioEndpoint(&self, pid: u32, flow: EDataFlow, role: ERole, device_id: *mut c_void) -> HRESULT;
    fn GetPersistedDefaultAudioEndpoint(&self, pid: u32, flow: EDataFlow, role: ERole, device_id: *mut *mut c_void) -> HRESULT;
}

#[interface("2a59116d-6c4f-45e0-a74f-707e3fef9258")]
unsafe trait IAudioPolicyConfigWin10: IUnknown {
    fn i0(&self) -> HRESULT;
    fn i1(&self) -> HRESULT;
    fn i2(&self) -> HRESULT;
    fn r0(&self) -> HRESULT;
    fn r1(&self) -> HRESULT;
    fn r2(&self) -> HRESULT;
    fn r3(&self) -> HRESULT;
    fn r4(&self) -> HRESULT;
    fn r5(&self) -> HRESULT;
    fn r6(&self) -> HRESULT;
    fn r7(&self) -> HRESULT;
    fn r8(&self) -> HRESULT;
    fn r9(&self) -> HRESULT;
    fn r10(&self) -> HRESULT;
    fn r11(&self) -> HRESULT;
    fn r12(&self) -> HRESULT;
    fn r13(&self) -> HRESULT;
    fn r14(&self) -> HRESULT;
    fn r15(&self) -> HRESULT;
    fn r16(&self) -> HRESULT;
    fn r17(&self) -> HRESULT;
    fn r18(&self) -> HRESULT;
    fn SetPersistedDefaultAudioEndpoint(&self, pid: u32, flow: EDataFlow, role: ERole, device_id: *mut c_void) -> HRESULT;
    fn GetPersistedDefaultAudioEndpoint(&self, pid: u32, flow: EDataFlow, role: ERole, device_id: *mut *mut c_void) -> HRESULT;
}

enum PolicyConfig {
    Win11(IAudioPolicyConfigWin11),
    Win10(IAudioPolicyConfigWin10),
}

fn open_policy_config() -> Option<PolicyConfig> {
    let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
    unsafe {
        if let Ok(p) = RoGetActivationFactory::<IAudioPolicyConfigWin11>(&class) {
            return Some(PolicyConfig::Win11(p));
        }
        if let Ok(p) = RoGetActivationFactory::<IAudioPolicyConfigWin10>(&class) {
            return Some(PolicyConfig::Win10(p));
        }
    }
    None
}

fn with_raw_hstring(s: &str, f: impl FnOnce(*mut c_void) -> HRESULT) -> HRESULT {
    if s.is_empty() {
        return f(std::ptr::null_mut());
    }
    let h = HSTRING::from(s);
    unsafe {
        let ptr: *mut c_void = std::mem::transmute_copy(&h);
        let hr = f(ptr);
        drop(h);
        hr
    }
}

/// Set the persisted default audio output endpoint for a given process ID.
/// Passing an empty `device_id` resets the app back to the system default device.
pub fn route_app_output(pid: u32, device_id: &str) -> std::result::Result<(), String> {
    if pid == 0 {
        return Err("cannot route system sounds (pid 0)".into());
    }
    let Some(cfg) = open_policy_config() else {
        return Err("Windows.Media.Internal.AudioPolicyConfig unavailable on this build".into());
    };
    let mut last_hr = S_OK;
    for role in [eConsole, eMultimedia, eCommunications] {
        let hr = with_raw_hstring(device_id, |hstr| unsafe {
            match &cfg {
                PolicyConfig::Win11(p) => p.SetPersistedDefaultAudioEndpoint(pid, eRender, role, hstr),
                PolicyConfig::Win10(p) => p.SetPersistedDefaultAudioEndpoint(pid, eRender, role, hstr),
            }
        });
        if hr.is_err() {
            last_hr = hr;
        }
    }
    if last_hr.is_ok() {
        Ok(())
    } else {
        Err(Error::from(last_hr).message())
    }
}

/// Read the persisted default audio output endpoint for a given process ID, if overridden.
pub fn app_output_id(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let cfg = open_policy_config()?;
    unsafe {
        let mut raw: *mut c_void = std::ptr::null_mut();
        let hr = match &cfg {
            PolicyConfig::Win11(p) => p.GetPersistedDefaultAudioEndpoint(pid, eRender, eMultimedia, &mut raw),
            PolicyConfig::Win10(p) => p.GetPersistedDefaultAudioEndpoint(pid, eRender, eMultimedia, &mut raw),
        };
        if hr.is_err() || raw.is_null() {
            return None;
        }
        let h: HSTRING = std::mem::transmute(raw);
        let s = h.to_string();
        (!s.is_empty()).then_some(s)
    }
}

#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient)]
struct Listener(InboxSender<Cmd>);
impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let _ = self.0.send(Some(Cmd::Refresh));
        Ok(())
    }
}
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.0.send(Some(Cmd::Refresh));
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        let _ = self.0.send(Some(Cmd::Refresh));
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn devices(e: &IMMDeviceEnumerator) -> Result<Vec<Device>> {
    unsafe {
        let c = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut out = vec![];
        for i in 0..c.GetCount()? {
            let d = c.Item(i)?;
            let p = d.OpenPropertyStore(STGM_READ)?;
            let key = PROPERTYKEY { fmtid: DEVPKEY_Device_FriendlyName.fmtid, pid: DEVPKEY_Device_FriendlyName.pid };
            let form = p.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|v| u32::try_from(&v).ok()).unwrap_or(1);
            out.push(Device { id: take(d.GetId()?), name: p.GetValue(&key)?.to_string(), headphones: matches!(form as i32, 3 | 5) });
        }
        Ok(out)
    }
}

type Control = (IAudioSessionControl2, ISimpleAudioVolume, String, u32);
fn controls(d: &IMMDevice) -> Result<Vec<Control>> {
    unsafe {
        let m: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
        let l = m.GetSessionEnumerator()?;
        let mut out = vec![];
        for i in 0..l.GetCount()? {
            let c: IAudioSessionControl2 = l.GetSession(i)?.cast()?;
            if c.GetState()? == AudioSessionStateExpired {
                continue;
            }
            let pid = if c.IsSystemSoundsSession().0 == 0 { 0 } else { c.GetProcessId().unwrap_or(0) };
            let exe = if pid == 0 { String::new() } else { process_path(pid).unwrap_or_default() };
            if exe.is_empty() && c.IsSystemSoundsSession().0 != 0 {
                continue;
            }
            let v = c.cast()?;
            out.push((c, v, exe, pid));
        }
        Ok(out)
    }
}
fn sessions(d: &IMMDevice) -> Vec<Session> {
    let mut out: Vec<Session> = vec![];
    for (c, v, exe, pid) in controls(d).unwrap_or_default() {
        unsafe {
            let output_id = app_output_id(pid);
            let s = Session {
                exe,
                pid,
                volume: v.GetMasterVolume().unwrap_or(1.0),
                muted: v.GetMute().is_ok_and(|m| m.as_bool()),
                playing: c.GetState().is_ok_and(|s| s == AudioSessionStateActive),
                output_id,
            };
            match out.iter_mut().find(|o| o.exe == s.exe) {
                Some(o) => {
                    o.playing |= s.playing;
                    if o.pid == 0 && s.pid != 0 {
                        o.pid = s.pid;
                        o.output_id = s.output_id;
                    }
                }
                None => out.push(s),
            }
        }
    }
    out.sort_by_key(|s| (s.exe.is_empty(), !s.playing, s.exe.to_lowercase()));
    out
}

static SOUND_ACTOR: Mutex<Option<Actor<Cmd>>> = Mutex::new(None);
static LISTEN_GUARD: Mutex<Option<WatchGuard>> = Mutex::new(None);

/// Runs until the sender is dropped or `audio::stop()` is called.
pub fn start(post: Post<Sound>) -> Sender<Cmd> {
    if let Some(mut old) = SOUND_ACTOR.lock().unwrap_or_else(|e| e.into_inner()).take() {
        old.stop();
    }
    let actor = Actor::spawn("sound", move |own, inbox, stop_evt| unsafe {
        let Ok(e) = enumerator() else { return };
        let on_volume: IAudioEndpointVolumeCallback = Listener(own.clone()).into();
        let on_device: IMMNotificationClient = Listener(own).into();
        let _ = e.RegisterEndpointNotificationCallback(&on_device);
        let mut open: Option<(IMMDevice, IAudioEndpointVolume, String)> = None;
        let mut open_mic: Option<(IMMDevice, IAudioEndpointVolume, String)> = None;
        let mut last = Sound::default();
        let mut watch = false;
        let mut next = Cmd::Refresh;
        // Taken from the queue, but not yet its turn.
        let mut kept = None;
        while !stop_evt.wait(0) {
            let current = e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok();
            let id = current.as_ref().and_then(|d| d.GetId().ok()).map(take).unwrap_or_default();
            if open.as_ref().map_or("", |o| o.2.as_str()) != id {
                if let Some(o) = open.take() {
                    let _ = o.1.UnregisterControlChangeNotify(&on_volume);
                }
                if let Some(d) = current {
                    if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let _ = v.RegisterControlChangeNotify(&on_volume);
                        open = Some((d, v, id.clone()));
                    }
                }
            }
            let current_mic = e.GetDefaultAudioEndpoint(eCapture, eCommunications).or_else(|_| e.GetDefaultAudioEndpoint(eCapture, eConsole)).ok();
            let mic_id = current_mic.as_ref().and_then(|d| d.GetId().ok()).map(take).unwrap_or_default();
            if open_mic.as_ref().map_or("", |o| o.2.as_str()) != mic_id {
                if let Some(o) = open_mic.take() {
                    let _ = o.1.UnregisterControlChangeNotify(&on_volume);
                }
                if let Some(d) = current_mic {
                    if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let _ = v.RegisterControlChangeNotify(&on_volume);
                        open_mic = Some((d, v, mic_id.clone()));
                    }
                }
            }
            if let Some((d, v, _)) = &open {
                match &next {
                    Cmd::Volume(x) => {
                        let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        let _ = v.SetMute(*x <= 0.001, std::ptr::null());
                    }
                    Cmd::Step(n) => {
                        let now = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                        let x = ((now * 100.0).round() + *n as f32) / 100.0;
                        let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        let _ = v.SetMute(x <= 0.001, std::ptr::null());
                    }
                    Cmd::ToggleMute => {
                        let m = v.GetMute().is_ok_and(|m| m.as_bool());
                        let _ = v.SetMute(!m, std::ptr::null());
                    }
                    Cmd::Session(exe, x) => {
                        for (_, s, _, _) in controls(d).unwrap_or_default().iter().filter(|c| c.2 == *exe) {
                            let _ = s.SetMasterVolume(x.clamp(0.0, 1.0), std::ptr::null());
                            let _ = s.SetMute(false, std::ptr::null());
                        }
                    }
                    Cmd::SessionMute(exe, m) => {
                        for (_, s, _, _) in controls(d).unwrap_or_default().iter().filter(|c| c.2 == *exe) {
                            let _ = s.SetMute(*m, std::ptr::null());
                        }
                    }
                    _ => {}
                }
            }
            if let Some((_, mv, _)) = &open_mic {
                match &next {
                    Cmd::ToggleMicMute => {
                        let m = mv.GetMute().is_ok_and(|m| m.as_bool());
                        let _ = mv.SetMute(!m, std::ptr::null());
                    }
                    Cmd::SetMicMute(m) => {
                        let _ = mv.SetMute(*m, std::ptr::null());
                    }
                    _ => {}
                }
            }
            match &next {
                Cmd::Device(id) => {
                    if let Ok(p) = CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL) {
                        let id = HSTRING::from(id);
                        for role in [eConsole, eMultimedia, eCommunications] {
                            let _ = p.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role).ok();
                        }
                    }
                }
                Cmd::RouteApp { pid, device_id } => {
                    let _ = route_app_output(*pid, device_id);
                }
                Cmd::Watch(w) => watch = *w,
                _ => {}
            }
            let mut now = Sound { device: id, devices: devices(&e).unwrap_or_default(), ..Default::default() };
            if let Some((_, mv, _)) = &open_mic {
                now.has_mic = true;
                now.mic_muted = mv.GetMute().is_ok_and(|m| m.as_bool());
            }
            if let Some((d, v, _)) = &open {
                now.volume = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                now.muted = v.GetMute().is_ok_and(|m| m.as_bool());
                if watch {
                    now.sessions = sessions(d);
                }
            }
            if now != last {
                last = now.clone();
                post(now);
            }
            next = match kept.take() {
                Some(c) => c,
                None => match inbox.recv(&stop_evt, if watch { 900 } else { INFINITE }) {
                    InboxItem::Item(c) => c,
                    InboxItem::Closed | InboxItem::Stopped => break,
                    InboxItem::Timeout => Cmd::Refresh,
                },
            };
            // A dragged slider sends many values; only the latest matters.
            let mut stop_now = false;
            while let Some(item) = inbox.try_recv() {
                let Some(c) = item else {
                    stop_now = true;
                    break;
                };
                match (&next, &c) {
                    (_, Cmd::Refresh) => {}
                    (Cmd::Refresh, _) | (Cmd::Volume(_), Cmd::Volume(_)) => next = c,
                    (Cmd::Session(a, _), Cmd::Session(b, _)) if a == b => next = c,
                    (Cmd::Step(a), Cmd::Step(b)) => next = Cmd::Step(a + b),
                    _ => {
                        kept = Some(c);
                        break;
                    }
                }
            }
            if stop_now {
                break;
            }
        }
        if let Some(o) = open.take() {
            let _ = o.1.UnregisterControlChangeNotify(&on_volume);
        }
        if let Some(o) = open_mic.take() {
            let _ = o.1.UnregisterControlChangeNotify(&on_volume);
        }
        let _ = e.UnregisterEndpointNotificationCallback(&on_device);
    });
    match actor {
        Ok((actor, tx)) => {
            *SOUND_ACTOR.lock().unwrap_or_else(|e| e.into_inner()) = Some(actor);
            tx
        }
        Err(_) => std::sync::mpsc::channel().0,
    }
}

/// Stop the audio control actor and level capture listener, joining their threads deterministically.
pub fn stop() {
    stop_listening();
    if let Some(mut a) = SOUND_ACTOR.lock().unwrap_or_else(|e| e.into_inner()).take() {
        a.stop();
    }
}

pub const BANDS: usize = 5;
static LISTENING: AtomicU32 = AtomicU32::new(0);

/// Listen to what is being played and report how loud each band is, event-driven via WASAPI.
/// Only the loudness leaves this function; the sound itself is thrown away.
pub fn listen(post: Post<[f32; BANDS]>) {
    stop_listening();
    let me = LISTENING.fetch_add(1, Relaxed) + 1;
    let Ok(stop_evt) = Event::new_manual(None) else { return };
    let stop_evt = Arc::new(stop_evt);
    let stop_w = stop_evt.clone();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_w = stopped.clone();
    let Ok(handle) = std::thread::Builder::new().name("levels".into()).stack_size(512 * 1024).spawn(move || {
        let _com = crate::util::CoInitGuard::mta();
        let mut flat = true;
        let mut scratch = FftScratch::new();
        while !stopped_w.load(Relaxed) && LISTENING.load(Relaxed) == me {
            // The output may change or vanish; start over with whatever is there.
            let _ = capture(me, &stop_w, &stopped_w, &post, &mut flat, &mut scratch);
            if stopped_w.load(Relaxed) || LISTENING.load(Relaxed) != me {
                break;
            }
            if !flat {
                post([0.0; BANDS]);
                flat = true;
            }
            if stop_w.wait(500) {
                break;
            }
        }
    }) else {
        return;
    };
    *LISTEN_GUARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(WatchGuard::new(handle, move || {
        stopped.store(true, Relaxed);
        let _ = stop_evt.set();
    }));
}
pub fn stop_listening() {
    LISTENING.fetch_add(1, Relaxed);
    if let Some(g) = LISTEN_GUARD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        g.stop();
    }
}

const N: usize = 1024;
fn capture(me: u32, stop_evt: &Event, stopped: &AtomicBool, post: &Post<[f32; BANDS]>, flat: &mut bool, scratch: &mut FftScratch) -> Result<()> {
    unsafe {
        let d = enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        let f = c.GetMixFormat()?;
        let (channels, rate, bits) = ((*f).nChannels as usize, (*f).nSamplesPerSec as f32, (*f).wBitsPerSample);
        let r = c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, f, None);
        CoTaskMemFree(Some(f as _));
        r?;
        // The shared mix is always 32-bit float.
        if bits != 32 || channels == 0 {
            return Ok(());
        }
        let audio_evt = Event::new_auto(None)?;
        c.SetEventHandle(audio_evt.handle())?;
        let cap: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        let mut ring = [0f32; N];
        let mut at = 0;
        let mut out = [0f32; BANDS];
        let mut quiet = 0;
        let handles = [stop_evt.handle(), audio_evt.handle()];
        while !stopped.load(Relaxed) && LISTENING.load(Relaxed) == me {
            let wait_ms = if *flat { INFINITE } else { 33 };
            let r = WaitForMultipleObjects(&handles, false, wait_ms);
            if r == WAIT_OBJECT_0 || stopped.load(Relaxed) || LISTENING.load(Relaxed) != me {
                break;
            }
            let mut any = false;
            while cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null();
                for i in 0..n as usize {
                    let s = if silent { 0.0 } else { (0..channels).map(|k| *(p as *const f32).add(i * channels + k)).sum::<f32>() / channels as f32 };
                    ring[at] = s;
                    at = (at + 1) % N;
                }
                any |= n > 0 && !silent;
                cap.ReleaseBuffer(n)?;
            }
            let now = if any { bands_with(&ring, at, rate, scratch) } else { [0.0; BANDS] };
            if let Some(levels) = smooth_levels(&mut out, now, &mut quiet) {
                if !stopped.load(Relaxed) && LISTENING.load(Relaxed) == me {
                    *flat = levels == [0.0; BANDS];
                    post(levels);
                }
            }
        }
        c.Stop()
    }
}

fn smooth_levels(out: &mut [f32; BANDS], now: [f32; BANDS], quiet: &mut u32) -> Option<[f32; BANDS]> {
    for (o, n) in out.iter_mut().zip(now) {
        // Up at once, down gently.
        *o = if n > *o { *o + (n - *o) * 0.65 } else { *o * 0.80 + n * 0.20 };
    }
    if out.iter().all(|v| *v < 0.01) {
        *out = [0.0; BANDS];
        *quiet = quiet.saturating_add(1);
    } else {
        *quiet = 0;
    }
    (*quiet <= 1).then_some(*out)
}

struct FftTables {
    hann: [f32; N],
    bitrev: [u16; N],
    /// Flattened twiddle `(cos, sin)` pairs per stage (`len = 2, 4, ..., N`), indexed by `(len - 2) + k_off`.
    twiddles: [(f32, f32); N - 1],
}

fn fft_tables() -> &'static FftTables {
    static TABLES: OnceLock<FftTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let hann = std::array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos());
        let mut bitrev = [0u16; N];
        let mut j = 0usize;
        for (i, slot) in bitrev.iter_mut().enumerate() {
            *slot = j as u16;
            let mut bit = N >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            let _ = i;
        }
        let mut twiddles = [(1.0f32, 0.0f32); N - 1];
        let mut len = 2usize;
        while len <= N {
            let half = len / 2;
            let base = half - 1;
            for k in 0..half {
                let (sin, cos) = (-TAU * k as f32 / len as f32).sin_cos();
                twiddles[base + k] = (cos, sin);
            }
            len <<= 1;
        }
        FftTables { hann, bitrev, twiddles }
    })
}

struct FftScratch {
    re: [f32; N],
    im: [f32; N],
}
impl FftScratch {
    fn new() -> Self {
        Self { re: [0.0; N], im: [0.0; N] }
    }
}

/// Loudness of five bands, 0–1, from the last `N` samples.
#[cfg(test)]
fn bands(ring: &[f32], at: usize, rate: f32) -> [f32; BANDS] {
    let mut scratch = FftScratch::new();
    bands_with(ring, at, rate, &mut scratch)
}

fn bands_with(ring: &[f32], at: usize, rate: f32, scratch: &mut FftScratch) -> [f32; BANDS] {
    let tables = fft_tables();
    for (i, (re_slot, im_slot)) in scratch.re.iter_mut().zip(scratch.im.iter_mut()).enumerate() {
        *re_slot = ring[(at + i) % N] * tables.hann[i];
        *im_slot = 0.0;
    }
    fft(&mut scratch.re, &mut scratch.im, tables);
    const EDGES: [f32; BANDS + 1] = [50.0, 160.0, 400.0, 1000.0, 3000.0, 10000.0];
    std::array::from_fn(|b| {
        let i = |hz: f32| ((hz * N as f32 / rate) as usize).clamp(1, N / 2 - 1);
        let (lo, hi) = (i(EDGES[b]), i(EDGES[b + 1]).max(i(EDGES[b]) + 1));
        let peak = (lo..hi).map(|k| scratch.re[k].hypot(scratch.im[k])).fold(0.0, f32::max) / (N as f32 / 4.0);
        // Music gets quieter towards the treble; lift it so that all bars dance.
        let db = 20.0 * (peak * (1.0 + b as f32 * 0.9)).max(1e-6).log10();
        ((db + 52.0) / 46.0).clamp(0.0, 1.0)
    })
}

fn fft(re: &mut [f32; N], im: &mut [f32; N], tables: &FftTables) {
    for (i, &j) in tables.bitrev.iter().enumerate() {
        let j = j as usize;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= N {
        let half = len / 2;
        let tw = &tables.twiddles[half - 1..half - 1 + half];
        for s in (0..N).step_by(len) {
            for (k_off, &(cr, ci)) in tw.iter().enumerate() {
                let k = s + k_off;
                let m = k + half;
                let (tr, ti) = (re[m] * cr - im[m] * ci, re[m] * ci + im[m] * cr);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                re[k] += tr;
                im[k] += ti;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tone_lights_up_its_band() {
        for (hz, band) in [(90.0, 0), (250.0, 1), (700.0, 2), (2000.0, 3), (6000.0, 4)] {
            let ring: Vec<f32> = (0..N).map(|i| (TAU * hz * i as f32 / 48000.0).sin() * 0.5).collect();
            let b = bands(&ring, 0, 48000.0);
            let top = (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
            assert_eq!(top, band, "{hz} Hz: {b:?}");
        }
        assert_eq!(bands(&vec![0.0; N], 0, 48000.0), [0.0; BANDS]);
    }
    #[test]
    fn silence_settles_to_exact_zero_and_goes_idle() {
        let mut out = [0.8, 0.6, 0.9, 0.4, 0.5];
        let mut quiet = 0;
        let mut sent = vec![];
        for _ in 0..40 {
            if let Some(v) = smooth_levels(&mut out, [0.0; BANDS], &mut quiet) {
                sent.push(v);
            }
        }
        assert_eq!(sent.last().copied(), Some([0.0; BANDS]));
        assert_eq!(smooth_levels(&mut out, [0.0; BANDS], &mut quiet), None);
    }
    #[test]
    fn stop_completes_immediately_while_sender_is_held() {
        let tx = start(Arc::new(|_| {}));
        std::thread::sleep(std::time::Duration::from_millis(80));
        let t = std::time::Instant::now();
        stop();
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        drop(tx);
    }

    #[test]
    fn policy_config_probe_and_pid_zero_guard() {
        let _com = crate::util::CoInitGuard::mta();
        assert!(route_app_output(0, "dummy").is_err());
        // Querying our own PID must never crash or corrupt COM state even if no override exists.
        let _ = app_output_id(std::process::id());
    }
}

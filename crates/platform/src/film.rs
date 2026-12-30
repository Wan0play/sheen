//! Films and sounds: what they are, a few pictures out of them, and a player for a preview. All of it is done by the parts Windows
//! has for it. Some editions come without them, so they are looked up when they are needed and never when Sheen starts.
use crate::image::Pixels;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use windows::core::*;
use windows::Foundation::{Size, TimeSpan};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer, MediaPlayerSurface};
use windows::Storage::StorageFile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
use windows::UI::Composition::Compositor;

/// 100 nanoseconds, the unit of time here.
const SECOND: f64 = 1e7;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub secs: f64,
    /// 0 for a sound.
    pub w: u32,
    pub h: u32,
    pub fps: f32,
}
/// From the beginning of the file, as Explorer shows it in its columns.
pub fn info(path: &str) -> Option<Info> {
    let i: IShellItem2 = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    let n = |k| unsafe { i.GetUInt32(&k) }.unwrap_or(0);
    let secs = unsafe { i.GetUInt64(&PKEY_Media_Duration) }.unwrap_or(0) as f64 / SECOND;
    let out = Info { secs, w: n(PKEY_Video_FrameWidth), h: n(PKEY_Video_FrameHeight), fps: n(PKEY_Video_FrameRate) as f32 / 1000.0 };
    (out.secs > 0.0 || out.w > 0).then_some(out)
}

type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type NewAttributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type NewType = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
type NewManager = unsafe extern "system" fn(*mut u32, *mut Option<IMFDXGIDeviceManager>) -> HRESULT;
type NewReader = unsafe extern "system" fn(PCWSTR, *mut core::ffi::c_void, *mut Option<IMFSourceReader>) -> HRESULT;
/// The functions of Media Foundation that have to be called by name.
struct Mf {
    attributes: NewAttributes,
    media_type: NewType,
    manager: NewManager,
    reader: NewReader,
}
fn mf() -> Option<&'static Mf> {
    static MF: OnceLock<Option<Mf>> = OnceLock::new();
    MF.get_or_init(|| unsafe {
        type Raw = unsafe extern "system" fn() -> isize;
        let load = |dll| LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
        let (plat, rw) = (load(w!("mfplat.dll"))?, load(w!("mfreadwrite.dll"))?);
        let start = std::mem::transmute::<Raw, Start>(GetProcAddress(plat, s!("MFStartup"))?);
        start(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
        Some(Mf {
            attributes: std::mem::transmute::<Raw, NewAttributes>(GetProcAddress(plat, s!("MFCreateAttributes"))?),
            media_type: std::mem::transmute::<Raw, NewType>(GetProcAddress(plat, s!("MFCreateMediaType"))?),
            manager: std::mem::transmute::<Raw, NewManager>(GetProcAddress(plat, s!("MFCreateDXGIDeviceManager"))?),
            reader: std::mem::transmute::<Raw, NewReader>(GetProcAddress(rw, s!("MFCreateSourceReaderFromURL"))?),
        })
    })
    .as_ref()
}
/// The part of the graphics card that decodes films, if it can be had.
unsafe fn decoder(mf: &Mf) -> Option<IMFDXGIDeviceManager> {
    unsafe {
        let mut d: Option<ID3D11Device> = None;
        let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d), None, None).ok()?;
        let d = d?;
        let _ = d.cast::<ID3D11Multithread>().ok()?.SetMultithreadProtected(true);
        let (mut token, mut m) = (0, None);
        (mf.manager)(&mut token, &mut m).ok().ok()?;
        let m = m?;
        m.ResetDevice(&d, token).ok()?;
        Some(m)
    }
}
struct Reader {
    r: IMFSourceReader,
    w: u32,
    h: u32,
    stride: i32,
    /// Quarter turns a player would make.
    turn: u32,
    len: i64,
    fast: bool,
}
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
impl Reader {
    unsafe fn open(mf: &Mf, path: &str, px: u32, fast: bool) -> Option<Reader> {
        unsafe {
            let mut a = None;
            (mf.attributes)(&mut a, 3).ok().ok()?;
            let a = a?;
            a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).ok()?;
            if fast {
                a.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &decoder(mf)?).ok()?;
                a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1).ok()?;
            }
            let mut r = None;
            let url = HSTRING::from(path);
            (mf.reader)(PCWSTR(url.as_ptr()), a.as_raw(), &mut r).ok().ok()?;
            let r = r?;
            r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
            r.SetStreamSelection(VIDEO, true).ok()?;
            let size = r.GetNativeMediaType(VIDEO, 0).ok()?.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
            let (w, h) = small((size >> 32) as u32, size as u32, px)?;
            let mut t = None;
            (mf.media_type)(&mut t).ok().ok()?;
            let t = t?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64).ok()?;
            r.SetCurrentMediaType(VIDEO, None, &t).ok()?;
            let t = r.GetCurrentMediaType(VIDEO).ok()?;
            let size = t.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
            let (w, h) = ((size >> 32) as u32, size as u32);
            let stride = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(w as i32 * 4, |s| s as i32);
            let turn = t.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) / 90 % 4;
            let len = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok().and_then(|v| u64::try_from(&v).ok())? as i64;
            Some(Reader { r, w, h, stride, turn, len, fast })
        }
    }
    /// The picture at a time. It begins at the last one that stands for itself, and goes on from there as long as that is quick.
    unsafe fn at(&self, time: i64) -> Option<Pixels> {
        unsafe {
            self.r.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time)).ok()?;
            let mut last = None;
            for _ in 0..if self.fast { 90 } else { 24 } {
                let (mut flags, mut when, mut s) = (0, 0, None);
                self.r.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut when), Some(&mut s)).ok()?;
                last = s.or(last);
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || last.is_some() && when >= time {
                    break;
                }
            }
            let b = last?.ConvertToContiguousBuffer().ok()?;
            let (mut p, mut n) = (std::ptr::null_mut(), 0);
            b.Lock(&mut p, None, Some(&mut n)).ok()?;
            let out = upright(std::slice::from_raw_parts(p, n as usize), self.w, self.h, self.stride);
            let _ = b.Unlock();
            Some(turned(out?, self.turn))
        }
    }
}
/// How large to make pictures of a film so that the longer side is `px`. Sizes are even, as decoders want them.
fn small(w: u32, h: u32, px: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let k = (px as f32 / w.max(h) as f32).min(1.0);
    let even = |v: u32| (((v as f32 * k / 2.0).round() as u32) * 2).max(2);
    Some((even(w), even(h)))
}
/// Rows from top to bottom without gaps, and nothing see-through. A negative stride is a picture that begins with its last row.
fn upright(b: &[u8], w: u32, h: u32, stride: i32) -> Option<Pixels> {
    let (row, line) = (w as usize * 4, stride.unsigned_abs() as usize);
    if line < row || b.len() < line * (h as usize).checked_sub(1)? + row {
        return None;
    }
    let mut bgra = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        let from = if stride < 0 { h as usize - 1 - y } else { y } * line;
        bgra.extend_from_slice(&b[from..from + row]);
    }
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    Some(Pixels { w, h, bgra })
}
/// Turned clockwise by quarters.
fn turned(p: Pixels, quarters: u32) -> Pixels {
    let (w, h) = (p.w, p.h);
    let at = |x: u32, y: u32| ((y * w + x) * 4) as usize;
    let (nw, nh) = if quarters % 2 == 1 { (h, w) } else { (w, h) };
    if quarters == 0 {
        return p;
    }
    let mut bgra = Vec::with_capacity(p.bgra.len());
    for y in 0..nh {
        for x in 0..nw {
            let i = match quarters {
                1 => at(y, h - 1 - x),
                2 => at(w - 1 - x, h - 1 - y),
                _ => at(w - 1 - y, x),
            };
            bgra.extend_from_slice(&p.bgra[i..i + 4]);
        }
    }
    Pixels { w: nw, h: nh, bgra }
}
/// In which order to fetch pictures: the one that is looked at, then ever finer steps, so that there is soon something everywhere.
fn order(n: usize, first: usize) -> Vec<usize> {
    let mut v = vec![first.min(n.saturating_sub(1))];
    let mut step = n.next_power_of_two();
    while step > 0 {
        v.extend((step / 2..n).step_by(step.max(1)));
        step /= 2;
    }
    v.extend(0..n);
    let mut seen = vec![false; n];
    v.retain(|i| *i < n && !std::mem::replace(&mut seen[*i], true));
    v
}
/// `n` pictures from all over a film, the longer side `px`. Stops as soon as `on` says so.
pub fn frames(path: &str, n: usize, first: usize, px: u32, on: impl Fn() -> bool, mut give: impl FnMut(usize, Pixels)) {
    let Some(mf) = mf() else { return };
    let mut fast = true;
    let mut todo = order(n, first).into_iter().peekable();
    unsafe {
        let mut r = Reader::open(mf, path, px, fast);
        while let (Some(i), true) = (todo.peek().copied(), on()) {
            let made = r.as_ref().and_then(|r| r.at((r.len as f64 * (i as f64 + 0.5) / n as f64) as i64));
            if made.is_none() && fast {
                // Not everything the processor can decode, the graphics card can too.
                fast = false;
                r = Reader::open(mf, path, px, false);
                continue;
            }
            todo.next();
            match made {
                Some(p) => give(i, p),
                None if r.is_none() => return,
                None => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub at: f64,
    pub len: f64,
    pub playing: bool,
    /// There is a picture to show.
    pub ready: bool,
    pub failed: bool,
    pub size: (u32, u32),
}
/// Plays one file. The picture goes straight to the compositor, so nothing of ours is drawn while it runs.
pub struct Player {
    p: MediaPlayer,
    failed: Arc<AtomicBool>,
}
impl Player {
    /// Begins to play once the file is open. `tell` is called from anywhere when there is something new.
    pub fn open(path: &str, muted: bool, tell: Arc<dyn Fn() + Send + Sync>) -> Result<Player> {
        let p = MediaPlayer::new()?;
        // Otherwise it would turn up among the players in the bar.
        p.CommandManager()?.SetIsEnabled(false)?;
        p.SetIsMuted(muted)?;
        p.SetAutoPlay(true)?;
        let failed = Arc::new(AtomicBool::new(false));
        let (f, t) = (failed.clone(), tell.clone());
        p.MediaFailed(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            f.store(true, Relaxed);
            t();
            Ok(())
        }))?;
        let t = tell.clone();
        p.MediaOpened(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            t();
            Ok(())
        }))?;
        // It is open before it runs, and only now does its time begin to count.
        let t = tell.clone();
        p.PlaybackSession()?.PlaybackStateChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            t();
            Ok(())
        }))?;
        let t = tell.clone();
        p.MediaEnded(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            t();
            Ok(())
        }))?;
        let (to, f, path) = (p.clone(), failed.clone(), HSTRING::from(path));
        crate::util::thread("film", move || {
            let _com = crate::util::CoInitGuard::mta();
            let load = || -> Result<()> { to.SetSource(&MediaSource::CreateFromStorageFile(&StorageFile::GetFileFromPathAsync(&path)?.join()?)?) };
            if load().is_err() {
                f.store(true, Relaxed);
                tell();
            }
        });
        Ok(Player { p, failed })
    }
    /// What it shows, for a brush of this compositor.
    pub fn surface(&self, c: &Compositor, size: (f32, f32)) -> Result<MediaPlayerSurface> {
        self.p.SetSurfaceSize(Size { Width: size.0.max(1.0), Height: size.1.max(1.0) })?;
        self.p.GetSurface(c)
    }
    pub fn resize(&self, size: (f32, f32)) {
        let _ = self.p.SetSurfaceSize(Size { Width: size.0.max(1.0), Height: size.1.max(1.0) });
    }
    pub fn play(&self, on: bool) {
        // From the beginning again, when it had come to its end.
        let s = self.state();
        if on && s.len > 0.0 && s.at >= s.len - 0.05 {
            self.seek(0.0);
        }
        let _ = if on { self.p.Play() } else { self.p.Pause() };
    }
    pub fn mute(&self, on: bool) {
        let _ = self.p.SetIsMuted(on);
    }
    pub fn seek(&self, secs: f64) {
        if let Ok(s) = self.p.PlaybackSession() {
            let _ = s.SetPosition(TimeSpan { Duration: (secs.max(0.0) * SECOND) as i64 });
        }
    }
    pub fn state(&self) -> State {
        let failed = self.failed.load(Relaxed);
        let Ok(s) = self.p.PlaybackSession() else { return State { failed: true, ..State::default() } };
        let secs = |t: Result<TimeSpan>| t.map_or(0.0, |t| t.Duration as f64 / SECOND);
        let state = s.PlaybackState().unwrap_or(MediaPlaybackState::None);
        State {
            at: secs(s.Position()),
            len: secs(s.NaturalDuration()),
            playing: matches!(state, MediaPlaybackState::Playing | MediaPlaybackState::Buffering),
            ready: matches!(state, MediaPlaybackState::Playing | MediaPlaybackState::Paused),
            failed,
            size: (s.NaturalVideoWidth().unwrap_or(0), s.NaturalVideoHeight().unwrap_or(0)),
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.p.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A film of plain colours without any compression: each picture is a little redder than the last.
    fn plain_film(w: u32, h: u32, n: u32) -> Vec<u8> {
        let four = |v: &mut Vec<u8>, x: &[u32]| x.iter().for_each(|x| v.extend(x.to_le_bytes()));
        let part = |name: &[u8; 4], body: &[u8]| [&name[..], &(body.len() as u32).to_le_bytes(), body].concat();
        let size = w * h * 4;
        let mut head = vec![];
        four(&mut head, &[100_000, size * 10, 0, 0x10, n, 0, 1, size, w, h, 0, 0, 0, 0]);
        let mut stream = b"vidsDIB ".to_vec();
        four(&mut stream, &[0, 0, 0, 1, 10, 0, n, size, 0, 0, 0, w | h << 16]);
        let mut shape = vec![];
        four(&mut shape, &[40, w, h, 1 | 32 << 16, 0, size, 0, 0, 0, 0]);
        let list = |name: &[u8; 4], body: &[u8]| part(b"LIST", &[&name[..], body].concat());
        let strl = list(b"strl", &[part(b"strh", &stream), part(b"strf", &shape)].concat());
        let (mut movi, mut index) = (vec![], vec![]);
        for i in 0..n {
            index.extend(b"00db");
            four(&mut index, &[0x10, 4 + movi.len() as u32, size]);
            movi.extend(part(b"00db", &[10, 20, (i * 20) as u8, 255].repeat((w * h) as usize)));
        }
        let body = [b"AVI ".to_vec(), list(b"hdrl", &[part(b"avih", &head), strl].concat()), list(b"movi", &movi), part(b"idx1", &index)].concat();
        part(b"RIFF", &body)
    }
    #[test]
    fn pictures_come_from_all_over_a_film() {
        let path = std::env::temp_dir().join(format!("sheen-film-{}.avi", std::process::id()));
        std::fs::write(&path, plain_film(64, 48, 12)).unwrap();
        let name = path.to_string_lossy().into_owned();
        let _com = crate::util::CoInitGuard::mta();
        // Some editions of Windows have no Media Foundation, and nothing may go wrong there either.
        let mut got = vec![];
        frames(&name, 4, 1, 32, || true, |i, p| got.push((i, p.w, p.h, p.bgra[2])));
        println!("{:?} {got:?}", info(&name));
        let _ = std::fs::remove_file(&path);
        if mf().is_none() || got.is_empty() && std::env::var_os("GITHUB_ACTIONS").is_none() {
            return;
        }
        assert_eq!(got[0].0, 1, "the one looked at comes first");
        got.sort_unstable();
        assert_eq!(got.iter().map(|g| (g.0, g.1, g.2)).collect::<Vec<_>>(), [0, 1, 2, 3].map(|i| (i, 32, 24)));
        assert!(got.windows(2).all(|g| g[0].3 < g[1].3), "later is redder: {got:?}");
    }
    #[test]
    fn pictures_keep_their_shape() {
        assert_eq!(small(3840, 2160, 320), Some((320, 180)));
        assert_eq!(small(1080, 1920, 320), Some((180, 320)));
        assert_eq!(small(100, 50, 320), Some((100, 50)));
        assert_eq!(small(4000, 10, 320), Some((320, 2)));
        assert_eq!(small(0, 10, 320), None);
    }
    #[test]
    fn rows_come_out_from_top_to_bottom() {
        // Two rows of one pixel, each with four bytes nobody wants.
        let b = [1, 1, 1, 0, 9, 9, 9, 9, 2, 2, 2, 0];
        assert_eq!(upright(&b, 1, 2, 8).unwrap().bgra, [1, 1, 1, 255, 2, 2, 2, 255]);
        assert_eq!(upright(&b, 1, 2, -8).unwrap().bgra, [2, 2, 2, 255, 1, 1, 1, 255]);
        assert!(upright(&b, 1, 3, 8).is_none(), "too short");
        assert!(upright(&b, 3, 1, 8).is_none(), "rows overlap");
        assert!(upright(&[], 1, 0, 8).is_none());
    }
    #[test]
    fn turned_films_stand_up() {
        let px = |v: &[u8]| v.iter().flat_map(|n| [*n; 4]).collect::<Vec<u8>>();
        // 1 2 3 over 4 5 6.
        let p = Pixels { w: 3, h: 2, bgra: px(&[1, 2, 3, 4, 5, 6]) };
        let r = turned(p.clone(), 1);
        assert_eq!((r.w, r.h, r.bgra), (2, 3, px(&[4, 1, 5, 2, 6, 3])));
        assert_eq!(turned(p.clone(), 2).bgra, px(&[6, 5, 4, 3, 2, 1]));
        assert_eq!(turned(p.clone(), 3).bgra, px(&[3, 6, 2, 5, 1, 4]));
        assert_eq!(turned(p.clone(), 0).bgra, p.bgra);
    }
    #[test]
    fn the_one_looked_at_comes_first_and_none_twice() {
        let v = order(12, 5);
        assert_eq!((v[0], v.len()), (5, 12));
        assert!(v[1..4].iter().any(|i| *i > 6) && v[1..4].iter().any(|i| *i < 5) || v[1] == 8, "{v:?}");
        let mut s = v.clone();
        s.sort_unstable();
        assert_eq!(s, (0..12).collect::<Vec<_>>());
        assert_eq!(order(1, 9), [0]);
        assert!(order(0, 0).is_empty());
    }
}

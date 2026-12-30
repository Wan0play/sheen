//! The film or sound of a preview: a layer over the window that Windows itself plays into.
use sheen_apps::films::{Playing, Screen};
use sheen_apps::Rect;
use sheen_compose::gfx::Gfx;
use sheen_platform::film::Player;
use std::sync::Arc;
use windows::core::*;
use windows::Media::Playback::MediaPlayerSurface;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub struct Reel {
    path: String,
    player: Player,
    on: bool,
    muted: bool,
    shown: Option<Shown>,
}
struct Shown {
    visual: SpriteVisual,
    shape: CompositionRoundedRectangleGeometry,
    _surface: MediaPlayerSurface,
    r: Rect,
    seen: bool,
}
/// How round its corners are, as those of its still picture.
const ROUND: f32 = 10.0;

impl Reel {
    /// Bring what plays in line with what is wanted. `win` is woken when the player has news.
    pub fn follow(was: Option<Reel>, want: Option<Screen>, win: isize, gfx: &Gfx, root: &ContainerVisual, scale: f32) -> Option<Reel> {
        let Some(want) = want else {
            if let Some(r) = was {
                r.leave(root);
            }
            return None;
        };
        let mut reel = match was {
            Some(r) if r.path == want.path => r,
            was => {
                if let Some(r) = was {
                    r.leave(root);
                }
                let player = Player::open(&want.path, want.muted, Arc::new(move || super::window::wake(win)));
                Reel { path: want.path.clone(), player: player.ok()?, on: true, muted: want.muted, shown: None }
            }
        };
        if let Some(t) = want.seek {
            reel.player.seek(t);
        }
        if reel.on != want.on {
            reel.on = want.on;
            reel.player.play(want.on);
        }
        if reel.muted != want.muted {
            reel.muted = want.muted;
            reel.player.mute(want.muted);
        }
        if want.r.w > 0.0 {
            let _ = reel.show(&want, gfx, root, scale);
        }
        Some(reel)
    }
    fn show(&mut self, want: &Screen, gfx: &Gfx, root: &ContainerVisual, scale: f32) -> Result<()> {
        let k = |v: f32| (v * scale).round();
        let r = Rect { x: k(want.r.x), y: k(want.r.y), w: k(want.r.w), h: k(want.r.h) };
        // Its still picture is below, so there is no hurry before the first frame is there.
        let seen = want.seen && self.player.state().ready;
        let size = Vector2 { X: r.w, Y: r.h };
        if self.shown.is_none() {
            if !seen {
                return Ok(());
            }
            let c = &gfx.compositor;
            let surface = self.player.surface(c, (r.w, r.h))?;
            let visual = c.CreateSpriteVisual()?;
            visual.SetBrush(&c.CreateSurfaceBrushWithSurface(&surface.CompositionSurface()?)?)?;
            let shape = c.CreateRoundedRectangleGeometry()?;
            shape.SetCornerRadius(Vector2 { X: ROUND * scale, Y: ROUND * scale })?;
            visual.SetClip(&c.CreateGeometricClipWithGeometry(&shape)?)?;
            visual.SetOpacity(0.0)?;
            root.Children()?.InsertAtTop(&visual)?;
            self.shown = Some(Shown { visual, shape, _surface: surface, r: Rect::default(), seen: false });
        }
        let Some(s) = &mut self.shown else { return Ok(()) };
        if s.r != r {
            s.r = r;
            s.visual.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })?;
            s.visual.SetSize(size)?;
            s.shape.SetSize(size)?;
            self.player.resize((r.w, r.h));
        }
        if s.seen != seen {
            s.seen = seen;
            s.visual.SetOpacity(if seen { 1.0 } else { 0.0 })?;
        }
        Ok(())
    }
    fn leave(self, root: &ContainerVisual) {
        if let (Some(s), Ok(kids)) = (&self.shown, root.Children()) {
            let _ = kids.Remove(&s.visual);
        }
    }
    pub fn tell(&self) -> Playing {
        let s = self.player.state();
        Playing { path: self.path.clone(), at: s.at, len: s.len, playing: s.playing, ready: s.ready, failed: s.failed, size: s.size }
    }
}

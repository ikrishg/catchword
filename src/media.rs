//! Video and sound in the page, played by the Mac's own player. Nothing is
//! opened or loaded until the drawing is clicked. A file on this Mac plays; an
//! https address only once pictures from the web are allowed for the file, the
//! same rule as for pictures. An edit stops what is playing.

use super::*;
use objc2::rc::Allocated;
use objc2::runtime::AnyClass;

#[link(name = "AVKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

/// A player over a video or a sound, by where its tag starts in the view's text.
pub struct Player {
    pub at: usize,
    pub view: Retained<NSView>,
}

/// Where a video or sound is, or why it cannot be played.
pub(super) fn place(core: &Core, m: &Media) -> Result<Place, String> {
    let kind = if m.video { "Video" } else { "Sound" };
    if m.src.trim().is_empty() {
        return Err(format!("{kind} with no file"));
    }
    let root = front_matter(&core.opening(), "typora-root-url");
    let Some(at) = pictures::place(&m.src, &core.folder.borrow(), root.as_deref()) else {
        return Err(if pictures::insecure(&m.src) { "Only https addresses are played".to_owned() } else { format!("{kind}: {}", m.src.trim()) });
    };
    match &at {
        Place::Data(_) => Err(format!("{kind} written into the text")),
        Place::File(f) if !f.exists() => Err(format!("{}{MISSING}", pictures::percent_decode(m.src.rsplit('/').next().unwrap_or(&m.src)))),
        _ => Ok(at),
    }
}

/// AVKit's player for `url`, playing.
fn player(url: &NSURL, frame: NSRect) -> Option<Retained<NSView>> {
    let view_class = AnyClass::get(c"AVPlayerView")?;
    let player_class = AnyClass::get(c"AVPlayer")?;
    // SAFETY: AVPlayerView is an NSView with a `player` property, and AVPlayer
    // is made from a URL; both are AVKit's documented methods.
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![view_class, alloc];
        let view: Retained<AnyObject> = msg_send![alloc, initWithFrame: frame];
        let view = view.downcast::<NSView>().ok()?;
        let player: Retained<AnyObject> = msg_send![player_class, playerWithURL: url];
        let _: () = msg_send![&*view, setPlayer: &*player];
        let _: () = msg_send![&*player, play];
        Some(view)
    }
}

/// Stops every player and takes it away.
pub(super) fn stop_all(core: &Core) {
    for p in core.players.take() {
        // SAFETY: the view is an AVPlayerView, whose player may be nil.
        unsafe {
            let player: Option<Retained<AnyObject>> = msg_send![&*p.view, player];
            if let Some(player) = player {
                let _: () = msg_send![&*player, pause];
            }
        }
        p.view.removeFromSuperview();
    }
}

/// The drawing of a video or sound that is not playing: a play sign and its name.
pub(super) fn draw(r: NSRect, name: &str, video: bool, s: f64) {
    let c = colors();
    c.wash.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, 6.0, 6.0).fill();
    let d = if video { (s * 2.8).round() } else { (s * 1.5).round() };
    let (cx, cy) = if video { (r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0) } else { (r.origin.x + s * 0.5 + d / 2.0, r.origin.y + r.size.height / 2.0) };
    c.soft.setFill();
    NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(cx - d / 2.0, cy - d / 2.0), NSSize::new(d, d))).fill();
    let t = NSBezierPath::bezierPath();
    let k = d * 0.2;
    t.moveToPoint(NSPoint::new(cx - k * 0.8, cy - k * 1.1));
    t.lineToPoint(NSPoint::new(cx + k * 1.2, cy));
    t.lineToPoint(NSPoint::new(cx - k * 0.8, cy + k * 1.1));
    t.closePath();
    c.wash.setFill();
    t.fill();
    let f = font(s * 0.82, TEXT);
    let h = f.ascender() - f.descender();
    let at = if video { NSPoint::new(r.origin.x + s * 0.6, r.origin.y + r.size.height - h - s * 0.5) } else { NSPoint::new(cx + d / 2.0 + s * 0.5, r.origin.y + ((r.size.height - h) / 2.0).round()) };
    text(name, at, &f, &c.soft);
}

impl TextView {
    /// Plays the video or sound that is object `n` of line `i`, in its place.
    pub(super) fn play(&self, i: usize, n: usize, m: &Media) {
        let core = self.ivars();
        let Ok(at) = place(core, m) else { return };
        let url = match &at {
            Place::File(f) => NSURL::fileURLWithPath(&NSString::from_str(&f.to_string_lossy())),
            Place::Web(a) => {
                // As with pictures: the web is asked only when it is allowed for this file.
                if !core.web.get() {
                    if let Some(h) = core.host() {
                        h.allow_web();
                    }
                    return;
                }
                let Some(u) = NSURL::URLWithString(&NSString::from_str(a)) else { return };
                u
            }
            Place::Data(_) => return,
        };
        let p = core.parsed();
        let Some(o) = p.lines.get(i).and_then(|l| l.objects.get(n)) else { return };
        let key = p.starts[i] + o.range.start;
        if core.players.borrow().iter().any(|x| x.at == key) {
            return;
        }
        let Some((_, r)) = self.layout().places(&p, i).into_iter().find(|x| x.0 == n) else { return };
        let o = self.textContainerOrigin();
        let r = NSRect::new(NSPoint::new(r.origin.x + o.x, r.origin.y + o.y), r.size);
        let Some(view) = player(&url, r) else { return };
        self.addSubview(&view);
        core.players.borrow_mut().push(Player { at: key, view });
    }
}

/// Keeps a player over its drawing as the text is laid out again.
pub(super) fn keep(core: &Core, at: usize, r: NSRect) {
    if let Some(p) = core.players.borrow().iter().find(|p| p.at == at)
        && p.view.frame() != r
    {
        p.view.setFrame(r);
    }
}

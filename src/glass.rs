use gpui::{Rgba, Window, WindowAppearance, rgb};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::Bool};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSGlassEffectView, NSGlassEffectViewStyle, NSImage, NSView,
    NSVisualEffectView, NSWindowOrderingMode,
};
use objc2_foundation::{NSEdgeInsets, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub const RADIUS: f32 = 24.;

// Leave the refractive rim exposed and reach full blur before the text starts.
fn frost_alpha(inset: f64) -> f64 {
    let t = ((inset - 2.) / 17.).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn frost_mask() -> Retained<NSImage> {
    // Stretch only the center of a small image. The transition keeps its width
    // in points on all displays and AppKit caches it at the display scale.
    let cap = f64::from(RADIUS);
    let side = cap * 2. + 2.;
    let draw = block2::RcBlock::new(move |_: NSRect| {
        let mut previous = 0.;
        for step in 1..=38 {
            let inset = f64::from(step) * 0.5;
            let opacity = frost_alpha(inset);
            // Source-over compositing of nested rounded rectangles.
            NSColor::colorWithWhite_alpha(0., (opacity - previous) / (1. - previous)).setFill();
            let size = side - 2. * inset;
            let rect = NSRect::new(NSPoint::new(inset, inset), NSSize::new(size, size));
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, cap - inset, cap - inset)
                .fill();
            previous = opacity;
        }
        Bool::YES
    });
    let image =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(side, side), false, &draw);
    image.setCapInsets(NSEdgeInsets {
        top: cap,
        bottom: cap,
        left: cap,
        right: cap,
    });
    image
}

pub fn install(window: &Window) {
    let mtm = MainThreadMarker::new().expect("AppKit requires the main thread");
    let handle = HasWindowHandle::window_handle(window).expect("launcher window");
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        unreachable!("Searchlight only runs on macOS")
    };
    // SAFETY: GPUI supplies a live NSView for this window. Access is confined
    // to its main-thread creation callback. Its parent retains the backdrop.
    let surface = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let parent = surface
        .window()
        .and_then(|w| w.contentView())
        .expect("GPUI content view");
    // GPUI's Blurred window already has an untinted, behind-window effect.
    // Mask that layer instead of adding another material with a dark fill.
    let frost = parent
        .subviews()
        .iter()
        .find_map(|view| view.downcast::<NSVisualEffectView>().ok());
    if let Some(frost) = &frost {
        frost.setMaskImage(Some(&frost_mask()));
    }
    let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), parent.bounds());
    glass.setStyle(NSGlassEffectViewStyle::Clear);
    glass.setCornerRadius(RADIUS.into());
    parent.addSubview_positioned_relativeTo(
        &glass,
        NSWindowOrderingMode::Below,
        frost.as_deref().map(|v| v.as_ref()).or(Some(surface)),
    );
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub ink: Rgba,
    pub secondary: Rgba,
    pub line: Rgba,
    pub subtle: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
}
impl Theme {
    pub fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let ink = if dark { rgb(0xffffff) } else { rgb(0x101010) };
        Self {
            ink,
            secondary: ink.opacity(0.76),
            line: ink.opacity(0.13),
            subtle: ink.opacity(0.065),
            hover: ink.opacity(0.1),
            selected: ink.opacity(if dark { 0.19 } else { 0.14 }),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clear_rim_and_frosted_content() {
        assert_eq!(super::frost_alpha(2.), 0.);
        assert_eq!(super::frost_alpha(10.5), 0.5);
        assert_eq!(super::frost_alpha(19.), 1.);
        assert_eq!(super::frost_alpha(180.), 1.);
    }
}

use gpui::{Rgba, Window, WindowAppearance, rgb};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSGlassEffectView, NSGlassEffectViewStyle, NSView, NSWindowOrderingMode};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub const RADIUS: f32 = 24.;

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
    let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), parent.bounds());
    glass.setStyle(NSGlassEffectViewStyle::Clear);
    glass.setCornerRadius(RADIUS.into());
    parent.addSubview_positioned_relativeTo(&glass, NSWindowOrderingMode::Below, Some(surface));
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub ink: Rgba,
    pub secondary: Rgba,
    pub base: Rgba,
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
        let (ink, base) = if dark {
            (rgb(0xffffff), rgb(0x101010))
        } else {
            (rgb(0x101010), rgb(0xffffff))
        };
        Self {
            ink,
            secondary: ink.opacity(0.76),
            base,
            line: ink.opacity(0.13),
            subtle: ink.opacity(0.065),
            hover: ink.opacity(0.1),
            selected: ink.opacity(if dark { 0.19 } else { 0.14 }),
        }
    }
}

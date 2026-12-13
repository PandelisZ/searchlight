use gpui::{Rgba, Window, WindowAppearance, rgb};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::Bool};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSGlassEffectView, NSGlassEffectViewStyle, NSImage, NSView,
    NSVisualEffectView, NSWindowOrderingMode,
};
use objc2_foundation::{NSEdgeInsets, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub const RADIUS: f32 = 24.;

// Mix the live, untinted AppKit blur with clear glass. This mask affects only
// the backdrop filter, so it softens detail without darkening the panel.
fn blur_mix(inset: f64) -> f64 {
    let t = ((inset - 2.) / 22.).clamp(0., 1.);
    0.89 * t * t * (3. - 2. * t)
}

fn frost_mask() -> Retained<NSImage> {
    // Stretch only the center of a small image. The transition keeps its width
    // in points on all displays and AppKit caches it at the display scale.
    let cap = f64::from(RADIUS);
    let side = cap * 2. + 2.;
    let draw = block2::RcBlock::new(move |_: NSRect| {
        let mut previous = 0.;
        for step in 1..=48 {
            let inset = f64::from(step) * 0.5;
            let mix = blur_mix(inset);
            // Source-over compositing of nested rounded rectangles.
            NSColor::colorWithWhite_alpha(0., (mix - previous) / (1. - previous)).setFill();
            let size = side - 2. * inset;
            let rect = NSRect::new(NSPoint::new(inset, inset), NSSize::new(size, size));
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, cap - inset, cap - inset)
                .fill();
            previous = mix;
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

// Shade the fixed-size selection once at Retina resolution. GPUI reuses the
// texture for each row. Only the rim carries dispersion, never the text.
pub fn lens() -> std::sync::Arc<gpui::RenderImage> {
    let pixels = image::RgbaImage::from_fn(1284, 96, |x, y| {
        let x = (x as f32 + 0.5) * 0.5 - 321.;
        let y = (y as f32 + 0.5) * 0.5 - 24.;
        let dx = x.abs() - 309.;
        let dy = y.abs() - 12.;
        let depth = 12. - dx.max(0.).hypot(dy.max(0.)) - dx.max(dy).min(0.);
        if !(-0.25..9.).contains(&depth) {
            return image::Rgba([0; 4]);
        }
        let u = x / 321.;
        let v = y / 24.;
        let corner = u.abs().powi(8);
        let glint = (0.5 + 0.5 * (u * 5.2 + v * 1.9).sin()).powi(3);
        let incidence = (0.14 + 0.65 * corner + 0.5 * glint).min(1.);
        let band = |center: f32, width: f32| (-((depth - center) / width).powi(2)).exp();
        let edge = band(0.55, 0.52) * (0.32 + 0.4 * glint);
        let spread = (0.4 + 0.5 * corner) * (u * 3.6 - v * 1.4).cos();
        let focus = 2.1 + 1.4 * corner + 0.45 * (u * 8.).sin();
        let reflection =
            edge + incidence * (0.12 * band(focus, 1.1) + 0.1 * band(focus + 0.8, 2.4));
        let channel = |shift: f32| {
            reflection + incidence * 0.28 * band(focus + shift * spread, 1.05 + corner * 0.35)
        };
        let (r, g, b) = (channel(1.), channel(0.), channel(-1.));
        let coverage = (depth * 2. + 0.5).clamp(0., 1.);
        let alpha = (r.max(g).max(b) + 0.18 * band(1.3, 0.7)).min(1.);
        let byte = |c: f32| (255. * c / alpha.max(0.001)).round() as u8;
        // RenderImage expects straight-alpha BGRA.
        image::Rgba([
            byte(b),
            byte(g),
            byte(r),
            (255. * alpha * coverage).round() as u8,
        ])
    });
    std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn clear_rim_and_frosted_content() {
        assert_eq!(super::blur_mix(2.), 0.);
        assert_eq!(super::blur_mix(13.), 0.445);
        assert_eq!(super::blur_mix(24.), 0.89);
        assert_eq!(super::blur_mix(180.), 0.89);
    }

    #[test]
    fn lens_keeps_text_clear_and_limits_color_fringes() {
        let lens = super::lens();
        let pixels = lens.as_bytes(0).unwrap();
        let mut peak = 0;
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 1284, i / 1284);
            if (24..1260).contains(&x) && (24..72).contains(&y) {
                assert_eq!(pixel[3], 0);
            }
            // Measure the visible difference after compositing over neutral glass.
            let rgb = &pixel[..3];
            let delta = rgb.iter().max().unwrap() - rgb.iter().min().unwrap();
            peak = peak.max(u16::from(delta) * u16::from(pixel[3]) / 255);
        }
        assert!((1..=64).contains(&peak), "peak channel separation {peak}");
    }
}

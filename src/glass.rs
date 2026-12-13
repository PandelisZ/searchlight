use gpui::{Rgba, Window, rgb};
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

fn launcher_view(window: &Window) -> &NSView {
    let handle = HasWindowHandle::window_handle(window).expect("launcher window");
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        unreachable!("Searchlight only runs on macOS")
    };
    // SAFETY: GPUI supplies a live NSView for this window. Access is confined
    // to GPUI main-thread callbacks. Its parent retains the backdrop.
    unsafe { handle.ns_view.cast::<NSView>().as_ref() }
}

pub fn order_out(window: &Window) {
    if let Some(panel) = launcher_view(window).window() {
        panel.orderOut(None);
    }
}

pub fn install(window: &Window) -> Artwork {
    let mtm = MainThreadMarker::new().expect("AppKit requires the main thread");
    let surface = launcher_view(window);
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
    let icons = NSView::initWithFrame(NSView::alloc(mtm), parent.bounds());
    icons.setWantsLayer(true);
    parent.addSubview_positioned_relativeTo(&icons, NSWindowOrderingMode::Below, Some(surface));
    let ink = surface.layer().expect("GPUI Metal layer");
    // Match the material underneath the panel. A second untinted GPUI blur
    // provides a luminance source that never includes our text or app icons.
    let adaptive = frost.map(|frost| {
        let host = NSView::initWithFrame(NSView::alloc(mtm), parent.bounds());
        host.setWantsLayer(true);
        parent.addSubview_positioned_relativeTo(&host, NSWindowOrderingMode::Below, Some(surface));
        // SAFETY: the existing layer is an NSVisualEffectView subclass, created
        // by GPUI through initWithFrame: on the main thread.
        let alloc: objc2::rc::Allocated<NSVisualEffectView> =
            unsafe { objc2::msg_send![frost.class(), alloc] };
        let blur = NSVisualEffectView::initWithFrame(alloc, parent.bounds());
        host.addSubview(&blur);
        let effect = NSView::initWithFrame(NSView::alloc(mtm), parent.bounds());
        effect.setWantsLayer(true);
        host.addSubview(&effect);
        // Desaturate, invert, then compress the transition between white and
        // black ink. The compositor evaluates the stack locally on the GPU.
        for (name, white) in [
            ("saturationBlendMode", 1.),
            ("differenceBlendMode", 1.),
            ("colorDodgeBlendMode", 0.43),
            ("colorBurnBlendMode", 0.11),
        ] {
            let child = CALayer::layer();
            child.setFrame(host.bounds());
            child.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(white, 1.).CGColor()));
            // SAFETY: these are Core Animation compositing mode identifiers.
            unsafe {
                child.setCompositingFilter(Some(&objc2_foundation::NSString::from_str(name)))
            };
            effect.layer().unwrap().addSublayer(&child);
        }
        let color = host.layer().unwrap();
        color.setOpacity(0.);
        (ink.clone(), color)
    });
    if adaptive.is_none() {
        unsafe {
            ink.setCompositingFilter(Some(&objc2_foundation::NSString::from_str(
                "differenceBlendMode",
            )))
        };
    }
    Artwork::new(icons.layer().expect("icon layer"), adaptive)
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
    pub fn new() -> Self {
        let ink = rgb(0xffffff);
        Self {
            ink,
            secondary: ink.opacity(0.88),
            line: ink.opacity(0.13),
            subtle: ink.opacity(0.065),
            hover: ink.opacity(0.1),
            selected: ink.opacity(0.17),
        }
    }
}

// Shade the fixed-size selection once at Retina resolution. GPUI reuses the
// texture for each row. Only the rim carries dispersion, never the text.
pub fn lens() -> Arc<Image> {
    use image::ImageEncoder;
    let pixels = lens_pixels();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &pixels,
            pixels.width(),
            pixels.height(),
            image::ExtendedColorType::Rgba8,
        )
        .expect("fixed-size lens");
    Arc::new(Image::from_bytes(gpui::ImageFormat::Png, png))
}

fn lens_pixels() -> image::RgbaImage {
    image::RgbaImage::from_fn(1284, 96, |x, y| {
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
        image::Rgba([
            byte(r),
            byte(g),
            byte(b),
            (255. * alpha * coverage).round() as u8,
        ])
    })
}

// Keep app artwork in unfiltered Core Animation layers. GPUI still lays out,
// scrolls and clips every row, including fractional scroll positions.
use gpui::{Bounds, Image, Pixels, canvas, prelude::*, px};
use objc2_quartz_core::{CALayer, CATransaction};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone)]
pub struct Artwork(Rc<RefCell<IconLayers>>);
type InkMask = (Retained<CALayer>, Retained<CALayer>);
struct IconLayers {
    adaptive: Option<InkMask>,
    parent: Retained<CALayer>,
    slots: Vec<(Retained<CALayer>, u64)>,
    used: usize,
    switches: Vec<Switch>,
}

// The adaptive ink mask would turn both the green track and white thumb
// into the same color. Keep their layers alongside the unfiltered app icons.
struct Switch {
    track: Retained<CALayer>,
    thumb: Retained<CALayer>,
    on: Option<bool>,
}

impl Switch {
    fn new(parent: &CALayer) -> Self {
        let track = CALayer::layer();
        let thumb = CALayer::layer();
        thumb.setBackgroundColor(Some(&NSColor::whiteColor().CGColor()));
        thumb.setShadowOpacity(0.24);
        thumb.setShadowRadius(1.5);
        thumb.setShadowOffset(NSSize::new(0., -1.));
        track.addSublayer(&thumb);
        parent.addSublayer(&track);
        Self {
            track,
            thumb,
            on: None,
        }
    }

    fn paint(&mut self, frame: NSRect, on: bool, motion: bool) {
        let NSSize { width, height } = frame.size;
        let diameter = height - 4.;
        self.track.setHidden(false);
        self.track.setFrame(frame);
        self.track.setCornerRadius(height / 2.);
        self.thumb.setCornerRadius(diameter / 2.);
        if self.on != Some(on) {
            CATransaction::setDisableActions(!motion || self.on.is_none());
            CATransaction::setAnimationDuration(0.17);
            let color = if on {
                NSColor::systemGreenColor()
            } else {
                NSColor::colorWithWhite_alpha(0.45, 0.58)
            };
            self.track.setBackgroundColor(Some(&color.CGColor()));
            self.thumb.setFrame(NSRect::new(
                NSPoint::new(if on { width - diameter - 2. } else { 2. }, 2.),
                NSSize::new(diameter, diameter),
            ));
            self.on = Some(on);
        }
    }
}
impl Artwork {
    fn new(parent: Retained<CALayer>, adaptive: Option<InkMask>) -> Self {
        Self(Rc::new(RefCell::new(IconLayers {
            parent,
            adaptive,
            slots: vec![],
            used: 0,
            switches: vec![],
        })))
    }
    pub fn begin(&self) -> impl IntoElement + use<> {
        let icons = self.clone();
        canvas(
            |_, _, _| (),
            move |_, _, _, _| {
                let mut pool = icons.0.borrow_mut();
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                if let Some((ink, color)) = &pool.adaptive
                    && (ink.superlayer().is_some() || color.mask().is_none())
                {
                    // AppKit attaches the Metal layer when it orders the window.
                    // Use its alpha as the text/controls mask once attached.
                    ink.removeFromSuperlayer();
                    // SAFETY: the mask is detached and both layers share window coordinates.
                    unsafe { color.setMask(Some(ink)) };
                    color.setOpacity(1.);
                }
                for (layer, _) in &pool.slots[..pool.used] {
                    layer.setHidden(true);
                }
                for switch in &pool.switches {
                    switch.track.setHidden(true);
                }
                pool.used = 0;
                CATransaction::commit();
            },
        )
        .absolute()
        .size_full()
    }
    pub fn switch(&self, index: usize, on: bool, motion: bool) -> impl IntoElement + use<> {
        let icons = self.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                let mut pool = icons.0.borrow_mut();
                let IconLayers {
                    parent, switches, ..
                } = &mut *pool;
                CATransaction::begin();
                CATransaction::setDisableActions(true);
                while switches.len() <= index {
                    switches.push(Switch::new(parent));
                }
                let num = |p: Pixels| f64::from(f32::from(p));
                let frame = NSRect::new(
                    NSPoint::new(
                        num(bounds.left()),
                        parent.bounds().size.height - num(bounds.bottom()),
                    ),
                    NSSize::new(num(bounds.size.width), num(bounds.size.height)),
                );
                switches[index].paint(frame, on, motion);
                CATransaction::commit();
            },
        )
        .w(px(42.))
        .h(px(25.))
    }
    pub fn artwork(&self, icon: Arc<Image>) -> impl IntoElement + use<> {
        let icons = self.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let clip = bounds.intersect(&w.content_mask().bounds);
                if clip.size.width <= px(0.) || clip.size.height <= px(0.) {
                    return;
                }
                icons
                    .0
                    .borrow_mut()
                    .paint(&icon, bounds, clip, w.scale_factor());
            },
        )
        .size_full()
    }
}
impl IconLayers {
    fn paint(&mut self, icon: &Image, bounds: Bounds<Pixels>, clip: Bounds<Pixels>, scale: f32) {
        use objc2::AnyThread;
        let num = |p: Pixels| f64::from(f32::from(p));
        let size = |b: Bounds<Pixels>| NSSize::new(num(b.size.width), num(b.size.height));
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        // Keep the decoded rim and icons when a row changes position.
        if let Some(i) = self.slots[self.used..]
            .iter()
            .position(|(_, key)| *key == icon.id)
        {
            self.slots.swap(self.used, self.used + i);
        } else if self.used == self.slots.len() {
            let layer = CALayer::layer();
            self.parent.addSublayer(&layer);
            self.slots.push((layer, 0));
        }
        let (layer, key) = &mut self.slots[self.used];
        self.used += 1;
        if *key != icon.id
            && let Some(image) = NSImage::initWithData(
                NSImage::alloc(),
                &objc2_foundation::NSData::with_bytes(&icon.bytes),
            )
        {
            // AppKit returns a retained, layer-compatible representation.
            unsafe { layer.setContents(Some(&image.layerContentsForContentsScale(scale.into()))) };
            *key = icon.id;
        }
        let y = self.parent.bounds().size.height - num(clip.bottom());
        layer.setFrame(NSRect::new(NSPoint::new(num(clip.left()), y), size(clip)));
        let (w, h) = (num(bounds.size.width), num(bounds.size.height));
        layer.setContentsRect(NSRect::new(
            NSPoint::new(
                num(clip.left() - bounds.left()) / w,
                num(clip.top() - bounds.top()) / h,
            ),
            NSSize::new(num(clip.size.width) / w, num(clip.size.height) / h),
        ));
        layer.setHidden(*key != icon.id);
        CATransaction::commit();
    }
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
        let pixels = super::lens_pixels().into_raw();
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

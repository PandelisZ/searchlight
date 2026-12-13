use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::Bool, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSBezierPath, NSColor, NSImage, NSLineCapStyle, NSMenu, NSMenuItem,
    NSSquareStatusItemLength, NSStatusBar, NSStatusItem,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Show,
    Settings,
    CheckUpdates,
    Quit,
}

const ACTIONS: [(Command, &str, &str); 4] = [
    (Command::Show, "Show Searchlight", ""),
    (Command::Settings, "Settings…", ","),
    (Command::CheckUpdates, "Check for Updates…", ""),
    (Command::Quit, "Quit Searchlight", "q"),
];

define_class!(
    // SAFETY: Main-thread NSObject. Queue actions so GPUI runs after menu tracking.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = async_channel::Sender<Command>]
    struct SearchlightStatusTarget;

    impl SearchlightStatusTarget {
        #[unsafe(method(selectStatusItem:))]
        fn select(&self, item: &NSMenuItem) {
            if let Some(&(command, _, _)) = ACTIONS.get(item.tag() as usize) {
                let _ = self.ivars().try_send(command);
            }
        }
    }
);

// AppKit removes the item on release, and menu items hold weak targets.
pub struct StatusItem {
    _item: Retained<NSStatusItem>,
    _target: Retained<SearchlightStatusTarget>,
}

pub fn install(sender: async_channel::Sender<Command>) -> StatusItem {
    let mtm = MainThreadMarker::new().expect("install the status item on the main thread");
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
    let button = item.button(mtm).expect("status bar button");
    let name = NSString::from_str("Searchlight");
    button.setToolTip(Some(&name));
    button.setAccessibilityLabel(Some(&name));
    button.setImage(Some(&icon()));

    let target = SearchlightStatusTarget::alloc(mtm).set_ivars(sender);
    // SAFETY: NSObject's designated initializer returns a retained instance.
    let target: Retained<SearchlightStatusTarget> = unsafe { msg_send![super(target), init] };
    let menu = NSMenu::new(mtm);
    for (i, (command, label, key)) in ACTIONS.into_iter().enumerate() {
        if command == Command::Quit {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        // SAFETY: The selector takes one NSMenuItem and StatusItem retains its target.
        unsafe {
            let action = menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(label),
                Some(sel!(selectStatusItem:)),
                &NSString::from_str(key),
            );
            action.setTag(i as isize);
            action.setTarget(Some(&target));
        }
    }
    item.setMenu(Some(&menu));
    StatusItem {
        _item: item,
        _target: target,
    }
}

// A template lets macOS choose the foreground for the wallpaper and selection.
fn icon() -> Retained<NSImage> {
    let draw = block2::RcBlock::new(|_: NSRect| {
        NSColor::blackColor().set();
        let ring = NSBezierPath::bezierPathWithOvalInRect(NSRect::new(
            NSPoint::new(1.5, 1.5),
            NSSize::new(11.5, 11.5),
        ));
        ring.setLineWidth(1.7);
        ring.stroke();
        let handle = NSBezierPath::bezierPath();
        handle.moveToPoint(NSPoint::new(11.5, 11.5));
        handle.lineToPoint(NSPoint::new(16.3, 16.3));
        handle.setLineWidth(2.2);
        handle.setLineCapStyle(NSLineCapStyle::Round);
        handle.stroke();

        let star = NSBezierPath::bezierPath();
        star.moveToPoint(NSPoint::new(7.25, 3.25));
        for (x, y) in [
            (8.35, 6.15),
            (11.25, 7.25),
            (8.35, 8.35),
            (7.25, 11.25),
            (6.15, 8.35),
            (3.25, 7.25),
            (6.15, 6.15),
        ] {
            star.lineToPoint(NSPoint::new(x, y));
        }
        star.closePath();
        star.fill();
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(18., 18.), true, &draw);
    image.setTemplate(true);
    image
}

use crate::catalog::Entry;
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use std::{path::PathBuf, sync::Mutex};

static RECENT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn path(app: &NSRunningApplication) -> Option<PathBuf> {
    if app.activationPolicy() != objc2_app_kit::NSApplicationActivationPolicy::Regular {
        return None;
    }
    let path = PathBuf::from(app.bundleURL()?.path()?.to_string());
    (path.starts_with("/Applications") && path.extension()?.eq_ignore_ascii_case("app"))
        .then_some(path)
}

pub fn record(app: PathBuf) {
    let mut recent = RECENT.lock().unwrap();
    recent.retain(|p| p != &app);
    recent.insert(0, app);
    recent.truncate(20);
}

fn frontmost() {
    if let Some(app) = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|a| path(&a))
    {
        record(app)
    }
}

pub fn observe() {
    let workspace = NSWorkspace::sharedWorkspace();
    let mut running: Vec<_> = workspace
        .runningApplications()
        .iter()
        .filter_map(|app| Some((app.launchDate()?.timeIntervalSince1970(), path(&app)?)))
        .collect();
    running.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, app) in running {
        record(app)
    }
    frontmost();
    let handler =
        block2::RcBlock::new(|_: std::ptr::NonNull<objc2_foundation::NSNotification>| frontmost());
    // The notification center copies the block and retains the observer for the process lifetime.
    unsafe {
        let _observer = workspace
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                None,
                &handler,
            );
    }
}

pub fn prioritize(hits: &mut [usize], apps: &[Entry]) -> usize {
    let recent = RECENT.lock().unwrap();
    let mut count = 0;
    for path in recent.iter() {
        if let Some(offset) = hits[count..].iter().position(|&id| apps[id].path == *path) {
            hits[count..=count + offset].rotate_right(1);
            count += 1;
            if count == 5 {
                break;
            }
        }
    }
    count
}

//! The standard Sparkle driver owns the schedule, preferences, download,
//! verification and install-on-quit flow. Only the packaged app loads it.
use objc2::{
    MainThreadMarker, msg_send,
    rc::{Allocated, Retained},
    runtime::AnyObject,
};
use objc2_foundation::{NSBundle, NSString};

pub const RELEASES: &str = "https://github.com/PandelisZ/searchlight/releases/latest";

pub struct Updater {
    // The controller owns Sparkle's user driver and must live for the app lifetime.
    _controller: Retained<AnyObject>,
    engine: Retained<AnyObject>,
    _main: MainThreadMarker,
}

impl Updater {
    pub fn start() -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let app = NSBundle::mainBundle();
        // Cargo builds and local ad-hoc packages have no production feed.
        app.objectForInfoDictionaryKey(&NSString::from_str("SUFeedURL"))?;
        let url = app
            .privateFrameworksURL()?
            .URLByAppendingPathComponent(&NSString::from_str("Sparkle.framework"))?;
        let framework = NSBundle::bundleWithURL(&url)?;
        // SAFETY: Load only the framework embedded in this application. The
        // selectors follow SPUStandardUpdaterController.h and SPUUpdater.h.
        // All calls are on the main thread, with nil optional delegates.
        unsafe {
            if let Err(err) = framework.loadAndReturnError() {
                eprintln!("Could not load Sparkle: {}", err.localizedDescription());
                return None;
            }
            let class =
                framework.classNamed(&NSString::from_str("SPUStandardUpdaterController"))?;
            let allocated: Allocated<AnyObject> = msg_send![class, alloc];
            let controller: Retained<AnyObject> = msg_send![allocated,
                initWithStartingUpdater: false,
                updaterDelegate: None::<&AnyObject>,
                userDriverDelegate: None::<&AnyObject>
            ];
            let engine: Retained<AnyObject> = msg_send![&controller, updater];
            let started: bool =
                msg_send![&engine, startUpdater: std::ptr::null_mut::<*mut AnyObject>()];
            started.then_some(Self {
                _controller: controller,
                engine,
                _main: main,
            })
        }
    }

    pub fn automatic(&self) -> bool {
        // SAFETY: SPUUpdater's persisted BOOL preferences, read on the main thread.
        unsafe {
            let checks: bool = msg_send![&self.engine, automaticallyChecksForUpdates];
            let downloads: bool = msg_send![&self.engine, automaticallyDownloadsUpdates];
            checks && downloads
        }
    }

    pub fn set_automatic(&self, enabled: bool) {
        // SAFETY: Both setters belong to SPUUpdater. Sparkle persists the
        // preferences and reschedules itself, including when checks are disabled.
        unsafe {
            let _: () = msg_send![&self.engine, setAutomaticallyChecksForUpdates: enabled];
            let _: () = msg_send![&self.engine, setAutomaticallyDownloadsUpdates: enabled];
        }
    }

    pub fn in_progress(&self) -> bool {
        // SAFETY: SPUUpdater exposes sessionInProgress as a BOOL property.
        unsafe { msg_send![&self.engine, sessionInProgress] }
    }

    pub fn check(&self) {
        // SAFETY: Sparkle handles an existing download or a pending restart.
        unsafe {
            let ready: bool = msg_send![&self.engine, canCheckForUpdates];
            if ready {
                let _: () = msg_send![&self.engine, checkForUpdates];
            }
        }
    }
}

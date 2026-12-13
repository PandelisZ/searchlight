use crate::catalog::Entry;
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidLaunchApplicationNotification,
    NSWorkspaceDidTerminateApplicationNotification,
};
use std::path::PathBuf;

const RECENT_LIMIT: usize = 5;

#[derive(Default)]
pub struct Activity {
    recent: Vec<PathBuf>,
    running: Vec<PathBuf>,
}

fn path(app: &NSRunningApplication) -> Option<PathBuf> {
    if app.activationPolicy() != NSApplicationActivationPolicy::Regular
        || app.processIdentifier() == std::process::id() as i32
    {
        return None;
    }
    let path = PathBuf::from(app.bundleURL()?.path()?.to_string());
    if !path.extension()?.eq_ignore_ascii_case("app") {
        return None;
    }
    // macOS reports Safari's system bundle rather than its /Applications symlink.
    if path.ends_with("Applications/Safari.app") && path.starts_with("/System") {
        return Some("/Applications/Safari.app".into());
    }
    Some(path)
}

fn frontmost() -> Option<PathBuf> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|a| path(&a))
}

impl Activity {
    pub fn current() -> Self {
        let mut state = Self::default();
        state.update_running();
        state
            .recent
            .extend(state.running.iter().take(RECENT_LIMIT).cloned());
        if let Some(app) = frontmost() {
            state.record(app);
        }
        state
    }

    pub fn apply(&mut self, change: Change) -> bool {
        match change {
            Change::Activated(path) => {
                // Some apps change from accessory to regular after launch.
                let opened = !self.running.contains(&path) && self.update_running();
                self.record(path) || opened
            }
            Change::Running => self.update_running(),
        }
    }

    fn update_running(&mut self) -> bool {
        let mut apps: Vec<_> = NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter_map(|app| {
                let path = path(&app)?;
                let date = app.launchDate().map_or(0., |d| d.timeIntervalSince1970());
                Some((date, path))
            })
            .collect();
        apps.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut running = Vec::new();
        for (_, app) in apps {
            if !running.contains(&app) {
                running.push(app);
            }
        }
        if self.running == running {
            return false;
        }
        self.running = running;
        true
    }

    pub fn record(&mut self, app: PathBuf) -> bool {
        if self.recent.first() == Some(&app) {
            return false;
        }
        self.recent.retain(|p| p != &app);
        self.recent.insert(0, app);
        self.recent.truncate(RECENT_LIMIT);
        true
    }

    pub fn extra_apps(&self) -> Vec<PathBuf> {
        let mut extra = Vec::new();
        for app in self.recent.iter().chain(&self.running) {
            if !app.starts_with("/Applications") && !extra.contains(app) {
                extra.push(app.clone());
            }
        }
        extra.sort_unstable();
        extra
    }

    pub fn running(&self, app: &Entry) -> bool {
        app.url.is_none() && self.running.contains(&app.path)
    }

    pub fn recent(&self, app: &Entry) -> bool {
        app.url.is_none() && self.recent.contains(&app.path)
    }

    pub fn search(
        &self,
        apps: &[Entry],
        query: &str,
        aliases: &crate::aliases::Aliases,
    ) -> Vec<usize> {
        let mut hits = if query.trim().is_empty() {
            crate::catalog::search(apps, query)
        } else {
            crate::catalog::search_with_aliases(apps, query, aliases)
        };
        let q = query.trim();
        if !q.is_empty() && !q.eq_ignore_ascii_case("app") && !q.eq_ignore_ascii_case("apps") {
            return hits;
        }
        // Stable sorting leaves the rest of the alphabetical catalog in order.
        hits.sort_by_cached_key(|&id| {
            let app = &apps[id];
            self.recent
                .iter()
                .chain(&self.running)
                .position(|path| path == &app.path)
                .unwrap_or(usize::MAX)
        });
        hits
    }
}

pub enum Change {
    Activated(PathBuf),
    Running,
}

pub fn observe() -> async_channel::Receiver<Change> {
    let (tx, rx) = async_channel::unbounded();
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // The center copies each block for the lifetime of the launcher. Only send
    // events here. GPUI owns the list and processes them on the next run loop.
    unsafe {
        for (name, activation) in [
            (NSWorkspaceDidActivateApplicationNotification, true),
            (NSWorkspaceDidLaunchApplicationNotification, false),
            (NSWorkspaceDidTerminateApplicationNotification, false),
        ] {
            let tx = tx.clone();
            let handler = block2::RcBlock::new(
                move |_: std::ptr::NonNull<objc2_foundation::NSNotification>| {
                    let event = if activation {
                        let Some(app) = frontmost() else { return };
                        Change::Activated(app)
                    } else {
                        Change::Running
                    };
                    let _ = tx.try_send(event);
                },
            );
            let _observer =
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &handler);
        }
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_then_all_other_running_then_alphabetical() {
        let apps =
            ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K"].map(|s| Entry::new(s.into()));
        let mut state = Activity {
            running: ["H", "D", "K", "J", "C", "E", "B"]
                .map(PathBuf::from)
                .to_vec(),
            ..Default::default()
        };
        for name in ["A", "F", "D", "B", "G", "C", "F"] {
            state.record(name.into());
        }
        assert!(!state.record("F".into()));
        let expected = [5, 2, 6, 1, 3, 7, 10, 9, 4, 0, 8];
        assert_eq!(state.search(&apps, "", &Default::default()), expected);
        assert_eq!(state.search(&apps, "Apps ", &Default::default()), expected);
        assert!(state.running(&apps[2]) && state.recent(&apps[2]));
        state
            .running
            .retain(|p| p != &apps[2].path && p != &apps[7].path);
        assert!(state.recent(&apps[2]) && !state.running(&apps[2]));
        assert_eq!(
            state.search(&apps, " ", &Default::default()),
            [5, 2, 6, 1, 3, 10, 9, 4, 0, 7, 8]
        );
    }

    #[test]
    fn exact_matches_beat_recent_apps_and_links_have_no_app_status() {
        let mut state = Activity::default();
        let host = Entry::new("Code Editor.app".into());
        state.running.push(host.path.clone());
        state.record(host.path.clone());
        let thread = host.link(
            "Code review".into(),
            "Codex thread".into(),
            "codex://threads/demo".into(),
        );
        assert!(!state.recent(&thread) && !state.running(&thread));
        let entries = [Entry::new("Code.app".into()), host, thread];
        assert_eq!(state.search(&entries, "", &Default::default()), [1, 0]);
        assert_eq!(state.search(&entries, "code", &Default::default())[0], 0);
        assert_eq!(
            state.search(&entries, "thread code", &Default::default()),
            [2]
        );
    }

    #[test]
    fn external_apps_are_unique_and_drop_out_when_no_longer_recent_or_running() {
        let mut state = Activity::default();
        let external = PathBuf::from("/System/Applications/Notes.app");
        state.running.push(external.clone());
        state.record(external.clone());
        state.record("/Applications/Editor.app".into());
        assert_eq!(state.extra_apps(), std::slice::from_ref(&external));
        state.running.clear();
        assert_eq!(state.extra_apps(), [external]);
        for app in ["A", "B", "C", "D"] {
            state.record(format!("/Applications/{app}.app").into());
        }
        assert!(state.extra_apps().is_empty());
    }
}

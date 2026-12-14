mod aliases;
mod app_menu;
mod glass;
use glass::Theme;
mod index;
mod login;
mod recent;
mod settings;
mod status;
mod updates;
use settings::Prefs;
use status::Command;
mod catalog;
mod content;
mod input;
mod projects;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use gpui::prelude::*;
use gpui::*;

struct ThreadView {
    catalog: index::Snapshot,
    polling: Option<Task<()>>,
    loading: bool,
}

struct FilesView {
    thread: Option<String>,
    label: String,
    previous: usize,
    live: bool,
}

struct Launcher {
    aliases: aliases::Aliases,
    alias_editor: Option<app_menu::Editor>,
    files: Option<FilesView>,
    file_field: Entity<input::TextInput>,
    threads: Option<ThreadView>,
    other_field: Entity<input::TextInput>,
    icons: glass::Artwork,
    field: Entity<input::TextInput>,
    lens: std::sync::Arc<Image>,
    apps: index::Snapshot,
    query: SharedString,
    hits: Vec<usize>,
    content_index: Option<std::sync::Arc<content::Index>>,
    content_search: Option<Task<()>>,
    metadata_count: usize,
    selected: usize,
    activity: recent::Activity,
    running_count: usize,
    scroll: UniformListScrollHandle,
    error: Option<String>,
    loading: bool,
    shortcut: bool,
    prefs: Prefs,
    manager: Option<GlobalHotKeyManager>,
    panel: bool,
    login: login::State,
    updater: Option<updates::Updater>,
    panel_focus: FocusHandle,
    cursor: usize,
    status: Option<String>,
    epoch: usize,
    requests: index::Requests,
}
impl Launcher {
    fn empty_message(&self) -> &'static str {
        if self.files.is_some() || self.threads.is_some() {
            if !self.prefs.agents {
                return "Agent search is off. Press ⌘J to enable it.";
            }
            if !self.prefs.codex && !self.prefs.claude {
                return "Enable Codex or Claude in Settings.";
            }
        }
        if self.threads.is_none() {
            let q = self.query.trim().to_lowercase();
            if let Some(("content", term)) = catalog::split_scope(&q, self.files.is_some()) {
                if !self.prefs.search_contents() {
                    return "Enable agent search, file history and file contents in Settings.";
                }
                if term.is_empty() {
                    return "Type a word to find it inside local files.";
                }
                if self.content_index.is_none() {
                    return "Indexing file contents…";
                }
            }
        }
        if self.content_search.is_some() {
            return "Searching file contents…";
        }
        if self.files.is_some() {
            if !self.prefs.files {
                "Enable files and artifacts in Settings."
            } else if self.loading {
                "Indexing file history…"
            } else if self.prefs.search_contents() && self.content_index.is_none() {
                "Indexing file contents…"
            } else if self.query.trim().is_empty() {
                "No files found. Press Esc to return."
            } else {
                "No matching files or artifacts."
            }
        } else if let Some(view) = &self.threads {
            if view.loading {
                "Checking running threads…"
            } else if self.apps.is_empty() {
                "No running threads. Press Tab to return to search."
            } else {
                "No running threads match this search."
            }
        } else if self.loading && self.apps.is_empty() {
            "Indexing applications…"
        } else if self.loading {
            "Indexing file history…"
        } else {
            "No matches. Try app, project, thread or file."
        }
    }

    fn navigation(&self, t: Theme, scoped: bool, cx: &mut Context<Self>) -> Div {
        let live = self.threads.is_some();
        let row = div().flex().items_center().gap_4();
        let button = |id: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .hover(|d| d.text_color(t.ink))
        };
        let current = |d: Div| d.font_weight(FontWeight::SEMIBOLD).text_color(t.ink);
        if let Some(view) = &self.files {
            let label = if self.prefs.agents
                && self.prefs.files
                && view.thread.as_ref().is_none_or(|s| {
                    if s.starts_with("codex:") {
                        self.prefs.codex
                    } else {
                        self.prefs.claude
                    }
                }) {
                view.label.clone()
            } else {
                "Files".to_string()
            };
            return row.child(
                button("back")
                    .child(cap("esc", t))
                    .child("Back")
                    .child(current(div()).max_w(px(320.)).truncate().child(label))
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_files(w, cx))),
            );
        }
        let search = if live {
            "Search"
        } else if self.query.trim().is_empty() {
            "Applications"
        } else {
            "Results"
        };
        row.child(
            button("switch-view")
                .aria_label(if live {
                    "Tab to return to search"
                } else {
                    "Tab to show running threads"
                })
                .child(div().when(!live, current).child(search))
                .child(cap("⇥ Tab", t))
                .child(div().when(live, current).child("Running threads"))
                .on_click(cx.listener(|this, _, w, cx| this.toggle_threads(w, cx))),
        )
        .when(self.prefs.agents && self.prefs.files, |d| {
            d.child(
                button("files")
                    .child(cap("⌘F", t))
                    .child(if scoped { "Thread files" } else { "Files" })
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_files(w, cx))),
            )
        })
    }

    fn toggle_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.epoch += 1;
        if let Some(view) = self.files.take() {
            std::mem::swap(&mut self.field, &mut self.file_field);
            self.file_field.update(cx, |f, cx| f.reset(w, cx));
            if view.live {
                self.toggle_threads(w, cx);
            } else {
                self.refresh(cx);
                self.selected = view.previous.min(self.hits.len().saturating_sub(1));
                if !self.hits.is_empty() {
                    self.scroll
                        .scroll_to_item(self.selected, ScrollStrategy::Nearest);
                }
            }
        } else {
            let selected = self.hits.get(self.selected).map(|&i| &self.apps[i]);
            let thread = selected.and_then(|e| e.thread()).map(str::to_owned);
            let label = selected
                .filter(|_| thread.is_some())
                .map(|e| {
                    if e.resource.is_some() {
                        e.detail
                            .split_once(" · ")
                            .map(|(_, s)| s)
                            .unwrap_or("Thread")
                            .to_owned()
                    } else {
                        e.name.clone()
                    }
                })
                .unwrap_or_else(|| "All files and artifacts".into());
            let live = self.threads.is_some();
            let previous = self.selected;
            if live {
                self.toggle_threads(w, cx);
            }
            self.files = Some(FilesView {
                thread,
                label,
                previous,
                live,
            });
            std::mem::swap(&mut self.field, &mut self.file_field);
            self.refresh(cx);
        }
        w.focus(&self.field.focus_handle(cx), cx);
    }

    fn toggle_threads(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.field, &mut self.other_field);
        w.focus(&self.field.focus_handle(cx), cx);
        self.epoch += 1;
        if let Some(view) = self.threads.take() {
            self.apps = view.catalog;
            self.refresh(cx);
        } else {
            self.threads = Some(ThreadView {
                catalog: std::mem::take(&mut self.apps),
                polling: None,
                loading: true,
            });
            self.poll_threads(cx);
        }
    }

    fn poll_threads(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &mut self.threads else {
            return;
        };
        view.polling = None;
        let prefs = self.prefs.sources();
        view.loading = prefs.codex || prefs.claude;
        self.apps = Default::default();
        self.refresh(cx);
        if !(prefs.codex || prefs.claude) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some(catalog)) = this.read_with(cx, |this, _| {
                    this.threads.as_ref().map(|v| v.catalog.clone())
                }) else {
                    break;
                };
                let rows = cx
                    .background_executor()
                    .spawn(async move { projects::running::scan(&catalog, prefs) })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        let Some(view) = &mut this.threads else {
                            return;
                        };
                        let initial = std::mem::take(&mut view.loading);
                        if initial || !index::same(&this.apps, &rows) {
                            this.replace_results(rows.into(), cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
            }
        });
        self.threads.as_mut().unwrap().polling = Some(task);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.content_search = None;
        self.query = self.field.read(cx).content.clone();
        let visible = if self.prefs.agents {
            &self.apps[..]
        } else {
            &self.apps[..self.apps.partition_point(|app| app.url.is_none())]
        };
        self.hits = if let Some(view) = &self.files {
            catalog::search_files(visible, &self.query, view.thread.as_deref())
        } else if self.threads.is_some() && self.query.trim().is_empty() {
            (0..visible.len()).collect()
        } else {
            self.activity.search(visible, &self.query, &self.aliases)
        };
        self.hits.retain(|&i| self.prefs.includes(&visible[i]));
        self.metadata_count = self.hits.len();
        self.running_count = self
            .hits
            .iter()
            .filter(|&&id| self.activity.running(&visible[id]))
            .count();
        self.selected = 0;
        self.error = None;
        if !self.hits.is_empty() {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.search_contents(cx);
        cx.notify();
    }
    fn search_contents(&mut self, cx: &mut Context<Self>) {
        // Dropping the GPUI task cancels delivery of a previous query. Keep
        // name/alias results immediately available and preserve their selection.
        self.content_search = None;
        self.hits.truncate(self.metadata_count);
        self.selected = self.selected.min(self.hits.len().saturating_sub(1));
        let Some(index) = &self.content_index else {
            return;
        };
        let prefs = self.prefs;
        if self.threads.is_some()
            || !prefs.search_contents()
            || self.query.trim().is_empty()
            || index.len() == 0
        {
            return;
        }
        let index = index.clone();
        let entries = self.apps.clone();
        let query = self.query.clone();
        let files = self.files.is_some();
        let thread = self.files.as_ref().and_then(|v| v.thread.clone());
        self.content_search = Some(cx.spawn(async move |this, cx| {
            let matches = cx
                .background_executor()
                .spawn(
                    async move { index.search(&entries, &query, thread.as_deref(), files, prefs) },
                )
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.hits.is_empty() && !matches.is_empty() {
                    view.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                view.hits.extend(matches);
                view.content_search = None;
                cx.notify();
            });
        }));
    }
    fn index(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.search_contents() {
            self.content_index = None;
            self.content_search = None;
        }
        if self
            .requests
            .send(index::Request {
                prefs: self.prefs,
                extra: self.aliases.extra_apps(self.activity.extra_apps()),
            })
            .is_err()
        {
            self.error = Some("Indexer unavailable".into());
            cx.notify();
        }
    }
    fn activity_changed(&mut self, change: recent::Change, cx: &mut Context<Self>) {
        let extra = self.activity.extra_apps();
        if !self.activity.apply(change) {
            return;
        }
        if extra != self.activity.extra_apps() {
            self.index(cx);
        }
        if self.threads.is_none() {
            self.replace_results(self.apps.clone(), cx);
        }
    }
    fn apply_index(&mut self, update: index::Update, cx: &mut Context<Self>) {
        self.loading = !update.complete;
        let apps = update.entries;
        if let Some(view) = &mut self.threads {
            view.catalog = apps;
            return;
        }
        // Icon-only updates must not disturb the user's scroll or selection.
        if apps.len() == self.apps.len()
            && apps.iter().zip(self.apps.iter()).all(|(a, b)| {
                a.path == b.path
                    && a.url == b.url
                    && a.name == b.name
                    && a.detail == b.detail
                    && a.resource == b.resource
            })
        {
            self.apps = apps;
            cx.notify();
            return;
        }
        self.replace_results(apps, cx);
    }
    fn replace_results(&mut self, apps: index::Snapshot, cx: &mut Context<Self>) {
        let selected = self.hits.get(self.selected).map(|&id| {
            (
                self.apps[id].path.clone(),
                self.apps[id].url.clone(),
                self.apps[id].thread().map(str::to_owned),
            )
        });
        // Follow a newly discovered best match when the default row is active.
        let follow_first = self.selected == 0
            && self.files.is_none()
            && self.threads.is_none()
            && !self.query.trim().is_empty();
        self.apps = apps;
        self.refresh(cx);
        if !follow_first
            && let Some((path, url, thread)) = selected
            && let Some(i) = self.hits.iter().position(|&id| {
                self.apps[id].path == path
                    && self.apps[id].url == url
                    && self.apps[id].thread() == thread.as_deref()
            })
        {
            self.selected = i;
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }
    fn show_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.alias_editor = None;
        if self.panel {
            self.toggle_panel(w, cx)
        }
        if self.files.is_some() {
            self.toggle_files(w, cx);
        }
        if self.threads.is_some() {
            self.toggle_threads(w, cx);
        }
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.show_search(w, cx);
        self.other_field.update(cx, |f, cx| f.reset(w, cx));
        self.field.update(cx, |f, cx| f.reset(w, cx));
        if self
            .updater
            .as_ref()
            .is_some_and(updates::Updater::in_progress)
        {
            // Hiding NSApplication here also hides the native update dialog.
            glass::order_out(w);
        } else {
            cx.hide();
        }
    }
    fn check_updates(&self, cx: &mut Context<Self>) {
        if let Some(updater) = &self.updater {
            cx.activate(true);
            updater.check();
        } else {
            cx.open_url(updates::RELEASES);
        }
    }
    fn launch(&mut self, i: usize, parent: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(&id) = self.hits.get(i) {
            let entry = &self.apps[id];
            let parent = parent && entry.resource.is_some();
            let opened = if parent {
                entry.thread().is_some_and(catalog::Entry::open_link)
            } else {
                entry.open()
            };
            if opened {
                if entry.resource.is_none() || parent {
                    self.activity_changed(
                        recent::Change::Activated(self.apps[id].path.clone()),
                        cx,
                    );
                }
                self.dismiss(w, cx)
            } else {
                self.error = Some(if parent {
                    "Thread unavailable".into()
                } else if entry.resource.is_some() {
                    "File or link unavailable".into()
                } else {
                    format!("Couldn’t open {}", entry.name)
                });
                cx.notify()
            }
        }
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.alias_editor.is_some() {
            match e.keystroke.key.as_str() {
                "escape" => self.close_aliases(w, cx),
                "enter" if !e.is_held => self.save_aliases(w, cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if e.keystroke.modifiers.platform && e.keystroke.key == "," {
            return self.toggle_panel(w, cx);
        }
        if e.keystroke.modifiers.platform && e.keystroke.key == "j" {
            if !e.is_held {
                self.toggle_agents(cx)
            }
            return;
        }
        if self.panel {
            return self.panel_key(e, w, cx);
        }
        if (e.keystroke.modifiers.platform && e.keystroke.key == "f")
            || (self.files.is_some() && e.keystroke.key == "escape")
        {
            if !e.is_held {
                self.toggle_files(w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if e.keystroke.key == "tab"
            && !e.keystroke.modifiers.platform
            && !e.keystroke.modifiers.alt
            && !e.keystroke.modifiers.control
        {
            if !e.is_held {
                let from_live = self.files.as_ref().is_some_and(|v| v.live);
                if self.files.is_some() {
                    self.toggle_files(w, cx);
                }
                if !from_live {
                    self.toggle_threads(w, cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        let n = self.hits.len();
        match e.keystroke.key.as_str() {
            "escape" => return self.dismiss(w, cx),
            "enter"
                if e.keystroke.modifiers.platform
                    && self
                        .hits
                        .get(self.selected)
                        .is_some_and(|&id| self.apps[id].url.is_none()) =>
            {
                if !e.is_held {
                    self.app_menu(self.selected, None, w, cx);
                }
                cx.stop_propagation();
                return;
            }
            "enter" => return self.launch(self.selected, e.keystroke.modifiers.platform, w, cx),
            "down" if n > 0 => self.selected = (self.selected + 1) % n,
            "up" if n > 0 => self.selected = (self.selected + n - 1) % n,
            "r" if e.keystroke.modifiers.platform => {
                if self.threads.is_some() {
                    self.poll_threads(cx);
                } else {
                    self.index(cx);
                }
                return;
            }
            _ => return,
        }
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }
}
fn magnifier(color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let origin = bounds.origin;
            w.paint_quad(
                outline(
                    Bounds::new(origin, size(px(17.), px(17.))),
                    color,
                    BorderStyle::Solid,
                )
                .corner_radii(px(8.5))
                .border_widths(px(2.)),
            );
            let mut handle = PathBuilder::stroke(px(2.5));
            handle.move_to(origin + point(px(14.), px(14.)));
            handle.line_to(origin + point(px(21.), px(21.)));
            if let Ok(path) = handle.build() {
                w.paint_path(path, color);
            }
        },
    )
    .size(px(22.))
    .flex_none()
}
fn progress(id: usize, color: Rgba, motion: bool) -> AnyElement {
    let ring = move |phase: f32| {
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let mut path = PathBuilder::stroke(px(1.5));
                for j in 0..=24 {
                    let angle = std::f32::consts::TAU * (phase + j as f32 / 32.);
                    let p = bounds.center() + point(px(5. * angle.cos()), px(5. * angle.sin()));
                    if j == 0 {
                        path.move_to(p)
                    } else {
                        path.line_to(p)
                    }
                }
                if let Ok(path) = path.build() {
                    w.paint_path(path, color);
                }
            },
        )
        .size(px(13.))
        .flex_none()
    };
    if motion {
        div()
            .with_animation(
                ("thread", id),
                Animation::new(std::time::Duration::from_millis(1100)).repeat(),
                move |d, phase| d.child(ring(phase)),
            )
            .into_any_element()
    } else {
        ring(0.).into_any_element()
    }
}

fn cap(s: &'static str, t: Theme) -> Div {
    div()
        .rounded(px(6.))
        .bg(t.subtle)
        .border_1()
        .border_color(t.line)
        .px(px(6.))
        .text_size(px(12.))
        .text_color(t.secondary)
        .child(s)
}
impl Render for Launcher {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.hits.len();
        let live = self.threads.is_some();
        let t = Theme::new();
        let rule = t.line;
        let muted = t.ink.opacity(0.74);
        let selected = self.hits.get(self.selected).map(|&id| &self.apps[id]);
        let selected_file = selected.and_then(|e| e.resource.as_deref());
        let app_actions = self.error.is_none()
            && self.shortcut
            && selected.is_some_and(|entry| entry.url.is_none());
        let can_jump = selected_file.is_some_and(|f| f.thread.is_some());
        let reveal = selected_file.is_some_and(|f| f.local.is_some());
        let selected_running = self
            .hits
            .get(self.selected)
            .is_some_and(|&id| self.activity.running(&self.apps[id]));
        let shell = div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(t.ink)
            .border_1()
            .border_color(t.line)
            .rounded(px(glass::RADIUS))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .child(self.icons.begin());
        let content = if let Some(editor) = &self.alias_editor {
            self.render_aliases(editor, t, cx)
        } else if self.panel {
            self.settings(t, cx)
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_5()
                        .h(px(72.))
                        .border_b_1()
                        .border_color(rule)
                        .child(magnifier(t.secondary))
                        .child(self.field.clone())
                        .child(
                            div()
                                .id("settings")
                                .role(Role::Button)
                                .aria_label("Searchlight settings")
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(13.))
                                .rounded(px(16.))
                                .px_3()
                                .py_1()
                                .bg(t.subtle)
                                .hover(|d| d.bg(t.hover))
                                .child("Settings")
                                .child(div().text_color(muted).child("⌘,"))
                                .on_click(cx.listener(|this, _, w, cx| this.toggle_panel(w, cx))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .px_5()
                        .h(px(36.))
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(self.navigation(t, selected.and_then(|e| e.thread()).is_some(), cx))
                        .child(if self.files.is_some() && self.prefs.search_contents() {
                            match &self.content_index {
                                Some(index) => format!("{} indexed  ·  {count} results", index.len()),
                                None => format!("Indexing contents…  ·  {count}"),
                            }
                        } else if self.running_count > 0 {
                            format!("{} running    ·    {count} total", self.running_count)
                        } else {
                            count.to_string()
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .px_2()
                        .when(count == 0, |d| {
                            d.flex()
                                .justify_center()
                                .items_center()
                                .text_color(muted)
                                .child(self.empty_message())
                        })
                        .when(count > 0, |d| {
                            d.child(
                                uniform_list(
                                    "apps",
                                    count,
                                    cx.processor(
                                        move |this, range: std::ops::Range<usize>, _, cx| {
                                            range
                                                .map(|i| {
                                                    let app = &this.apps[this.hits[i]];
                                                    let aliases = if app.url.is_none() {
                                                        this.aliases.get(&app.path).join(", ")
                                                    } else {
                                                        String::new()
                                                    };
                                                    let active = i == this.selected;
                                                    let running = this.activity.running(app);
                                                    let recent = this.activity.recent(app);
                                                    let scoped = this.files.as_ref().is_some_and(|v| v.thread.is_some());
                                                    let mut detail = app.subtitle(recent, scoped);
                                                    if i >= this.metadata_count {
                                                        detail = format!("In file · {detail}");
                                                    }
                                                    let status = if running || live {
                                                        "Running"
                                                    } else {
                                                        ""
                                                    };
                                                    div()
                                                        .id(i)
                                                        .role(Role::Button)
                                                        .aria_label(SharedString::from(format!(
                                                            "{} {} {} {}",
                                                            app.name, detail, status, aliases
                                                        )))
                                                        .w_full()
                                                        .flex()
                                                        .items_center()
                                                        .h(px(48.))
                                                        .pl(px(18.))
                                                        .pr_3()
                                                        .gap_3()
                                                        .rounded(px(12.))
                                                        .relative()
                                                        .cursor_pointer()
                                                        .when(active, |d| {
                                                            d.bg(t.selected)
                                                                .child(
                                                                    div()
                                                                        .absolute()
                                                                        .top_0()
                                                                        .left_0()
                                                                        .size_full()
                                                                        .child(this.icons.artwork(
                                                                            this.lens.clone(),
                                                                        )),
                                                                )
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                        })
                                                        .when(!active, |d| {
                                                            d.hover(|d| d.bg(t.subtle))
                                                        })
                                                        .when(running, |d| {
                                                            d.child(
                                                                div()
                                                                    .absolute()
                                                                    .left(px(7.))
                                                                    .top(px(21.5))
                                                                    .size(px(5.))
                                                                    .rounded_full()
                                                                    .bg(t.ink.opacity(0.56)),
                                                            )
                                                        })
                                                        .child(
                                                            div()
                                                                .size(px(34.))
                                                                .flex_none()
                                                                .when_some(
                                                                    app.icon.clone(),
                                                                    |d, icon| {
                                                                        d.child(
                                                                            this.icons
                                                                                .artwork(icon),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .flex()
                                                                .flex_col()
                                                                .child(div().truncate()
                                                                    .text_color(if active { t.ink } else { t.secondary })
                                                                    .text_size(px(16.))
                                                                    .line_height(px(20.))
                                                                    .child(app.name.clone()))
                                                                .when(app.resource.is_some(), |d| {
                                                                    d.child(div().truncate()
                                                                        .font_weight(FontWeight::NORMAL)
                                                                        .text_size(px(12.))
                                                                        .line_height(px(16.))
                                                                        .text_color(muted)
                                                                        .child(detail.clone()))
                                                                }),
                                                        )
                                                        .when(!aliases.is_empty(), |d| {
                                                            d.child(div().max_w(px(142.)).truncate().text_size(px(12.))
                                                                .font_weight(FontWeight::NORMAL).rounded(px(6.)).px_2().bg(t.subtle)
                                                                .child(aliases))
                                                        })
                                                        .when(!detail.is_empty() && app.resource.is_none(), |d| {
                                                            d.child(
                                                                div()
                                                                    .max_w(px(205.))
                                                                    .truncate()
                                                                    .text_size(px(12.))
                                                                    .font_weight(FontWeight::NORMAL)
                                                                    .text_color(muted)
                                                                    .child(detail.to_owned()),
                                                            )
                                                        })
                                                        .when(live, |d| {
                                                            d.child(progress(
                                                                i,
                                                                t.secondary,
                                                                this.prefs.motion,
                                                            ))
                                                        })
                                                        .when(active, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_size(px(13.))
                                                                    .text_color(t.ink)
                                                                    .child(if reveal {
                                                                        "Reveal  ↵"
                                                                    } else if live {
                                                                        "Jump  ↵"
                                                                    } else if running {
                                                                        "Switch  ↵"
                                                                    } else {
                                                                        "Open  ↵"
                                                                    }),
                                                            )
                                                        })
                                                        .when(app.url.is_none(), |d| {
                                                            d.on_mouse_down(MouseButton::Right, cx.listener(
                                                                move |this, event: &MouseDownEvent, w, cx| {
                                                                    cx.stop_propagation();
                                                                    this.app_menu(i, Some(event.position), w, cx)
                                                                }))
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, event: &ClickEvent, w, cx| {
                                                                if event.modifiers().control && this.hits.get(i).is_some_and(|&id| this.apps[id].url.is_none()) {
                                                                    this.app_menu(i, Some(event.position()), w, cx);
                                                                    return;
                                                                }
                                                                this.launch(i, false, w, cx)
                                                            },
                                                        ))
                                                })
                                                .collect::<Vec<_>>()
                                        },
                                    ),
                                )
                                .track_scroll(&self.scroll)
                                .size_full(),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(44.))
                        .px_4()
                        .gap_2()
                        .border_t_1()
                        .border_color(rule)
                        .text_color(muted)
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .when(app_actions, |d| d.child(
                                    div().id("app-actions").role(Role::Button)
                                        .aria_label("App actions, Command Return")
                                        .flex().items_center().gap_2().cursor_pointer()
                                        .hover(|d| d.text_color(t.ink))
                                        .child(cap("⌘↵", t)).child("App actions")
                                        .on_click(cx.listener(|this, _, w, cx| this.app_menu(this.selected, None, w, cx)))
                                ))
                                .when(!app_actions, |d| d.child(self.error.clone().unwrap_or_else(|| {
                                    if can_jump {
                                        "⌘↵   Open thread".into()
                                    } else if reveal {
                                        "Reveal in Finder".into()
                                    } else if self.shortcut {
                                        format!(
                                            "Searchlight    ·    {}",
                                            self.prefs.binding.label()
                                        )
                                    } else {
                                        "Searchlight    ·    Shortcut unavailable".into()
                                    }
                                }))),
                        )
                        .child(
                            div()
                                .id("agents")
                                .role(Role::Button)
                                .aria_label(if self.prefs.agents {
                                    "Agent search on, Command J to disable"
                                } else {
                                    "Agent search off, Command J to enable"
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .h(px(27.))
                                .rounded(px(14.))
                                .px_3()
                                .border_1()
                                .border_color(t.line)
                                .when(self.prefs.agents, |d| {
                                    d.bg(t.selected)
                                        .border_color(t.ink.opacity(0.24))
                                        .text_color(t.ink)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .hover(|d| d.bg(t.ink.opacity(0.25)))
                                        .child(div().size(px(7.)).rounded_full().bg(t.ink))
                                })
                                .when(!self.prefs.agents, |d| d.hover(|d| d.bg(t.hover)))
                                .child(if self.prefs.agents {
                                    "Agent search on"
                                } else {
                                    "Agent search off"
                                })
                                .child(div().font_weight(FontWeight::NORMAL).child("⌘J"))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_agents(cx))),
                        )
                        .child(cap("↑", t))
                        .child(cap("↓", t))
                        .child("Navigate")
                        .child(cap("↵", t))
                        .child(if reveal {
                            "Reveal"
                        } else if live {
                            "Jump"
                        } else if selected_running {
                            "Switch"
                        } else {
                            "Open"
                        }),
                )
        };
        if self.prefs.motion {
            shell.child(content.with_animation(
                ("panel", self.epoch),
                Animation::new(std::time::Duration::from_millis(145)),
                |d, t| {
                    d.opacity(1. - 0.65 * (1. - t).powi(3))
                        .relative()
                        .top(px(7. * (1. - t).powi(3)))
                },
            ))
        } else {
            shell.child(content)
        }
    }
}
fn main() {
    // On macOS this selects Accessory before AppKit starts, keeping GPUI windows usable.
    let app = gpui_platform::application().with_windowing(WindowingRequest::Headless);
    let (tx, rx) = async_channel::unbounded();
    let reopen = tx.clone();
    app.on_reopen(move |_| {
        let _ = reopen.try_send(Command::Show);
    });
    app.run(move |cx| {
        let status_item = status::install(tx.clone());
        let changes = recent::observe();
        let activity = recent::Activity::current();
        input::bind(cx);
        let prefs = Prefs::load();
        let manager = GlobalHotKeyManager::new().ok();
        let shortcut = manager.as_ref().is_some_and(|m| prefs.register(m));
        let hidden = login::launched_at_login();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state == HotKeyState::Pressed {
                let _ = tx.try_send(Command::Toggle);
            }
        }));
        let bounds = Bounds::centered(None, size(px(660.), px(538.)), cx);
        let aliases = aliases::Aliases::load();
        let (contents, results) = content::start();
        let (requests, updates) = index::start(
            index::Request {
                prefs,
                extra: aliases.extra_apps(activity.extra_apps()),
            },
            contents,
        );
        let opening = cx.open_window(
            WindowOptions {
                titlebar: None,
                focus: !hidden,
                show: !hidden,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: WindowBackgroundAppearance::Blurred,
                is_resizable: false,
                kind: WindowKind::PopUp,
                ..Default::default()
            },
            move |w, cx| {
                let icons = glass::install(w);
                let field = input::create(cx, "Search apps, threads and files…");
                let file_field = input::create(cx, "Search files, contents and artifacts…");
                let other_field = input::create(cx, "Filter running threads…");
                w.focus(&field.focus_handle(cx), cx);
                cx.new(|cx: &mut Context<Launcher>| {
                    cx.observe_window_activation(w, |this, w, cx| {
                        if !w.is_window_active() {
                            this.dismiss(w, cx);
                            debug_assert!(this.field.read(cx).content.is_empty());
                        }
                    })
                    .detach();
                    for editor in [&field, &other_field, &file_field] {
                        cx.observe(editor, |this, field, cx| {
                            if this.field == field && this.query != field.read(cx).content {
                                this.refresh(cx)
                            }
                        })
                        .detach();
                    }
                    cx.spawn(async move |this, cx| {
                        while let Ok(index) = results.recv().await {
                            if this
                                .update(cx, |view, cx| {
                                    if view.prefs.search_contents()
                                        && view
                                            .content_index
                                            .as_ref()
                                            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &index))
                                    {
                                        view.content_index = Some(index);
                                        view.search_contents(cx);
                                        cx.notify();
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    cx.spawn(async move |this, cx| {
                        while let Ok(apps) = updates.recv().await {
                            if this
                                .update(cx, |view, cx| view.apply_index(apps, cx))
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    cx.spawn(async move |this, cx| {
                        while let Ok(change) = changes.recv().await {
                            if this
                                .update(cx, |view, cx| view.activity_changed(change, cx))
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    Launcher {
                        aliases,
                        alias_editor: None,
                        icons,
                        field,
                        other_field,
                        file_field,
                        files: None,
                        threads: None,
                        lens: glass::lens(),
                        apps: Default::default(),
                        query: "".into(),
                        hits: vec![],
                        content_index: None,
                        content_search: None,
                        metadata_count: 0,
                        selected: 0,
                        activity,
                        running_count: 0,
                        scroll: UniformListScrollHandle::new(),
                        error: None,
                        loading: true,
                        shortcut,
                        prefs,
                        manager,
                        panel: false,
                        login: login::State::Unavailable,
                        updater: None,
                        panel_focus: cx.focus_handle(),
                        cursor: 0,
                        status: None,
                        epoch: 0,
                        requests,
                    }
                })
            },
        );
        cx.spawn(async move |cx| {
            let _status_item = status_item;
            let handle = opening.await?;
            // Start Sparkle after GPUI has opened the launcher. Its first
            // scheduled check runs asynchronously on a later run-loop cycle.
            cx.update(|cx| {
                handle.update(cx, |view, _, cx| {
                    view.updater = updates::Updater::start();
                    cx.notify();
                })
            })?;
            if !hidden {
                cx.update(|cx| cx.activate(true));
            }
            while let Ok(command) = rx.recv().await {
                if command == Command::Quit {
                    cx.update(|cx| cx.quit());
                    break;
                }
                cx.update(|cx| {
                    handle.update(cx, |view, w, cx| {
                        if command == Command::CheckUpdates {
                            view.check_updates(cx);
                        } else if command == Command::Toggle && w.is_window_active() {
                            view.dismiss(w, cx)
                        } else {
                            cx.activate(true);
                            w.activate_window();
                            view.requests.check_apps();
                            if command == Command::Show {
                                view.show_search(w, cx);
                            } else if command == Command::Settings && !view.panel {
                                view.alias_editor = None;
                                view.toggle_panel(w, cx);
                            }
                            view.epoch += 1;
                            view.refresh(cx);
                            if view.panel {
                                w.focus(&view.panel_focus, cx)
                            } else {
                                w.focus(&view.field.focus_handle(cx), cx);
                            }
                            cx.notify();
                        }
                    })
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    });
}

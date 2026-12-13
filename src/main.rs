mod glass;
use glass::Theme;
mod index;
mod recent;
mod settings;
use settings::Prefs;
mod catalog;
mod input;
mod projects;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use gpui::prelude::*;
use gpui::*;

struct Launcher {
    field: Entity<input::TextInput>,
    lens: std::sync::Arc<RenderImage>,
    apps: index::Snapshot,
    query: SharedString,
    hits: Vec<usize>,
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
    panel_focus: FocusHandle,
    cursor: usize,
    status: Option<String>,
    epoch: usize,
    requests: std::sync::mpsc::Sender<index::Request>,
}
impl Launcher {
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.query = self.field.read(cx).content.clone();
        let visible = if self.prefs.agents {
            &self.apps[..]
        } else {
            &self.apps[..self.apps.partition_point(|app| app.url.is_none())]
        };
        self.hits = self.activity.search(visible, &self.query);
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
        cx.notify();
    }
    fn index(&mut self, cx: &mut Context<Self>) {
        if self
            .requests
            .send(index::Request {
                prefs: self.prefs,
                extra: self.activity.extra_apps(),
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
        self.replace_results(self.apps.clone(), cx);
    }
    fn apply_index(&mut self, apps: index::Snapshot, cx: &mut Context<Self>) {
        self.loading = false;
        // Icon-only updates must not disturb the user's scroll or selection.
        if apps.len() == self.apps.len()
            && apps.iter().zip(self.apps.iter()).all(|(a, b)| {
                a.path == b.path && a.url == b.url && a.name == b.name && a.detail == b.detail
            })
        {
            self.apps = apps;
            cx.notify();
            return;
        }
        self.replace_results(apps, cx);
    }
    fn replace_results(&mut self, apps: index::Snapshot, cx: &mut Context<Self>) {
        let selected = self
            .hits
            .get(self.selected)
            .map(|&id| (self.apps[id].path.clone(), self.apps[id].url.clone()));
        self.apps = apps;
        self.refresh(cx);
        if let Some((path, url)) = selected
            && let Some(i) = self
                .hits
                .iter()
                .position(|&id| self.apps[id].path == path && self.apps[id].url == url)
        {
            self.selected = i;
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.panel {
            self.toggle_panel(w, cx)
        }
        if self.shortcut {
            self.field.update(cx, |f, cx| f.reset(w, cx));
            cx.hide();
        } else {
            cx.quit()
        }
    }
    fn launch(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(&id) = self.hits.get(i) {
            if self.apps[id].open() {
                self.activity_changed(recent::Change::Activated(self.apps[id].path.clone()), cx);
                self.dismiss(w, cx)
            } else {
                self.error = Some(format!("Couldn’t open {}", self.apps[id].name));
                cx.notify()
            }
        }
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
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
        let n = self.hits.len();
        match e.keystroke.key.as_str() {
            "escape" => return self.dismiss(w, cx),
            "enter" => return self.launch(self.selected, w, cx),
            "down" if n > 0 => self.selected = (self.selected + 1) % n,
            "up" if n > 0 => self.selected = (self.selected + n - 1) % n,
            "r" if e.keystroke.modifiers.platform => return self.index(cx),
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
fn cap(s: &'static str, t: Theme) -> Div {
    div()
        .rounded(px(5.))
        .bg(t.subtle)
        .border_1()
        .border_color(t.line)
        .px(px(6.))
        .text_size(px(12.))
        .text_color(t.ink)
        .child(s)
}
impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.hits.len();
        let t = Theme::new(window.appearance());
        let rule = t.line;
        let muted = t.secondary;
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
            .on_key_down(cx.listener(Self::key));
        let content = if self.panel {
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
                                .text_size(px(14.))
                                .rounded(px(16.))
                                .px_3()
                                .py_1()
                                .bg(t.subtle)
                                .hover(|d| d.bg(t.hover))
                                .child("Settings  ⌘,")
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
                        .child(if self.query.trim().is_empty() {
                            "Applications"
                        } else {
                            "Results"
                        })
                        .child(if self.running_count > 0 {
                            format!("●  {} running    ·    {count} total", self.running_count)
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
                                .child(if self.loading && self.apps.is_empty() {
                                    "Indexing applications…"
                                } else {
                                    "No matches. Try app, project, or thread."
                                })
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
                                                    let active = i == this.selected;
                                                    let running = this.activity.running(app);
                                                    let recent = this.activity.recent(app);
                                                    let detail =
                                                        if recent { "Recent" } else { &app.detail };
                                                    let status =
                                                        if running { "Running" } else { "" };
                                                    div()
                                                        .id(i)
                                                        .role(Role::Button)
                                                        .aria_label(SharedString::from(format!(
                                                            "{} {} {}",
                                                            app.name, detail, status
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
                                                                    img(this.lens.clone())
                                                                        .absolute()
                                                                        .top_0()
                                                                        .left_0()
                                                                        .size_full()
                                                                        .object_fit(
                                                                            ObjectFit::Fill,
                                                                        ),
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
                                                                    .top(px(21.))
                                                                    .size(px(6.))
                                                                    .rounded_full()
                                                                    .bg(muted),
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
                                                                            img(icon).size_full(),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .truncate()
                                                                .text_size(px(16.))
                                                                .child(app.name.clone()),
                                                        )
                                                        .when(!detail.is_empty(), |d| {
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
                                                        .when(active, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_size(px(13.))
                                                                    .text_color(muted)
                                                                    .child(if running {
                                                                        "Switch  ↵"
                                                                    } else {
                                                                        "Open  ↵"
                                                                    }),
                                                            )
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, w, cx| {
                                                                this.launch(i, w, cx)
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
                                .child(self.error.clone().unwrap_or_else(|| {
                                    if self.shortcut {
                                        format!(
                                            "Searchlight    ·    {}",
                                            self.prefs.binding.label()
                                        )
                                    } else {
                                        "Searchlight    ·    Shortcut unavailable".into()
                                    }
                                })),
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
                        .child(if selected_running { "Switch" } else { "Open" }),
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
    gpui_platform::application().run(|cx| {
        let changes = recent::observe();
        let activity = recent::Activity::current();
        input::bind(cx);
        let prefs = Prefs::load();
        let manager = GlobalHotKeyManager::new().ok();
        let shortcut = manager.as_ref().is_some_and(|m| prefs.register(m));
        let (tx, rx) = async_channel::bounded(1);
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state == HotKeyState::Pressed {
                let _ = tx.try_send(());
            }
        }));
        let bounds = Bounds::centered(None, size(px(660.), px(538.)), cx);
        let (requests, updates) = index::start(index::Request {
            prefs,
            extra: activity.extra_apps(),
        });
        let opening = cx.open_window(
            WindowOptions {
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: WindowBackgroundAppearance::Blurred,
                is_resizable: false,
                kind: WindowKind::PopUp,
                ..Default::default()
            },
            move |w, cx| {
                glass::install(w);
                let field = input::create(cx);
                w.focus(&field.focus_handle(cx), cx);
                cx.new(|cx: &mut Context<Launcher>| {
                    cx.observe_window_activation(w, |this, w, cx| {
                        if !w.is_window_active() {
                            this.dismiss(w, cx);
                            debug_assert!(this.field.read(cx).content.is_empty() || !this.shortcut);
                        }
                    })
                    .detach();
                    cx.observe(&field, |this, field, cx| {
                        if this.query != field.read(cx).content {
                            this.refresh(cx)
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
                        field,
                        lens: glass::lens(),
                        apps: Default::default(),
                        query: "".into(),
                        hits: vec![],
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
            let handle = opening.await?;
            cx.update(|cx| cx.activate(true));
            while rx.recv().await.is_ok() {
                cx.update(|cx| {
                    handle.update(cx, |view, w, cx| {
                        if w.is_window_active() {
                            view.dismiss(w, cx)
                        } else {
                            cx.activate(true);
                            w.activate_window();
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

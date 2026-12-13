use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub enum Binding {
    #[default]
    Option,
    Command,
    Control,
    ShiftCommand,
}
impl Binding {
    fn hotkey(self) -> HotKey {
        HotKey::new(
            Some(match self {
                Self::Option => Modifiers::ALT,
                Self::Command => Modifiers::SUPER,
                Self::Control => Modifiers::CONTROL,
                Self::ShiftCommand => Modifiers::SHIFT | Modifiers::SUPER,
            }),
            Code::Space,
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Option => "⌥ Space",
            Self::Command => "⌘ Space",
            Self::Control => "⌃ Space",
            Self::ShiftCommand => "⇧⌘ Space",
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub binding: Binding,
    pub agents: bool,
    pub codex: bool,
    pub claude: bool,
    pub motion: bool,
    pub files: bool,
    pub contents: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            binding: Binding::Option,
            agents: true,
            codex: true,
            claude: true,
            motion: true,
            files: true,
            contents: true,
        }
    }
}
impl Prefs {
    pub fn search_contents(self) -> bool {
        self.agents && self.files && self.contents && (self.codex || self.claude)
    }
    pub fn includes(self, entry: &catalog::Entry) -> bool {
        (self.files || entry.resource.is_none())
            && (self.codex || !entry.detail.starts_with("Codex "))
            && (self.claude || !entry.detail.starts_with("Claude "))
    }
    pub fn sources(self) -> Self {
        Self {
            codex: self.agents && self.codex,
            claude: self.agents && self.claude,
            ..self
        }
    }
    fn path() -> PathBuf {
        std::env::home_dir()
            .unwrap()
            .join("Library/Application Support/Searchlight/settings.json")
    }
    pub fn load() -> Self {
        fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    fn save(&self) -> std::io::Result<()> {
        let file = Self::path();
        fs::create_dir_all(file.parent().unwrap())?;
        let tmp = file.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, file)
    }
    pub fn register(&self, m: &GlobalHotKeyManager) -> bool {
        m.register(self.binding.hotkey()).is_ok()
    }
}
const KEYS: [Binding; 4] = [
    Binding::Option,
    Binding::Command,
    Binding::Control,
    Binding::ShiftCommand,
];
const LOGIN: usize = 9;
const AUTOMATIC: usize = LOGIN + 1;
const CHECK: usize = AUTOMATIC + 1;
const SPOTLIGHT_LINK: usize = CHECK + 1;
const KEYBOARD_LINK: usize = SPOTLIGHT_LINK + 1;
const DONE: usize = KEYBOARD_LINK + 1;
const AGENTS: usize = DONE + 1;
const CONTROL_COUNT: usize = AGENTS + 1;
const SPOTLIGHT: &str = "x-apple.systempreferences:com.apple.Keyboard-Settings.extension?Spotlight";
const KEYBOARD: &str = "x-apple.systempreferences:com.apple.Keyboard-Settings.extension";

impl Launcher {
    pub fn toggle_agents(&mut self, cx: &mut Context<Self>) {
        let next = Prefs {
            agents: !self.prefs.agents,
            ..self.prefs
        };
        if next.save().is_err() {
            self.error = Some("Could not save agent search preference".into());
            self.status = self.error.clone();
        } else {
            self.prefs = next;
            self.status = None;
            if self.threads.is_some() {
                self.poll_threads(cx);
            } else {
                self.refresh(cx);
            }
            self.index(cx);
        }
        cx.notify();
    }
    pub fn toggle_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.panel = !self.panel;
        self.status = None;
        self.cursor = 0;
        self.epoch += 1;
        if self.panel {
            self.login = login::State::read();
            w.focus(&self.panel_focus, cx)
        } else {
            w.focus(&self.field.focus_handle(cx), cx)
        }
        cx.notify()
    }
    fn choose(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.cursor = i;
        if i == AGENTS {
            return self.toggle_agents(cx);
        }
        let mut next = self.prefs;
        match i {
            0..=3 => next.binding = KEYS[i],
            4 => next.codex = !next.codex,
            5 => next.claude = !next.claude,
            6 => next.files = !next.files,
            7 => next.contents = !next.contents,
            8 => next.motion = !next.motion,
            LOGIN => {
                self.status = Some(self.login.toggle());
                cx.notify();
                return;
            }
            AUTOMATIC => {
                if let Some(updater) = &self.updater {
                    updater.set_automatic(!updater.automatic());
                    self.status = Some(
                        if updater.automatic() {
                            "Checks daily and installs verified updates when you quit."
                        } else {
                            "Automatic updates off. Use Check now to update manually."
                        }
                        .into(),
                    );
                } else {
                    self.status = Some("Automatic updates require a signed release build.".into());
                }
                cx.notify();
                return;
            }
            CHECK => {
                self.check_updates(cx);
                return;
            }
            SPOTLIGHT_LINK | KEYBOARD_LINK => {
                cx.open_url(if i == SPOTLIGHT_LINK {
                    SPOTLIGHT
                } else {
                    KEYBOARD
                });
                return;
            }
            _ => return self.toggle_panel(w, cx),
        }
        let change = i < 4 && (!self.shortcut || next.binding != self.prefs.binding);
        if change && !self.manager.as_ref().is_some_and(|m| next.register(m)) {
            self.status = Some("Shortcut unavailable. Free it in macOS or choose another.".into());
            cx.notify();
            return;
        }
        if next.save().is_err() {
            if change && let Some(m) = &self.manager {
                let _ = m.unregister(next.binding.hotkey());
            }
            self.status = Some("Could not save preferences.".into());
            cx.notify();
            return;
        }
        if change {
            if self.shortcut
                && let Some(m) = &self.manager
            {
                let _ = m.unregister(self.prefs.binding.hotkey());
            }
            self.shortcut = true;
        }
        self.prefs = next;
        self.status = Some("Settings saved".into());
        if matches!(i, 4..=7) {
            if self.threads.is_some() {
                self.poll_threads(cx);
            } else {
                self.refresh(cx);
            }
            self.index(cx)
        }
        cx.notify();
    }
    pub fn panel_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => return self.toggle_panel(w, cx),
            "left" | "up" => self.cursor = (self.cursor + CONTROL_COUNT - 1) % CONTROL_COUNT,
            "tab" if e.keystroke.modifiers.shift => {
                self.cursor = (self.cursor + CONTROL_COUNT - 1) % CONTROL_COUNT
            }
            "right" | "down" | "tab" => self.cursor = (self.cursor + 1) % CONTROL_COUNT,
            "enter" | "space" if !e.is_held => return self.choose(self.cursor, w, cx),
            _ => return,
        }
        cx.notify();
    }
    pub fn settings(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let button = |i: usize, label: &'static str, active: bool| {
            div()
                .id(("setting", i))
                .role(Role::Button)
                .aria_label(if i == LOGIN {
                    SharedString::from(format!("Open at login, {label}"))
                } else {
                    SharedString::from(label)
                })
                .cursor_pointer()
                .rounded_full()
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                .px_3()
                .py_1()
                .text_size(px(14.))
                .border_1()
                .border_color(if i == self.cursor { t.ink } else { t.line })
                .bg(if active { t.selected } else { t.subtle })
                .hover(|d| d.bg(t.ink.opacity(if active { 0.26 } else { 0.12 })))
                .child(label)
                .on_click(cx.listener(move |this, _, w, cx| this.choose(i, w, cx)))
        };
        let row = || div().flex().items_center().justify_between().gap_2();
        let switch = |i: usize, label: &'static str, on: bool| {
            row()
                .id(("setting", i))
                .role(Role::Switch)
                .aria_label(label)
                .aria_toggled(on.into())
                .cursor_pointer()
                .child(label)
                .child(
                    div()
                        .rounded_full()
                        .border_1()
                        .border_color(if i == self.cursor {
                            t.ink
                        } else {
                            t.ink.opacity(0.)
                        })
                        .p(px(3.))
                        .hover(|d| d.border_color(t.secondary))
                        .child(self.icons.switch(i - KEYS.len(), on, self.prefs.motion)),
                )
                .on_click(cx.listener(move |this, _, w, cx| this.choose(i, w, cx)))
        };
        let dim = t.secondary;
        div()
            .track_focus(&self.panel_focus)
            .size_full()
            .px_6()
            .py_3()
            .flex()
            .flex_col()
            .justify_between()
            .text_size(px(14.))
            .child(
                row()
                    .child(
                        div()
                            .text_size(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(button(
                        AGENTS,
                        if self.prefs.agents {
                            "●  Agent search on   ⌘J"
                        } else {
                            "Agent search off   ⌘J"
                        },
                        self.prefs.agents,
                    ))
                    .child(button(DONE, "Done   esc", false)),
            )
            .child(div().text_color(dim).child("Show or hide Searchlight"))
            .child(
                div().flex().gap_2().children(
                    KEYS.into_iter().enumerate().map(|(i, k)| {
                        button(i, k.label(), self.shortcut && self.prefs.binding == k)
                    }),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(
                        [
                            ("Codex projects and threads", self.prefs.codex),
                            ("Claude Code projects and threads", self.prefs.claude),
                            (
                                "Files and artifacts in local session history",
                                self.prefs.files,
                            ),
                            ("Search inside local files", self.prefs.contents),
                            ("Animate transitions", self.prefs.motion),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (label, on))| switch(i + KEYS.len(), label, on)),
                    )
                    .child(match self.login {
                        login::State::On | login::State::Off => {
                            switch(LOGIN, "Open at login", self.login == login::State::On)
                                .into_any_element()
                        }
                        login::State::Approval | login::State::Unavailable => row()
                            .child("Open at login")
                            .child(button(LOGIN, self.login.label(), false))
                            .into_any_element(),
                    }),
            )
            .child(
                row()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_color(dim)
                                    .child(concat!("Searchlight ", env!("CARGO_PKG_VERSION"))),
                            )
                            .child(button(
                                CHECK,
                                if self.updater.is_some() {
                                    "Check now"
                                } else {
                                    "Releases ↗"
                                },
                                false,
                            )),
                    )
                    .child(switch(
                        AUTOMATIC,
                        "Automatic updates",
                        self.updater
                            .as_ref()
                            .is_some_and(updates::Updater::automatic),
                    )),
            )
            .child(
                div()
                    .rounded(px(12.))
                    .bg(t.subtle)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Use ⌘ Space instead of Spotlight"),
                    )
                    .child(
                        div()
                            .text_color(dim)
                            .child("1. Open Keyboard → Keyboard Shortcuts → Spotlight."),
                    )
                    .child(
                        div().text_color(dim).child(
                            "2. Disable “Show Spotlight search”, then select ⌘ Space above.",
                        ),
                    )
                    .child(
                        div()
                            .mt_1()
                            .flex()
                            .gap_2()
                            .child(button(SPOTLIGHT_LINK, "Spotlight shortcuts ↗", false))
                            .child(button(KEYBOARD_LINK, "Keyboard settings ↗", false)),
                    ),
            )
            .child(div().truncate().text_color(dim).text_size(px(13.)).child(
                self.status.clone().unwrap_or_else(|| {
                    if self.shortcut {
                        "⌘ ,   Settings      ·      ⌘ R   Refresh index      ·      ⌘ Q   Quit"
                            .into()
                    } else {
                        "Shortcut unavailable. Choose another combination.".into()
                    }
                }),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{KEYS, Prefs};
    #[test]
    fn preferences_round_trip() {
        for binding in KEYS {
            let prefs = Prefs {
                binding,
                agents: false,
                codex: false,
                claude: true,
                motion: false,
                files: false,
                contents: false,
            };
            let restored: Prefs =
                serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
            assert!(
                restored.binding == binding
                    && !restored.agents
                    && !restored.codex
                    && restored.claude
                    && !restored.contents
                    && !restored.motion
            );
        }
    }
    #[test]
    fn legacy_preferences_enable_agents_and_preserve_sources() {
        let prefs: Prefs = serde_json::from_str(r#"{"codex":false,"claude":true}"#).unwrap();
        assert!(prefs.agents && !prefs.codex && prefs.claude);
        let off = Prefs {
            agents: false,
            ..prefs
        };
        assert!(!off.sources().claude && !off.sources().codex);
        assert!(
            Prefs {
                agents: true,
                ..off
            }
            .sources()
            .claude
        );
    }
    #[test]
    fn presets_are_distinct() {
        let ids = KEYS
            .map(|k| k.hotkey().id())
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(ids.len(), KEYS.len());
    }
}

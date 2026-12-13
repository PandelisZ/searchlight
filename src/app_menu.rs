use super::*;
use crate::catalog::Entry;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{NSImage, NSMenu, NSMenuItem, NSView, NSWorkspace};
use objc2_foundation::{NSObject, NSPoint, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;

pub struct Editor {
    app: Entry,
    field: Entity<input::TextInput>,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum Choice {
    Aliases,
    Open,
    Reveal,
    Copy,
}

define_class!(
    // SAFETY: A main-thread NSObject that only records the selected menu tag.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<usize>>]
    struct SearchlightMenuTarget;

    impl SearchlightMenuTarget {
        #[unsafe(method(chooseAppAction:))]
        fn choose(&self, item: &NSMenuItem) {
            self.ivars().set(Some(item.tag() as usize));
        }
    }
);

fn popup(point: NSPoint, app: &str, editing: bool, running: bool) -> Option<Choice> {
    let mtm = MainThreadMarker::new()?;
    let target = SearchlightMenuTarget::alloc(mtm).set_ivars(Cell::new(None));
    // SAFETY: NSObject's designated initializer returns a retained instance.
    let target: Retained<SearchlightMenuTarget> = unsafe { msg_send![super(target), init] };
    let menu = NSMenu::new(mtm);
    menu.addItem(&NSMenuItem::sectionHeaderWithTitle(
        &NSString::from_str(app),
        mtm,
    ));
    let choices = [
        (
            Choice::Aliases,
            if editing {
                "Edit Aliases…"
            } else {
                "Set Alias…"
            },
            "tag",
        ),
        (
            Choice::Open,
            if running { "Switch to App" } else { "Open" },
            "arrow.up.forward.app",
        ),
        (Choice::Reveal, "Show in Finder", "folder"),
        (Choice::Copy, "Copy Path", "doc.on.doc"),
    ];
    for (i, (action, label, symbol)) in choices.iter().enumerate() {
        if matches!(action, Choice::Open) {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        // SAFETY: The selector takes a single NSMenuItem. The target remains
        // alive until AppKit finishes tracking the menu and sending its action.
        let item = unsafe {
            let item = menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(label),
                Some(sel!(chooseAppAction:)),
                &NSString::from_str(""),
            );
            item.setTarget(Some(&target));
            item
        };
        item.setTag(i as isize);
        item.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                None,
            )
            .as_deref(),
        );
    }
    menu.popUpMenuPositioningItem_atLocation_inView(None, point, None);
    target.ivars().get().map(|i| choices[i].0)
}

fn screen_point(w: &Window, point: Point<Pixels>) -> Option<NSPoint> {
    let handle = HasWindowHandle::window_handle(w).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: Read the live GPUI surface on the main thread. Only its screen
    // coordinates are carried into the asynchronous menu callback.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let mut p = NSPoint::new(f32::from(point.x).into(), f32::from(point.y).into());
    if !view.isFlipped() {
        p.y = view.bounds().size.height - p.y;
    }
    Some(
        view.window()?
            .convertPointToScreen(view.convertPoint_toView(p, None)),
    )
}

impl Launcher {
    pub fn app_menu(
        &mut self,
        i: usize,
        mouse: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&id) = self.hits.get(i) else { return };
        let app = self.apps[id].clone();
        if app.url.is_some() {
            return;
        }
        self.selected = i;
        self.error = None;
        cx.notify();
        let anchor = mouse.unwrap_or_else(|| {
            let list = &self.scroll.0.borrow().base_handle;
            let bounds = list.bounds();
            let y = bounds.top() + list.offset().y + px(i as f32 * 48. + 24.);
            point(
                bounds.right() - px(162.),
                y.clamp(bounds.top(), bounds.bottom()),
            )
        });
        let Some(location) = screen_point(w, anchor) else {
            return;
        };
        let editing = !self.aliases.get(&app.path).is_empty();
        let running = self.activity.running(&app);
        // AppKit runs its own event loop while tracking. Release GPUI's window
        // borrow first and retain the app identity even if the index refreshes.
        cx.spawn_in(w, async move |this, cx| {
            let choice = popup(location, &app.name, editing, running);
            let _ = this.update_in(cx, |this, w, cx| {
                if let Some(choice) = choice {
                    this.perform(choice, app, w, cx);
                }
            });
        })
        .detach();
    }

    fn perform(&mut self, choice: Choice, app: Entry, w: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::Aliases => {
                let field = input::create(cx, "Enter aliases separated by commas");
                field.update(cx, |f, cx| {
                    f.prefill(self.aliases.get(&app.path).join(", "), w, cx)
                });
                w.focus(&field.focus_handle(cx), cx);
                self.alias_editor = Some(Editor {
                    app,
                    field,
                    error: None,
                });
                self.epoch += 1;
            }
            Choice::Open => {
                if app.open() {
                    self.activity_changed(recent::Change::Activated(app.path), cx);
                    self.dismiss(w, cx);
                } else {
                    self.error = Some(format!("Couldn’t open {}", app.name));
                }
            }
            Choice::Reveal => {
                if NSWorkspace::sharedWorkspace().selectFile_inFileViewerRootedAtPath(
                    Some(&NSString::from_str(&app.path.to_string_lossy())),
                    &NSString::from_str(""),
                ) {
                    self.dismiss(w, cx);
                } else {
                    self.error = Some("App unavailable".into());
                }
            }
            Choice::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    app.path.to_string_lossy().into_owned(),
                ));
                self.dismiss(w, cx);
            }
        }
        cx.notify();
    }

    pub fn close_aliases(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.alias_editor = None;
        self.epoch += 1;
        w.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn save_aliases(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.alias_editor else {
            return;
        };
        if let Err(message) = self
            .aliases
            .save(&editor.app.path, &editor.field.read(cx).content)
        {
            editor.error = Some(message);
            cx.notify();
            return;
        }
        self.close_aliases(w, cx);
        self.replace_results(self.apps.clone(), cx);
        self.index(cx);
    }

    pub fn render_aliases(&self, editor: &Editor, t: Theme, cx: &mut Context<Self>) -> Div {
        let app = &editor.app;
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .px_4()
                .py_2()
                .text_size(px(14.))
                .rounded_full()
                .border_1()
                .border_color(t.line)
                .hover(|d| d.bg(t.hover))
                .child(label)
        };
        let header = div()
            .flex()
            .items_center()
            .gap_4()
            .when_some(app.icon.clone(), |d, icon| {
                d.child(
                    div()
                        .size(px(60.))
                        .flex_none()
                        .child(self.icons.artwork(icon)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(24.))
                            .child(app.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(t.secondary)
                            .child(app.path.to_string_lossy().into_owned()),
                    ),
            );
        let field = div()
            .flex()
            .items_center()
            .rounded(px(14.))
            .bg(t.subtle)
            .border_1()
            .border_color(t.ink.opacity(0.55))
            .p_2()
            .child(editor.field.clone());
        let form = div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Search aliases"),
            )
            .child(field)
            .child(div().text_color(t.secondary).child(
                "Separate aliases with commas. Leave this field blank to remove all aliases.",
            ))
            .when_some(editor.error.clone(), |d, error| {
                d.child(div().font_weight(FontWeight::SEMIBOLD).child(error))
            });
        let clear = button("clear-aliases", "Clear all").on_click(cx.listener(|this, _, w, cx| {
            if let Some(editor) = &mut this.alias_editor {
                editor.error = None;
                editor.field.update(cx, |f, cx| f.reset(w, cx));
                w.focus(&editor.field.focus_handle(cx), cx);
                cx.notify();
            }
        }));
        let cancel = button("cancel-aliases", "Cancel   esc")
            .on_click(cx.listener(|this, _, w, cx| this.close_aliases(w, cx)));
        let save = button("save-aliases", "Save   ↵")
            .bg(t.selected)
            .font_weight(FontWeight::SEMIBOLD)
            .on_click(cx.listener(|this, _, w, cx| this.save_aliases(w, cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .p_6()
            .gap_4()
            .text_size(px(14.))
            .child(header)
            .child(div().h(px(1.)).bg(t.line))
            .child(form)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!self.aliases.get(&app.path).is_empty(), |d| d.child(clear))
                    .child(div().flex_1())
                    .child(cancel)
                    .child(save),
            )
    }
}

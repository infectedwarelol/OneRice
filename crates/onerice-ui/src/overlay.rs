use crate::navigation;
use gtk4::glib::{self, WeakRef};
use gtk4::prelude::*;
use gtk4::{Align, Application, ApplicationWindow, GestureClick, Orientation, Widget};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    Center,
    Top,
    Side,
    At { x: i32, y: i32 },
}

struct OpenPanel {
    id: &'static str,
    layer: gtk4::Overlay,
    panel: Widget,
    previous_focus: WeakRef<Widget>,
}

pub struct Overlay {
    pub window: ApplicationWindow,
    stage: gtk4::Overlay,
    open: RefCell<Vec<OpenPanel>>,
}

pub fn cover_screen(window: &ApplicationWindow, layer: Layer) {
    if gtk4_layer_shell::is_supported() {
        window.init_layer_shell();
        window.set_namespace(Some("onerice"));
        window.set_layer(layer);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
    } else {
        window.fullscreen();
    }
}

impl Overlay {
    pub fn new(application: &Application) -> Rc<Self> {
        let window = ApplicationWindow::new(application);
        window.set_title(Some("OneRice panels"));
        window.add_css_class("onerice");
        window.add_css_class("panels");
        cover_screen(&window, Layer::Overlay);
        let stage = gtk4::Overlay::new();
        stage.set_child(Some(&gtk4::Box::new(Orientation::Vertical, 0)));
        window.set_child(Some(&stage));
        Rc::new(Self {
            window,
            stage,
            open: RefCell::new(Vec::new()),
        })
    }

    pub fn is_open(&self) -> bool {
        !self.open.borrow().is_empty()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.open.borrow().iter().any(|panel| panel.id == id)
    }

    pub fn top(&self) -> Option<Widget> {
        self.open.borrow().last().map(|panel| panel.panel.clone())
    }

    pub fn open(
        self: &Rc<Self>,
        id: &'static str,
        content: &impl IsA<Widget>,
        placement: Placement,
    ) {
        if self.contains(id) {
            return;
        }
        let previous_focus = WeakRef::new();
        previous_focus.set(gtk4::prelude::GtkWindowExt::focus(&self.window).as_ref());

        let scrim = gtk4::Box::new(Orientation::Vertical, 0);
        scrim.add_css_class("scrim");
        let outside = GestureClick::new();
        outside.set_button(0);
        let overlay = Rc::downgrade(self);
        outside.connect_released(move |_, _, _, _| {
            if let Some(overlay) = overlay.upgrade() {
                overlay.close_top();
            }
        });
        scrim.add_controller(outside);

        let content = content.upcast_ref::<Widget>();
        content.add_css_class("panel");
        let layer = gtk4::Overlay::new();
        layer.set_child(Some(&scrim));
        match placement {
            Placement::Center => {
                content.add_css_class("center");
                content.set_halign(Align::Center);
                content.set_valign(Align::Center);
            }
            Placement::Top => {
                content.add_css_class("center");
                content.set_halign(Align::Center);
                content.set_valign(Align::Start);
                content.set_margin_top(crate::theme::SPACE_PAGE);
            }
            Placement::Side => {
                content.add_css_class("side");
                content.set_halign(Align::End);
                content.set_valign(Align::Fill);
            }
            Placement::At { x, y } => {
                content.add_css_class("menu");
                content.set_halign(Align::Start);
                content.set_valign(Align::Start);
                content.set_margin_start(x);
                content.set_margin_top(y);
            }
        }
        layer.add_overlay(content);
        self.stage.add_overlay(&layer);
        self.open.borrow_mut().push(OpenPanel {
            id,
            layer,
            panel: content.clone(),
            previous_focus,
        });
        self.window.present();
        if !navigation::focus_first(content) {
            gtk4::prelude::GtkWindowExt::set_focus(&self.window, None::<&Widget>);
        }
    }

    pub fn close_top(self: &Rc<Self>) -> bool {
        let Some(closed) = self.open.borrow_mut().pop() else {
            return false;
        };
        if !self.is_open() {
            let overlay = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(overlay) = overlay.upgrade()
                    && !overlay.is_open()
                {
                    overlay.window.set_visible(false);
                }
            });
        }
        closed.layer.remove_overlay(&closed.panel);
        self.stage.remove_overlay(&closed.layer);
        if let Some(panel) = self.top() {
            let restored = closed
                .previous_focus
                .upgrade()
                .is_some_and(|widget| widget.is_ancestor(&panel) && widget.grab_focus());
            if !restored {
                navigation::focus_first(&panel);
            }
        }
        true
    }

    pub fn close(self: &Rc<Self>, id: &str) {
        while self.contains(id) {
            self.close_top();
        }
    }

    pub fn close_all(self: &Rc<Self>) {
        while self.close_top() {}
    }
}

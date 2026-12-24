use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{Snapshot, gdk};
use std::cell::{Cell, RefCell};

type Painter = Box<dyn Fn(&Snapshot, f32, f32, gdk::RGBA)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub painter: RefCell<Option<Painter>>,
        pub natural: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "OneRiceCanvas";
        type Type = super::Canvas;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn measure(&self, orientation: gtk4::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let (width, height) = self.natural.get();
            let size = match orientation {
                gtk4::Orientation::Horizontal => width,
                _ => height,
            };
            (size, size, -1, -1)
        }

        fn snapshot(&self, snapshot: &Snapshot) {
            let widget = self.obj();
            let (width, height) = (widget.width() as f32, widget.height() as f32);
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            if let Some(painter) = self.painter.borrow().as_ref() {
                painter(snapshot, width, height, widget.color());
            }
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Canvas {
    pub fn new(
        width: i32,
        height: i32,
        painter: impl Fn(&Snapshot, f32, f32, gdk::RGBA) + 'static,
    ) -> Self {
        let canvas: Self = glib::Object::new();
        canvas.imp().natural.set((width, height));
        canvas.imp().painter.replace(Some(Box::new(painter)));
        canvas.set_can_target(false);
        canvas.set_overflow(gtk4::Overflow::Hidden);
        canvas
    }
}

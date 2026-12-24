use crate::context::Context;
use crate::overlay::Placement;
use crate::theme;
use crate::widgets::{button, column, line, panel_header, paragraph};
use gtk4::prelude::*;
use gtk4::{Align, Widget};
use std::rc::Rc;

pub const CONFIRM_PANEL: &str = "confirm";

pub struct Question<'a> {
    pub title: &'a str,
    pub explanation: &'a str,
    pub evidence: Option<Widget>,
    pub accept: &'a str,
    pub destructive: bool,
}

pub fn confirm(context: &Rc<Context>, question: Question<'_>, accepted: impl Fn() + 'static) {
    let panel = column(theme::SPACE_MEDIUM);
    let width = if question.evidence.is_some() {
        theme::REVIEW_WIDTH
    } else {
        theme::DIALOG_WIDTH
    };
    panel.set_size_request(width, -1);
    let title = panel_header(question.title);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::None);
    title.set_wrap(true);
    title.set_max_width_chars(28);
    panel.append(&title);
    let explanation = paragraph(question.explanation, &["muted"]);
    explanation.set_max_width_chars(56);
    panel.append(&explanation);
    if let Some(evidence) = &question.evidence {
        panel.append(evidence);
    }

    let choices = line(theme::SPACE_MEDIUM);
    choices.set_halign(Align::End);
    choices.set_margin_top(theme::SPACE_MEDIUM);
    let overlay = Rc::downgrade(&context.overlay);
    let close = move || {
        if let Some(overlay) = overlay.upgrade() {
            overlay.close(CONFIRM_PANEL);
        }
    };
    choices.append(&button("Cancel", &[], close.clone()));
    let style = if question.destructive {
        "danger"
    } else {
        "primary"
    };
    choices.append(&button(question.accept, &[style], move || {
        close();
        accepted();
    }));
    panel.append(&choices);
    context
        .overlay
        .open(CONFIRM_PANEL, &panel, Placement::Center);
}

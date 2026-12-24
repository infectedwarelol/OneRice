use crate::context::Context;
use crate::dialog::{Question, confirm};
use crate::glyph::Glyph;
use crate::overlay::Placement;
use crate::theme;
use crate::widgets::{column, label, line, name_control, panel_header};
use gtk4::Button;
use gtk4::prelude::*;
use onerice_core::service::{Command, PowerAction};
use std::rc::Rc;

pub const POWER_PANEL: &str = "power";

struct Choice {
    action: PowerAction,
    glyph: Glyph,
    title: &'static str,
    question: &'static str,
    explanation: &'static str,
}

const CHOICES: [Choice; 4] = [
    Choice {
        action: PowerAction::Suspend,
        glyph: Glyph::Sleep,
        title: "Sleep",
        question: "Put the computer to sleep?",
        explanation: "Open apps stay open.",
    },
    Choice {
        action: PowerAction::Reboot,
        glyph: Glyph::Restart,
        title: "Restart",
        question: "Restart the computer?",
        explanation: "Save your work first. Open apps will close.",
    },
    Choice {
        action: PowerAction::Shutdown,
        glyph: Glyph::Power,
        title: "Shut down",
        question: "Shut down the computer?",
        explanation: "Save your work first. Open apps will close.",
    },
    Choice {
        action: PowerAction::Logout,
        glyph: Glyph::Leave,
        title: "Log out",
        question: "Log out?",
        explanation: "Save your work first. Open apps will close.",
    },
];

pub fn open(context: &Rc<Context>) {
    let panel = column(theme::SPACE_LARGE);
    panel.append(&panel_header("Power"));
    let choices = line(theme::SPACE_MEDIUM);
    choices.set_homogeneous(true);
    for choice in CHOICES {
        let face = column(theme::SPACE_MEDIUM);
        face.set_margin_top(theme::SPACE_MEDIUM);
        face.set_margin_bottom(theme::SPACE_MEDIUM);
        face.append(&choice.glyph.widget(theme::GLYPH_LARGE));
        let title = label(choice.title, &[]);
        title.set_xalign(0.5);
        face.append(&title);
        let button = Button::builder().child(&face).build();
        button.set_width_request(theme::LIBRARY_TILE_WIDTH);
        name_control(&button, choice.title);
        let context = Rc::downgrade(context);
        button.connect_clicked(move |_| {
            let Some(context) = context.upgrade() else {
                return;
            };
            let commands = context.clone();
            confirm(
                &context,
                Question {
                    title: choice.question,
                    explanation: choice.explanation,
                    evidence: None,
                    accept: choice.title,
                    destructive: choice.action != PowerAction::Suspend,
                },
                move || {
                    commands.overlay.close_all();
                    commands.send(Command::Power(choice.action));
                },
            );
        });
        choices.append(&button);
    }
    panel.append(&choices);
    context.overlay.open(POWER_PANEL, &panel, Placement::Center);
}

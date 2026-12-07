//! Small reusable widgets.

use egui::{Frame, RichText, Ui};

/// A titled card with a description and one action button. True when the button was clicked.
pub fn action_card(ui: &mut Ui, title: &str, description: &str, button: &str) -> bool {
    let mut clicked = false;
    Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong().size(15.0));
        ui.label(RichText::new(description).weak());
        ui.add_space(4.0);
        clicked = ui.button(button).clicked();
    });
    clicked
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong().size(16.0));
}

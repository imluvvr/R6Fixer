//! Look and feel: theme selection and the few colors the widgets share.

use egui::{Color32, Context, ThemePreference, Ui, vec2};
use r6fixer::bans::BanStatus;
use r6fixer::settings::ThemeChoice;

pub fn apply(ctx: &Context, choice: ThemeChoice) {
    ctx.set_theme(match choice {
        ThemeChoice::System => ThemePreference::System,
        ThemeChoice::Light => ThemePreference::Light,
        ThemeChoice::Dark => ThemePreference::Dark,
    });
}

/// Roomier controls than egui's compact defaults; applied to both light and dark styles.
pub fn configure_style(ctx: &Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.window_margin = egui::Margin::same(14);
    });
}

/// A green that reads well on both backgrounds (egui has built-in red/amber, not green).
pub fn ok_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(110, 205, 135) } else { Color32::from_rgb(28, 128, 58) }
}

pub fn status_color(ui: &Ui, status: &BanStatus) -> Color32 {
    match status {
        BanStatus::Banned { .. } => ui.visuals().error_fg_color,
        BanStatus::NotBanned => ok_color(ui),
        BanStatus::Flagged { .. } | BanStatus::Failed(_) => ui.visuals().warn_fg_color,
        BanStatus::Unknown | BanStatus::NotTracked => ui.visuals().weak_text_color(),
    }
}

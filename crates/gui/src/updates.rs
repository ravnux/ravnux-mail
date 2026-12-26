//! The window that says when to look for new versions.

use crate::icons;
use crate::pgp::modal;
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Snap};
use eframe::egui::{self, vec2, RichText, Ui};
use ravnux_mail_core::engine::Cmd;
use ravnux_mail_core::store::Unit;
use ravnux_mail_core::update::State;
use ravnux_mail_core::{t, util, VERSION};

/// The state in one sentence.
pub fn state(s: &Snap) -> String {
    match &s.update {
        State::Unknown if !s.settings.updates => t("Die automatische Suche ist aus", "The automatic search is off").into(),
        State::Unknown => String::new(),
        State::Busy => t("Suche nach Updates …", "Looking for updates …").into(),
        State::Current(_) => t("Du hast die neueste Version", "You have the newest version").into(),
        State::New(v) => t("Version {} ist da", "Version {} is available").replace("{}", v),
        State::Failed(e) => format!("{} {e}", t("Update-Suche fehlgeschlagen:", "Looking for updates failed:")),
    }
}

fn unit(u: Unit) -> &'static str {
    match u {
        Unit::Minutes => t("Minuten", "Minutes"),
        Unit::Hours => t("Stunden", "Hours"),
        Unit::Days => t("Tage", "Days"),
        Unit::Weeks => t("Wochen", "Weeks"),
    }
}

fn row(ui: &mut Ui, name: &str, value: &str) {
    ui.horizontal(|ui| {
        muted(ui, name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(RichText::new(value).font(bold(15.0))));
    });
}

fn flip(ui: &mut Ui, name: &str, on: &mut bool) -> bool {
    ui.horizontal(|ui| {
        ui.set_min_height(44.0);
        ui.label(RichText::new(name).font(bold(15.0)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| switch(ui, name, on)).inner
    }).inner
}

pub fn window(app: &mut App, ui: &mut Ui, s: &Snap) {
    if !app.updates {
        return;
    }
    let (mut n, mut close) = (s.settings, false);
    let new = matches!(s.update, State::New(_));
    close |= modal(ui, "updates", |ui| {
        ui.label(RichText::new("Updates").font(bold(24.0)));
        muted(ui, format!("RAVNUX Mail {VERSION}"));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if s.update == State::Busy {
                ui.spinner();
            } else {
                symbol(ui, if new { icons::SAVE } else { icons::SHIELD }, 22.0, ACCENT_TEXT);
            }
            let text = state(s);
            ui.add(egui::Label::new(RichText::new(if text.is_empty() { t("Noch nicht gesucht", "Not looked yet") } else { &text }).font(bold(16.0))).wrap());
        });
        ui.add_space(6.0);
        row(ui, t("Zuletzt geprüft", "Last look"), &if s.looked > 0 { util::long_date(s.looked) } else { t("noch nie", "never").into() });
        row(ui, t("Nächste Prüfung", "Next look"), &s.look_next.filter(|_| s.settings.updates).map(util::long_date).unwrap_or_else(|| t("nur von Hand", "only by hand").into()));
        ui.add_space(8.0);
        rule(ui);
        flip(ui, t("Automatisch suchen", "Look automatically"), &mut n.updates);
        ui.add_enabled_ui(n.updates, |ui| {
            flip(ui, t("Auch bei jedem Start suchen", "Also look at every start"), &mut n.at_start);
            ui.add_space(6.0);
            let (lo, hi) = n.unit.range();
            n.count = n.count.clamp(lo, hi);
            ui.horizontal(|ui| {
                ui.set_min_height(44.0);
                ui.label(RichText::new(t("Suchen alle", "Look every")).font(bold(15.0)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = |x: &str| egui::Button::new(RichText::new(x).font(bold(18.0))).min_size(vec2(44.0, 44.0));
                    if ui.add_enabled(n.count < hi, b("+")).clicked() {
                        n.count += 1;
                    }
                    ui.add_sized(vec2(64.0, 44.0), egui::DragValue::new(&mut n.count).range(lo..=hi).update_while_editing(false));
                    if ui.add_enabled(n.count > lo, b("−")).clicked() {
                        n.count -= 1;
                    }
                });
            });
            ui.add_space(6.0);
            ui.columns(4, |c| {
                for (c, u) in c.iter_mut().zip([Unit::Minutes, Unit::Hours, Unit::Days, Unit::Weeks]) {
                    let on = n.unit == u;
                    let w = c.available_width();
                    if c.add_sized(vec2(w, 44.0), egui::Button::selectable(on, RichText::new(unit(u)).font(if on { bold(15.0) } else { regular(15.0) })).stroke(egui::Stroke::new(1.0, if on { ACCENT } else { FIELD }))).clicked() && !on {
                        n.unit = u;
                        n.count = u.range().0;
                    }
                }
            });
            if n.unit == Unit::Minutes {
                ui.add_space(4.0);
                muted(ui, t("Öfter als alle 5 Minuten geht nicht, sonst sperrt GitHub die Anfragen.", "More often than every 5 minutes is not possible, otherwise GitHub blocks the requests."));
            }
        });
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if new {
                if primary(ui, icons::OPEN, t("Herunterladen", "Download"), true).clicked() {
                    app.download(ui);
                }
            } else if primary(ui, icons::REFRESH, t("Jetzt suchen", "Look now"), s.update != State::Busy).clicked() {
                app.engine.send(Cmd::Update);
            }
            close |= quiet(ui, "", t("Schließen", "Close")).clicked();
        });
    });
    if n != s.settings {
        app.engine.send(Cmd::Settings(n));
    }
    if close {
        app.updates = false;
    }
}

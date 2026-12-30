// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Windows dialogs. The worker does the filesystem probes and owns
//! the dialog. A selection goes through the same editor as a typed change.
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::{self, Align, Layout, Ui, Vec2};

use crate::app_state::{GuiConfig, PortProfile};
use super::kit::{Btn, Kind};
use crate::gui_theme::Palette;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Field {
    Port,
    Mods,
    Game,
    Source,
    Results,
    External,
    SharedGame,
}

impl Field {
    fn filter(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Port => Some(("Port executable", "exe")),
            Self::Source => Some(("VIrage mod", "asi")),
            _ => None,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Port => "Choose the port executable",
            Self::Mods => "Choose the port's mods folder",
            Self::Game | Self::SharedGame => "Choose the read-only game folder",
            Self::Source => "Choose the source VIrage.asi",
            Self::Results => "Choose the results folder",
            Self::External => "Choose a series folder",
        }
    }

    fn profile(self, cfg: &GuiConfig) -> Option<(usize, &PortProfile)> {
        match self {
            Self::Port | Self::Mods | Self::Game => {
                Some((cfg.selected_profile, cfg.active_profile()?))
            }
            _ => None,
        }
    }

    fn choose(self, dialog: rfd::FileDialog, current: &str) -> Option<String> {
        let mut dialog = dialog.set_title(self.title());
        if let Some(dir) = initial_dir(current) {
            dialog = dialog.set_directory(dir);
        }
        let path = if let Some((kind, ext)) = self.filter() {
            let path = dialog.add_filter(kind, &[ext]).pick_file()?;
            if !path.extension()?.eq_ignore_ascii_case(ext) || !path.is_file() {
                return None;
            }
            path
        } else {
            dialog.pick_folder()?
        };
        path.into_os_string().into_string().ok()
    }
}

fn initial_dir(value: &str) -> Option<&Path> {
    let path = Path::new(value.trim());
    path.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())
}

struct Request {
    field: Field,
    original: String,
}

struct Pending {
    request: Request,
    profile: Option<(usize, PortProfile)>,
    reply: Receiver<Option<String>>,
}

#[derive(Default)]
pub(super) struct PathPicker {
    requested: Option<Request>,
    pending: Option<Pending>,
    ready: Option<(Request, String)>,
}

impl PathPicker {
    pub(super) fn poll(&mut self, cfg: &GuiConfig) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.reply.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
            Ok(path) => path,
        };
        let Some(pending) = self.pending.take() else {
            return;
        };
        // Do not write into a different or edited profile after a dialog.
        if pending.profile.as_ref().map(|(i, p)| (*i, p)) == pending.request.field.profile(cfg) {
            self.ready = result.map(|path| (pending.request, path));
        }
    }

    pub(super) fn finish_frame(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        cfg: &GuiConfig,
    ) {
        // Discard a selection if its editor is no longer on this screen.
        self.ready = None;
        let Some(request) = self.requested.take() else {
            return;
        };
        let field = request.field;
        let profile = field.profile(cfg).map(|(i, p)| (i, p.clone()));
        let current = request.original.clone();
        let dialog = rfd::FileDialog::new().set_parent(frame);
        let (send, reply) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(field.choose(dialog, &current));
            ctx.request_repaint();
        });
        self.pending = Some(Pending {
            request,
            profile,
            reply,
        });
    }

    fn apply(&mut self, field: Field, value: &mut String) -> bool {
        if self.ready.as_ref().is_some_and(|(r, _)| r.field == field)
            && let Some((request, path)) = self.ready.take()
            && *value == request.original
            && *value != path
        {
            *value = path;
            return true;
        }
        false
    }

    pub(super) fn edit(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        field: Field,
        value: &mut String,
        hint: &str,
        width: f32,
    ) -> bool {
        let mut changed = self.apply(field, value);
        ui.allocate_ui_with_layout(
            Vec2::new(width, 38.0),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let enabled = self.pending.is_none() && self.requested.is_none();
                if Btn::new("Browse", Kind::Raised).enabled(enabled).show(ui, p).clicked() {
                    self.requested = Some(Request {
                        field,
                        original: value.clone(),
                    });
                }
                changed |= super::kit::field(ui, p, value, hint, ui.available_width()).changed();
            },
        );
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui_theme::{apply_theme, install_system_fonts};

    const ALL: [Field; 6] = [
        Field::Port,
        Field::Mods,
        Field::Game,
        Field::Source,
        Field::Results,
        Field::External,
    ];

    #[test]
    fn selects_only_the_requested_kind_and_existing_start_folder() {
        assert_eq!(Field::Port.filter().unwrap().1, "exe");
        assert_eq!(Field::Source.filter().unwrap().1, "asi");
        for field in [Field::Mods, Field::Game, Field::Results, Field::External] {
            assert!(field.filter().is_none());
        }
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        assert_eq!(initial_dir(exe.to_str().unwrap()), Some(dir));
        assert_eq!(initial_dir(dir.to_str().unwrap()), Some(dir));
        assert_eq!(
            initial_dir(dir.join("missing port").join("larp.exe").to_str().unwrap()),
            Some(dir)
        );
        assert_eq!(initial_dir(" "), None);
    }

    fn simulated(cfg: &GuiConfig, field: Field, selection: Option<&str>) -> PathPicker {
        let (send, reply) = mpsc::channel();
        send.send(selection.map(str::to_owned)).unwrap();
        PathPicker {
            pending: Some(Pending {
                request: Request {
                    field,
                    original: "before".into(),
                },
                profile: field.profile(cfg).map(|(i, p)| (i, p.clone())),
                reply,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn picking_or_cancelling_never_overwrites_a_different_field_or_profile() {
        let mut cfg = GuiConfig::default();
        for field in ALL {
            for selected in [None, Some("before"), Some("D:\\Port builds\\Nativ\u{00e9}")] {
                let mut picker = simulated(&cfg, field, selected);
                picker.poll(&cfg);
                let mut text = "before".to_owned();
                for other in ALL.into_iter().filter(|f| *f != field) {
                    assert!(!picker.apply(other, &mut text));
                }
                assert_eq!(
                    picker.apply(field, &mut text),
                    selected.is_some_and(|s| s != "before")
                );
                assert_eq!(text, selected.unwrap_or("before"));
                assert!(!picker.apply(field, &mut text));
            }
        }
        let mut picker = simulated(&cfg, Field::Port, Some("new"));
        cfg.profiles.push(PortProfile::default());
        cfg.selected_profile = cfg.profiles.len() - 1;
        picker.poll(&cfg);
        let mut text = "before".to_owned();
        assert!(!picker.apply(Field::Port, &mut text));
        let mut picker = simulated(&cfg, Field::External, Some("late"));
        picker.poll(&cfg);
        text = "typed".into();
        assert!(!picker.apply(Field::External, &mut text));
        assert_eq!(text, "typed");
    }

    #[test]
    fn browse_fits_both_layouts_and_opens_the_right_field() {
        let ctx = egui::Context::default();
        install_system_fonts(&ctx, &super::super::system_root_dir()).unwrap();
        for dark in [true, false] {
            apply_theme(&ctx, dark);
            for width in [245.0, 620.0] {
                for field in ALL {
                    let mut picker = PathPicker::default();
                    let mut value = String::new();
                    let mut center = egui::Pos2::ZERO;
                    for phase in 0..3 {
                        let mut input = egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                Vec2::new(width + 16.0, 100.0),
                            )),
                            ..Default::default()
                        };
                        if phase > 0 {
                            input.events.push(egui::Event::PointerMoved(center));
                            input.events.push(egui::Event::PointerButton {
                                pos: center,
                                button: egui::PointerButton::Primary,
                                pressed: phase == 1,
                                modifiers: egui::Modifiers::NONE,
                            });
                        }
                        let _ = ctx.run(input, |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                let before = ui.available_width();
                                let start = ui.cursor().min;
                                center = start + Vec2::new(width - 43.0, 15.0);
                                assert!(!picker.edit(
                                    ui,
                                    &Palette::for_mode(dark),
                                    field,
                                    &mut value,
                                    "Choose or paste a path",
                                    width
                                ));
                                assert!(
                                    ui.min_rect().width() <= before + 1.0,
                                    "{field:?} at {width} {before:?} -> {:?} {center:?}",
                                    ui.min_rect()
                                );
                            });
                        });
                    }
                    assert_eq!(picker.requested.as_ref().map(|r| r.field), Some(field));
                    assert!(value.is_empty());
                }
            }
        }
    }
}

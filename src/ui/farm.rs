//! The Network Farm window: an ASCII field of plots, a seed bag and a barn.
//! It also owns the earning trackers, which run whether or not the window
//! is open, as long as the farm is turned on.

use egui::{Id, RichText};

use super::style;
use crate::farm::{ActivityClock, ConnectionWatch, Crop, FarmStore, Growth, Source, earn::DAILY_CAP};

pub struct FarmPanel {
    pub store: FarmStore,
    pub open: bool,
    seed: Crop,
    /// Connections that have stayed up, and tunnels that have listened, long enough.
    pub connections: ConnectionWatch,
    pub tunnels: ConnectionWatch,
    pub clock: ActivityClock,
    /// The last thing that happened, shown under the field.
    note: String,
}

fn now() -> i64 {
    chrono::Local::now().timestamp()
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn time_left(secs: i64) -> String {
    match secs {
        s if s >= 3600 => format!("{}h{:02}m", s / 3600, s % 3600 / 60),
        s if s >= 60 => format!("{}m", (s + 59) / 60),
        s => format!("{s}s"),
    }
}

impl FarmPanel {
    pub fn open(path: std::path::PathBuf) -> FarmPanel {
        FarmPanel {
            store: FarmStore::open(path),
            open: false,
            seed: Crop::Radish,
            connections: ConnectionWatch::default(),
            tunnels: ConnectionWatch::default(),
            clock: ActivityClock::default(),
            note: String::new(),
        }
    }

    /// Credit an earning event and save if it paid.
    pub fn earn(&mut self, source: Source, key: &str) -> u64 {
        let bits = self.store.farm.earn(source, key, now(), &today());
        if bits > 0 {
            let _ = self.store.save();
        }
        bits
    }

    fn act(&mut self, result: Result<String, String>) {
        self.note = match result {
            Ok(note) => {
                let _ = self.store.save();
                note
            }
            Err(error) => error,
        };
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Network Farm")
            .id(Id::new("network_farm"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| self.contents(ui));
        self.open = open;
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        let now = now();
        let today = today();
        let farm = &self.store.farm;
        ui.label(
            RichText::new(format!(
                "Bits {:<6} Coins {:<6} today {}/{DAILY_CAP}",
                farm.bits,
                farm.coins,
                DAILY_CAP - farm.ledger.remaining(&today)
            ))
            .monospace()
            .strong(),
        );
        if let Some(warning) = self.store.warning() {
            ui.label(RichText::new(warning).color(ui.visuals().warn_fg_color));
        }

        style::section_heading(ui, "FIELD");
        let mut clicked = None;
        let mut growing = false;
        egui::Grid::new("farm_plots").spacing([6.0, 6.0]).show(ui, |ui| {
            for (index, plot) in farm.plots.iter().enumerate() {
                let growth = plot.growth(now);
                let (picture, status, hover) = match growth {
                    Growth::Empty => ("____".to_string(), "empty".to_string(), format!("Plant {}", self.seed.name())),
                    Growth::Growing(crop, fraction) => {
                        growing = true;
                        let left = time_left(crop.grow_secs() - (now - plot.planted_at).max(0));
                        let sprout = if fraction < 0.5 { " .. " } else { " ii " };
                        (sprout.into(), left.clone(), format!("{} ready in {left}", crop.name()))
                    }
                    Growth::Ready(crop) => {
                        (format!(" {} ", crop.glyph()), "ready".into(), format!("Harvest {}", crop.name()))
                    }
                    Growth::Unknown => (" ?? ".into(), "?".into(), "Planted by a newer Snekkie".into()),
                };
                let text = RichText::new(format!("{picture:^7}\n{status:^7}")).monospace();
                let text = if matches!(growth, Growth::Ready(_)) {
                    text.color(style::lighter(ui.visuals().selection.bg_fill, 1.4))
                } else {
                    text
                };
                if ui.add(egui::Button::new(text).min_size(egui::vec2(72.0, 44.0))).on_hover_text(hover).clicked() {
                    clicked = Some((index, growth));
                }
                if index % 4 == 3 {
                    ui.end_row();
                }
            }
        });
        if growing {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        let plot_cost = farm.next_plot_cost();
        let any_ready = farm.plots.iter().any(|p| matches!(p.growth(now), Growth::Ready(_)));

        ui.horizontal(|ui| {
            if ui.add_enabled(any_ready, egui::Button::new("Harvest all")).clicked() {
                let count = self.store.farm.harvest_all(now);
                self.act(Ok(format!("Harvested {count} crop(s).")));
            }
            if let Some(cost) = plot_cost
                && ui.button(format!("Buy plot ({cost} Bits)")).clicked()
            {
                let result = self.store.farm.buy_plot().map(|()| "A new plot is ready.".to_string());
                self.act(result);
            }
        });

        style::section_heading(ui, "SEEDS");
        ui.horizontal_wrapped(|ui| {
            for crop in Crop::ALL {
                let label = format!("{} {}c · {}", crop.name(), crop.seed_cost(), time_left(crop.grow_secs()));
                ui.selectable_value(&mut self.seed, crop, RichText::new(label).monospace());
            }
        });

        style::section_heading(ui, "BARN");
        let stock: Vec<(Crop, u64)> = Crop::ALL
            .into_iter()
            .filter_map(|c| self.store.farm.barn.get(c.id()).filter(|n| **n > 0).map(|n| (c, *n)))
            .collect();
        if stock.is_empty() {
            ui.label(RichText::new("Empty. Harvest crops to sell them for Coins.").color(style::secondary(ui)));
        }
        for (crop, count) in stock {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{:<8} x{count:<4}", crop.name())).monospace());
                if ui.button(format!("Sell ({}c)", count * crop.sell_price())).clicked() {
                    let coins = self.store.farm.sell(crop);
                    self.act(Ok(format!("Sold {count} {} for {coins} Coins.", crop.name())));
                }
            });
        }

        ui.add_space(4.0);
        if !self.note.is_empty() {
            ui.label(RichText::new(&self.note).monospace());
        }
        ui.label(
            RichText::new(
                "Earn Bits by using Snekkie: connections, active minutes, file transfers, snippets and tunnels.",
            )
            .color(style::secondary(ui))
            .size(11.0),
        );

        if let Some((index, growth)) = clicked {
            let result = match growth {
                Growth::Empty => {
                    self.store.farm.plant(index, self.seed, now).map(|()| format!("Planted {}.", self.seed.name()))
                }
                Growth::Ready(_) => self.store.farm.harvest(index, now).map(|c| format!("Harvested {}.", c.name())),
                Growth::Growing(..) | Growth::Unknown => return,
            };
            self.act(result);
        }
    }
}

//! The Network Farm tab: ASCII fields, a ranch, the Workshop, the order
//! board, a shop, the barn and an almanac. It also owns the earning trackers,
//! which run whether or not the tab is open, as long as the farm is turned on.

use egui::{Frame, Margin, RichText};

use super::style;
use crate::farm::{
    ANIMALS_PER_BUILDING, ActivityClock, Animal, Building, ConnectionWatch, Crop, FarmStore, Growth, JobState, Mood,
    PLOTS_PER_FIELD, Recipe, Source, describe, earn::DAILY_CAP, good_name, goods, level_for, unlocks_at, xp_for,
};

/// Wide enough for two columns.
const TWO_COLUMNS: f32 = 1050.0;

pub struct FarmPanel {
    pub store: FarmStore,
    /// Whether its tab is in the strip.
    pub open: bool,
    seed: Crop,
    /// Connections that have stayed up, and tunnels that have listened, long enough.
    pub connections: ConnectionWatch,
    pub tunnels: ConnectionWatch,
    pub clock: ActivityClock,
    /// The last thing that happened, shown under the header.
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

/// A two-line monospace cell: a picture over a status. Ready cells are filled
/// with the selection color so they stand out.
fn cell(ui: &mut egui::Ui, picture: &str, status: &str, ready: bool, hover: String) -> bool {
    let text = RichText::new(format!("{picture:^7}\n{status:^7}")).monospace();
    let mut button = egui::Button::new(if ready { text.strong() } else { text }).min_size(egui::vec2(72.0, 44.0));
    if ready {
        button = button.fill(ui.visuals().selection.bg_fill);
    }
    ui.add(button).on_hover_text(hover).clicked()
}

fn hint(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).color(style::secondary(ui)));
}

/// "[#####-----]".
fn bar(fraction: f32, width: usize) -> String {
    let filled = ((fraction.clamp(0.0, 1.0) * width as f32).round() as usize).min(width);
    format!("[{}{}]", "#".repeat(filled), "-".repeat(width - filled))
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

    /// The whole tab.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let now = now();
        let today = today();
        if self.store.farm.refresh_orders(&today) {
            let _ = self.store.save();
        }
        let level = self.store.farm.level();
        self.header(ui, now, &today);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(4, 0)).show(ui, |ui| {
                if ui.available_width() >= TWO_COLUMNS {
                    ui.columns(2, |columns| {
                        self.fields(&mut columns[0], now);
                        columns[0].add_space(10.0);
                        self.ranch(&mut columns[0], now);
                        self.orders(&mut columns[1], &today);
                        columns[1].add_space(10.0);
                        self.workshop(&mut columns[1], now);
                        columns[1].add_space(10.0);
                        self.shop(&mut columns[1]);
                        columns[1].add_space(10.0);
                        self.barn(&mut columns[1]);
                        columns[1].add_space(10.0);
                        self.almanac(&mut columns[1]);
                    });
                } else {
                    self.fields(ui, now);
                    ui.add_space(10.0);
                    self.orders(ui, &today);
                    ui.add_space(10.0);
                    self.ranch(ui, now);
                    ui.add_space(10.0);
                    self.workshop(ui, now);
                    ui.add_space(10.0);
                    self.shop(ui);
                    ui.add_space(10.0);
                    self.barn(ui);
                    ui.add_space(10.0);
                    self.almanac(ui);
                }
                ui.add_space(10.0);
                hint(
                    ui,
                    "Earn Bits by using Snekkie: connections, active minutes, file transfers, snippets and tunnels. \
                     Everything keeps going while Snekkie is closed.",
                );
            });
        });
        let reached = self.store.farm.level();
        if reached > level {
            let new: Vec<_> = (level + 1..=reached).flat_map(unlocks_at).collect();
            self.note = if new.is_empty() {
                format!("Farm level {reached}!")
            } else {
                format!("Farm level {reached}! Unlocked: {}.", new.join(", "))
            };
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, now: i64, today: &str) {
        let farm = &self.store.farm;
        let level = farm.level();
        let (from, to) = (xp_for(level), xp_for(level + 1));
        let progress = (farm.xp - from) as f32 / (to - from) as f32;
        ui.label(
            RichText::new(format!(
                "Lv {level} {} {}/{to} XP   Bits {}   Coins {}   today {}/{DAILY_CAP} Bits",
                bar(progress, 12),
                farm.xp,
                farm.bits,
                farm.coins,
                DAILY_CAP - farm.ledger.remaining(today),
            ))
            .monospace()
            .strong(),
        );
        // What finished while you were away.
        let crops = farm.plots.iter().filter(|p| matches!(p.growth(now, farm.fast_crops()), Growth::Ready(_))).count();
        let goods = farm.animals.iter().filter(|a| matches!(a.mood(now, farm.fast_animals()), Mood::Ready(_))).count();
        let hungry = farm.animals.iter().filter(|a| matches!(a.mood(now, false), Mood::Hungry(_))).count();
        let craft = matches!(farm.job.as_ref().map(|j| j.state(now)), Some(JobState::Ready(_)));
        let deliverable =
            farm.orders.iter().filter(|o| farm.barn.get(&o.good).copied().unwrap_or(0) >= o.count).count();
        let mut ready = Vec::new();
        for (n, what) in [(crops, "crop(s) to harvest"), (goods, "good(s) to collect"), (hungry, "hungry animal(s)")] {
            if n > 0 {
                ready.push(format!("{n} {what}"));
            }
        }
        if craft {
            ready.push("Workshop done".into());
        }
        if deliverable > 0 {
            ready.push(format!("{deliverable} order(s) ready to deliver"));
        }
        let waiting = farm.plots.iter().any(|p| matches!(p.growth(now, false), Growth::Growing(..)))
            || farm.animals.iter().any(|a| a.fed_at.is_some())
            || farm.job.is_some();
        if waiting {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if !ready.is_empty() {
            ui.label(RichText::new(format!("Ready: {}", ready.join(" · "))).color(style::primary(ui)).strong());
        }
        if !self.note.is_empty() {
            ui.label(RichText::new(&self.note).monospace());
        }
        if let Some(warning) = self.store.warning() {
            ui.label(RichText::new(warning).color(ui.visuals().warn_fg_color));
        }
        ui.add_space(4.0);
    }

    fn fields(&mut self, ui: &mut egui::Ui, now: i64) {
        let farm = &self.store.farm;
        let fast = farm.fast_crops();
        let level = farm.level();
        let mut clicked = None;
        style::section_heading(ui, if fast { "FIELDS  (sprinkled: 25% faster)" } else { "FIELDS" });
        for (field, plots) in farm.plots.chunks(PLOTS_PER_FIELD).enumerate() {
            egui::Grid::new(("farm_field", field)).spacing([6.0, 6.0]).show(ui, |ui| {
                for (offset, plot) in plots.iter().enumerate() {
                    let index = field * PLOTS_PER_FIELD + offset;
                    let growth = plot.growth(now, fast);
                    let left = time_left(plot.secs_left(now, fast));
                    let (picture, status, hover): (String, String, String) = match growth {
                        Growth::Empty => ("____".into(), "empty".into(), format!("Plant {}", self.seed.name())),
                        Growth::Growing(crop, fraction) => {
                            let sprout = if fraction < 0.5 { ".." } else { "ii" };
                            (sprout.into(), left.clone(), format!("{} ready in {left}", crop.name()))
                        }
                        Growth::Ready(crop) => {
                            (crop.glyph().into(), "ready".into(), format!("Harvest {}", crop.name()))
                        }
                        Growth::Unknown => ("??".into(), "?".into(), "Planted by a newer Snekkie".into()),
                    };
                    if cell(ui, &picture, &status, matches!(growth, Growth::Ready(_)), hover) {
                        clicked = Some((index, growth));
                    }
                    if offset % 6 == 5 {
                        ui.end_row();
                    }
                }
            });
            ui.add_space(4.0);
        }
        let any_ready = farm.plots.iter().any(|p| matches!(p.growth(now, fast), Growth::Ready(_)));
        let any_empty = farm.plots.iter().any(|p| p.crop.is_none());
        let plot_cost = farm.next_plot_cost();
        let land_cost = farm.next_land_cost();
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(any_ready, egui::Button::new("Harvest all")).clicked() {
                let count = self.store.farm.harvest_all(now);
                result = Some(Ok(format!("Harvested {count} crop(s).")));
            }
            if ui.add_enabled(any_empty, egui::Button::new(format!("Plant all {}", self.seed.name()))).clicked() {
                let count = self.store.farm.plant_all(self.seed, now);
                result = Some(if count > 0 {
                    Ok(format!("Planted {count} {}.", self.seed.name()))
                } else {
                    Err(format!("Not enough Coins for {} seeds.", self.seed.name()))
                });
            }
            if let Some(cost) = plot_cost
                && ui.button(format!("Buy plot ({cost} Bits)")).clicked()
            {
                result = Some(self.store.farm.buy_plot().map(|()| "A new plot is ready.".to_string()));
            }
            if let Some(cost) = land_cost
                && ui
                    .button(format!("Buy land ({cost} Bits)"))
                    .on_hover_text(format!("Another field with room for {PLOTS_PER_FIELD} more plots"))
                    .clicked()
            {
                result = Some(self.store.farm.buy_land().map(|()| "New land: room for more plots.".to_string()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            hint(ui, "Seed");
            for crop in Crop::ALL {
                if crop.level() > level {
                    ui.add_enabled(
                        false,
                        egui::Button::new(RichText::new(format!("{} Lv{}", crop.name(), crop.level())).monospace()),
                    );
                    continue;
                }
                let regrows = if crop.regrows() { " ↻" } else { "" };
                let label = format!("{} {}c·{}{regrows}", crop.name(), crop.seed_cost(), time_left(crop.grow_secs()));
                ui.selectable_value(&mut self.seed, crop, RichText::new(label).monospace()).on_hover_text(format!(
                    "Sells for {}c, {} XP{}",
                    crop.sell_price(),
                    crop.xp(),
                    if crop.regrows() { ". Regrows after each harvest." } else { "" }
                ));
            }
        });
        let farm = &mut self.store.farm;
        let result = result.or(match clicked {
            Some((index, Growth::Empty)) => {
                Some(farm.plant(index, self.seed, now).map(|()| format!("Planted {}.", self.seed.name())))
            }
            Some((index, Growth::Ready(_))) => {
                Some(farm.harvest(index, now).map(|c| format!("Harvested {}.", c.name())))
            }
            _ => None,
        });
        if let Some(result) = result {
            self.act(result);
        }
    }

    fn ranch(&mut self, ui: &mut egui::Ui, now: i64) {
        let farm = &self.store.farm;
        let fast = farm.fast_animals();
        style::section_heading(ui, if fast { "RANCH  (feeder: 25% faster)" } else { "RANCH" });
        let homes: Vec<(Building, Animal)> = Building::ALL
            .into_iter()
            .filter(|b| farm.has_building(*b))
            .filter_map(|b| Some((b, b.houses()?)))
            .collect();
        if homes.is_empty() {
            hint(ui, "No animals yet. A Coop unlocks at farm level 2.");
            return;
        }
        let mut clicked = None;
        for (building, animal) in homes {
            ui.horizontal(|ui| {
                ui.label(RichText::new(building.art().join("\n")).monospace().color(style::secondary(ui)))
                    .on_hover_text(building.name());
                for (index, stock) in farm.animals.iter().enumerate().filter(|(_, a)| a.kind == animal.id()) {
                    let mood = stock.mood(now, fast);
                    let (status, hover, ready): (String, String, bool) = match mood {
                        Mood::Hungry(a) => ("hungry".into(), format!("Feed {} ({}c)", a.name(), a.feed_cost()), false),
                        Mood::Producing(a, _) => {
                            let left = time_left(stock.secs_left(now, fast));
                            (left.clone(), format!("{} in {left}", a.product().name()), false)
                        }
                        Mood::Ready(a) => ("ready".into(), format!("Collect {}", a.product().name()), true),
                        Mood::Unknown => ("?".into(), "From a newer Snekkie".into(), false),
                    };
                    if cell(ui, animal.glyph(), &status, ready, hover) {
                        clicked = Some((index, mood));
                    }
                }
                for _ in farm.count(animal)..ANIMALS_PER_BUILDING {
                    ui.label(
                        RichText::new(format!("{:^7}\n{:^7}", "", "room")).monospace().color(style::secondary(ui)),
                    );
                }
            });
        }
        let any = farm.animals.iter().any(|a| matches!(a.mood(now, fast), Mood::Hungry(_) | Mood::Ready(_)));
        let tend = ui
            .horizontal(|ui| {
                ui.add_enabled(any, egui::Button::new("Tend all"))
                    .on_hover_text("Collect everything, then feed")
                    .clicked()
            })
            .inner;
        let farm = &mut self.store.farm;
        let result = if tend {
            let (collected, fed) = farm.tend_all(now);
            Some(Ok(format!("Collected {collected}, fed {fed}.")))
        } else {
            match clicked {
                Some((index, Mood::Hungry(_))) => Some(farm.feed(index, now).map(|a| format!("Fed the {}.", a.name()))),
                Some((index, Mood::Ready(_))) => {
                    Some(farm.collect(index, now).map(|p| format!("Collected {}.", p.name())))
                }
                _ => None,
            }
        };
        if let Some(result) = result {
            self.act(result);
        }
    }

    fn orders(&mut self, ui: &mut egui::Ui, today: &str) {
        let farm = &self.store.farm;
        style::section_heading(ui, &format!("ORDERS  ({} filled)", farm.orders_done));
        if farm.orders.is_empty() {
            hint(ui, "All orders filled. New ones arrive tomorrow.");
            return;
        }
        let can_skip = farm.skipped_day != today;
        let mut action = None;
        for (index, order) in farm.orders.iter().enumerate() {
            let name = good_name(&order.good).unwrap_or("?");
            let have = farm.barn.get(&order.good).copied().unwrap_or(0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{:<15}", order.from)).monospace().color(style::secondary(ui)));
                ui.label(RichText::new(format!("{} {name}", order.count)).monospace().strong());
                ui.label(RichText::new(format!("→ {}c +{} XP", order.coins, order.xp)).monospace());
                let ready = have >= order.count;
                let deliver = egui::Button::new(if ready { "Deliver".to_string() } else { format!("have {have}") });
                if ui.add_enabled(ready, deliver).clicked() {
                    action = Some(Ok(index));
                }
                if can_skip && ui.small_button("Skip").on_hover_text("Swap for another order (once a day)").clicked() {
                    action = Some(Err(index));
                }
            });
        }
        let result = match action {
            Some(Ok(index)) => Some(
                self.store
                    .farm
                    .fulfil(index)
                    .map(|o| format!("Delivered to {}: +{} Coins, +{} XP.", o.from, o.coins, o.xp)),
            ),
            Some(Err(index)) => {
                Some(self.store.farm.skip_order(index, today).map(|()| "A different order arrived.".to_string()))
            }
            None => None,
        };
        if let Some(result) = result {
            self.act(result);
        }
    }

    fn workshop(&mut self, ui: &mut egui::Ui, now: i64) {
        let farm = &self.store.farm;
        style::section_heading(ui, "WORKSHOP");
        if !farm.has_building(Building::Workshop) {
            hint(
                ui,
                format!("Build a Workshop (level {}) to turn goods into better ones.", Building::Workshop.level()),
            );
            return;
        }
        let level = farm.level();
        let mut collect = false;
        let mut start = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(Building::Workshop.art().join("\n")).monospace().color(style::secondary(ui)));
            ui.vertical(|ui| match farm.job.as_ref().map(|job| (job, job.state(now))) {
                Some((job, JobState::Working(recipe, fraction))) => {
                    ui.label(
                        RichText::new(format!(
                            "Making {} {} {}",
                            recipe.name(),
                            bar(fraction, 10),
                            time_left(job.secs_left(now))
                        ))
                        .monospace(),
                    );
                }
                Some((_, JobState::Ready(recipe))) => {
                    if ui.add(style::primary_button(ui, &format!("Collect {}", recipe.name()))).clicked() {
                        collect = true;
                    }
                }
                Some((_, JobState::Unknown)) => hint(ui, "Busy with something from a newer Snekkie."),
                None => {
                    for recipe in Recipe::ALL {
                        let label = format!(
                            "{} ← {} · {} · {}c",
                            recipe.name(),
                            describe(recipe.inputs()),
                            time_left(recipe.secs()),
                            recipe.sell_price()
                        );
                        if recipe.level() > level {
                            ui.add_enabled(
                                false,
                                egui::Button::new(format!("{} (level {})", recipe.name(), recipe.level())),
                            );
                        } else if ui.add_enabled(farm.can_craft(recipe), egui::Button::new(label)).clicked() {
                            start = Some(recipe);
                        }
                    }
                }
            });
        });
        let farm = &mut self.store.farm;
        let result = if collect {
            Some(farm.collect_craft(now).map(|r| format!("Made {}.", r.name())))
        } else {
            start.map(|recipe| farm.start_craft(recipe, now).map(|()| format!("Started {}.", recipe.name())))
        };
        if let Some(result) = result {
            self.act(result);
        }
    }

    fn shop(&mut self, ui: &mut egui::Ui) {
        let farm = &self.store.farm;
        let level = farm.level();
        style::section_heading(ui, "SHOP  (Bits)");
        let mut bought = None;
        ui.horizontal_wrapped(|ui| {
            for building in Building::ALL.into_iter().filter(|b| !farm.has_building(*b)) {
                if building.level() > level {
                    ui.add_enabled(
                        false,
                        egui::Button::new(format!("{} (level {})", building.name(), building.level())),
                    );
                } else if ui
                    .button(format!("{} ({})", building.name(), building.cost_bits()))
                    .on_hover_text(building.about())
                    .clicked()
                {
                    bought = Some(Err(building));
                }
            }
            for animal in Animal::ALL.into_iter().filter(|a| farm.has_building(a.building())) {
                let hover = format!(
                    "Feed {}c, makes {} worth {}c every {}",
                    animal.feed_cost(),
                    animal.product().name(),
                    animal.product().sell_price(),
                    time_left(animal.produce_secs())
                );
                let full = farm.count(animal) >= ANIMALS_PER_BUILDING;
                let button = egui::Button::new(format!("{} ({})", animal.name(), animal.cost_bits()));
                if ui.add_enabled(!full, button).on_hover_text(hover).clicked() {
                    bought = Some(Ok(animal));
                }
            }
        });
        let result = match bought {
            Some(Err(building)) => {
                self.store.farm.buy_building(building).map(|()| format!("Built a {}.", building.name()))
            }
            Some(Ok(animal)) => self.store.farm.buy_animal(animal).map(|()| format!("A new {}.", animal.name())),
            None => return,
        };
        self.act(result);
    }

    fn barn(&mut self, ui: &mut egui::Ui) {
        style::section_heading(ui, "BARN");
        let farm = &self.store.farm;
        let stock: Vec<(&'static str, &'static str, u64, u64)> = goods()
            .into_iter()
            .filter_map(|(id, name, price)| farm.barn.get(id).filter(|n| **n > 0).map(|n| (id, name, *n, n * price)))
            .collect();
        if stock.is_empty() {
            hint(ui, "Empty. Harvest crops, collect goods and craft to fill it.");
            return;
        }
        // Goods an order still wants are marked, so they aren't sold by accident.
        let wanted = |id: &str| farm.orders.iter().any(|o| o.good == id);
        let mut sold = None;
        ui.horizontal_wrapped(|ui| {
            for (id, name, count, coins) in &stock {
                let mark = if wanted(id) { " *" } else { "" };
                ui.label(RichText::new(format!("{name} x{count}{mark}")).monospace());
                if ui.button(format!("Sell {coins}c")).clicked() {
                    sold = Some((*id, *name, *count));
                }
                ui.add_space(8.0);
            }
        });
        if stock.iter().any(|(id, ..)| wanted(id)) {
            hint(ui, "* an order wants this");
        }
        if let Some((id, name, count)) = sold {
            let coins = self.store.farm.sell(id);
            self.act(Ok(format!("Sold {count} {name} for {coins} Coins.")));
        }
    }

    fn almanac(&mut self, ui: &mut egui::Ui) {
        let farm = &self.store.farm;
        let all = goods();
        let found = all.iter().filter(|(id, ..)| farm.produced.contains_key(*id)).count();
        egui::CollapsingHeader::new(
            RichText::new(format!("ALMANAC  {found}/{} discovered", all.len())).size(12.0).strong(),
        )
        .id_salt("farm_almanac")
        .show(ui, |ui| {
            egui::Grid::new("farm_almanac_grid").num_columns(4).spacing([18.0, 2.0]).show(ui, |ui| {
                for (column, (id, name, price)) in all.iter().enumerate() {
                    let text = match farm.produced.get(*id) {
                        Some(n) => format!("{name:<14}{n:>5}  {price}c"),
                        None => format!("{:<14}{:>5}", "???", ""),
                    };
                    ui.label(RichText::new(text).monospace());
                    if column % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
            hint(
                ui,
                format!(
                    "Orders filled {}  ·  Lifetime Bits {}  ·  Level {} ({} XP)",
                    farm.orders_done,
                    farm.lifetime_bits,
                    level_for(farm.xp),
                    farm.xp
                ),
            );
        });
    }
}

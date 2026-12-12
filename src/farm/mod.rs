//! Network Farm: a small private farm, hidden behind About Snekkie.
//!
//! Bits are earned by using Snekkie (see [`earn`]) and buy land, plots,
//! buildings and animals; Coins come from selling goods and filling orders,
//! and buy seeds and feed. Harvests, goods, crafts and orders give
//! experience; farm levels unlock crops, buildings and recipes. Everything
//! runs on wall-clock time, so it keeps going while Snekkie is closed. The
//! farm never sees sessions, terminal contents, what the user types or the
//! clipboard: the app only reports that an earning event happened.

pub mod crops;
pub mod earn;
pub mod orders;
pub mod ranch;
pub mod store;
pub mod workshop;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use crops::{Crop, Growth, Plot};
pub use earn::{ActivityClock, ConnectionWatch, Ledger, Source};
pub use orders::{BOARD_SIZE, Order};
pub use ranch::{ANIMALS_PER_BUILDING, Animal, Building, Livestock, Mood, Product};
pub use store::FarmStore;
pub use workshop::{Job, JobState, Recipe};

/// The save file's name, beside settings.json.
pub const FARM_FILE: &str = "farm.json";

pub const STARTING_PLOTS: usize = 4;
/// Plots one field holds; buying land adds another field.
pub const PLOTS_PER_FIELD: usize = 12;
/// Bits for each extra field, in order.
pub const LAND_COSTS: [u64; 2] = [800, 2000];
pub const STARTING_COINS: u64 = 10;

/// Experience needed to reach `level`: 0, 50, 150, 300, 500, 750…
pub fn xp_for(level: u32) -> u64 {
    let level = u64::from(level.max(1));
    25 * level * (level - 1)
}

pub fn level_for(xp: u64) -> u32 {
    let mut level = 1;
    while xp_for(level + 1) <= xp {
        level += 1;
    }
    level
}

/// Everything new at exactly `level`, for the level-up note.
pub fn unlocks_at(level: u32) -> Vec<&'static str> {
    let crops = Crop::ALL.into_iter().filter(|c| c.level() == level).map(Crop::name);
    let buildings = Building::ALL.into_iter().filter(|b| b.level() == level).map(Building::name);
    let recipes = Recipe::ALL.into_iter().filter(|r| r.level() == level).map(Recipe::name);
    crops.chain(buildings).chain(recipes).collect()
}

/// Every good the barn can hold: (id, name, Coins each).
pub fn goods() -> Vec<(&'static str, &'static str, u64)> {
    let crops = Crop::ALL.into_iter().map(|c| (c.id(), c.name(), c.sell_price()));
    let products = Product::ALL.into_iter().map(|p| (p.id(), p.name(), p.sell_price()));
    let crafts = Recipe::ALL.into_iter().map(|r| (r.id(), r.name(), r.sell_price()));
    crops.chain(products).chain(crafts).collect()
}

/// Coins for one of a barn good, by id.
pub fn sell_price(id: &str) -> Option<u64> {
    goods().into_iter().find(|g| g.0 == id).map(|g| g.2)
}

/// A barn good's display name, by id.
pub fn good_name(id: &str) -> Option<&'static str> {
    goods().into_iter().find(|g| g.0 == id).map(|g| g.1)
}

/// Everything that persists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Farm {
    #[serde(default)]
    pub bits: u64,
    #[serde(default = "starting_coins")]
    pub coins: u64,
    #[serde(default)]
    pub xp: u64,
    #[serde(default = "starting_plots")]
    pub plots: Vec<Plot>,
    /// Goods waiting to be sold or delivered, by id.
    #[serde(default)]
    pub barn: BTreeMap<String, u64>,
    /// Lifetime count of each good made, for the almanac.
    #[serde(default)]
    pub produced: BTreeMap<String, u64>,
    #[serde(default)]
    pub ledger: Ledger,
    #[serde(default)]
    pub lifetime_bits: u64,
    /// Extra fields bought.
    #[serde(default)]
    pub land: u32,
    /// Building ids; unknown ones from a newer build are kept.
    #[serde(default)]
    pub buildings: BTreeSet<String>,
    #[serde(default)]
    pub animals: Vec<Livestock>,
    #[serde(default)]
    pub job: Option<Job>,
    #[serde(default)]
    pub orders: Vec<Order>,
    /// The day new orders last arrived.
    #[serde(default)]
    pub orders_day: String,
    /// Orders made so far; picks the next one.
    #[serde(default)]
    pub order_serial: u64,
    /// The day the free skip was last used.
    #[serde(default)]
    pub skipped_day: String,
    #[serde(default)]
    pub orders_done: u64,
    /// Unix seconds of the last save, so a sync can tell two copies apart.
    #[serde(default)]
    pub saved_at: i64,
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

fn starting_coins() -> u64 {
    STARTING_COINS
}

fn starting_plots() -> Vec<Plot> {
    vec![Plot::default(); STARTING_PLOTS]
}

impl Default for Farm {
    fn default() -> Self {
        Farm {
            bits: 0,
            coins: STARTING_COINS,
            xp: 0,
            plots: starting_plots(),
            barn: BTreeMap::new(),
            produced: BTreeMap::new(),
            ledger: Ledger::default(),
            lifetime_bits: 0,
            land: 0,
            buildings: BTreeSet::new(),
            animals: Vec::new(),
            job: None,
            orders: Vec::new(),
            orders_day: String::new(),
            order_serial: 0,
            skipped_day: String::new(),
            orders_done: 0,
            saved_at: 0,
            other: BTreeMap::new(),
        }
    }
}

impl Farm {
    pub fn level(&self) -> u32 {
        level_for(self.xp)
    }

    /// A Sprinkler speeds crops; a Feeder speeds animals.
    pub fn fast_crops(&self) -> bool {
        self.has_building(Building::Sprinkler)
    }

    pub fn fast_animals(&self) -> bool {
        self.has_building(Building::Feeder)
    }

    fn stock(&mut self, id: &str, xp: u64) {
        *self.barn.entry(id.into()).or_default() += 1;
        *self.produced.entry(id.into()).or_default() += 1;
        self.xp += xp;
    }

    /// Plots the land owned can hold.
    pub fn max_plots(&self) -> usize {
        PLOTS_PER_FIELD * (1 + self.land as usize)
    }

    /// Bits for the next plot, or `None` when the land is full.
    pub fn next_plot_cost(&self) -> Option<u64> {
        let owned = self.plots.len();
        (owned < self.max_plots()).then(|| 150 + 75 * owned.saturating_sub(STARTING_PLOTS) as u64)
    }

    pub fn buy_plot(&mut self) -> Result<(), String> {
        let cost = self.next_plot_cost().ok_or("The land is full. Buy more land for more plots.")?;
        if self.bits < cost {
            return Err(format!("A new plot costs {cost} Bits."));
        }
        self.bits -= cost;
        self.plots.push(Plot::default());
        Ok(())
    }

    pub fn plant(&mut self, plot: usize, crop: Crop, now: i64) -> Result<(), String> {
        if self.level() < crop.level() {
            return Err(format!("{} unlocks at farm level {}.", crop.name(), crop.level()));
        }
        let spot = self.plots.get_mut(plot).ok_or("No such plot.")?;
        if spot.crop.is_some() {
            return Err("That plot is already planted.".into());
        }
        if self.coins < crop.seed_cost() {
            return Err(format!("{} seeds cost {} Coins.", crop.name(), crop.seed_cost()));
        }
        self.coins -= crop.seed_cost();
        *spot = Plot { crop: Some(crop.id().into()), planted_at: now };
        Ok(())
    }

    /// Move a ready crop to the barn. Regrowing crops stay and start again.
    pub fn harvest(&mut self, plot: usize, now: i64) -> Result<Crop, String> {
        let fast = self.fast_crops();
        let spot = self.plots.get_mut(plot).ok_or("No such plot.")?;
        let Growth::Ready(crop) = spot.growth(now, fast) else { return Err("Nothing is ready there yet.".into()) };
        if crop.regrows() {
            spot.planted_at = now;
        } else {
            *spot = Plot::default();
        }
        self.stock(crop.id(), crop.xp());
        Ok(crop)
    }

    /// Harvest every ready plot; returns how many.
    pub fn harvest_all(&mut self, now: i64) -> usize {
        (0..self.plots.len()).filter(|&i| self.harvest(i, now).is_ok()).count()
    }

    /// Plant every empty plot with `crop` while Coins last; returns how many.
    pub fn plant_all(&mut self, crop: Crop, now: i64) -> usize {
        (0..self.plots.len()).filter(|&i| self.plots[i].crop.is_none() && self.plant(i, crop, now).is_ok()).count()
    }

    /// Bits for the next field, or `None` when all land is owned.
    pub fn next_land_cost(&self) -> Option<u64> {
        LAND_COSTS.get(self.land as usize).copied()
    }

    pub fn buy_land(&mut self) -> Result<(), String> {
        let cost = self.next_land_cost().ok_or("All the land is yours.")?;
        if self.bits < cost {
            return Err(format!("More land costs {cost} Bits."));
        }
        self.bits -= cost;
        self.land += 1;
        Ok(())
    }

    pub fn has_building(&self, building: Building) -> bool {
        self.buildings.contains(building.id())
    }

    pub fn buy_building(&mut self, building: Building) -> Result<(), String> {
        if self.has_building(building) {
            return Err(format!("You already have a {}.", building.name()));
        }
        if self.level() < building.level() {
            return Err(format!("The {} unlocks at farm level {}.", building.name(), building.level()));
        }
        if self.bits < building.cost_bits() {
            return Err(format!("A {} costs {} Bits.", building.name(), building.cost_bits()));
        }
        self.bits -= building.cost_bits();
        self.buildings.insert(building.id().into());
        Ok(())
    }

    pub fn count(&self, animal: Animal) -> usize {
        self.animals.iter().filter(|a| a.kind == animal.id()).count()
    }

    pub fn buy_animal(&mut self, animal: Animal) -> Result<(), String> {
        let home = animal.building();
        if !self.has_building(home) {
            return Err(format!("A {} needs a {} first.", animal.name(), home.name()));
        }
        if self.count(animal) >= ANIMALS_PER_BUILDING {
            return Err(format!("The {} is full.", home.name()));
        }
        if self.bits < animal.cost_bits() {
            return Err(format!("A {} costs {} Bits.", animal.name(), animal.cost_bits()));
        }
        self.bits -= animal.cost_bits();
        self.animals.push(Livestock { kind: animal.id().into(), fed_at: None });
        Ok(())
    }

    pub fn feed(&mut self, index: usize, now: i64) -> Result<Animal, String> {
        let stock = self.animals.get(index).ok_or("No such animal.")?;
        let Mood::Hungry(animal) = stock.mood(now, self.fast_animals()) else {
            return Err("That animal is not hungry.".into());
        };
        if self.coins < animal.feed_cost() {
            return Err(format!("{} feed costs {} Coins.", animal.name(), animal.feed_cost()));
        }
        self.coins -= animal.feed_cost();
        self.animals[index].fed_at = Some(now);
        Ok(animal)
    }

    /// Move a ready product to the barn; the animal is hungry again.
    pub fn collect(&mut self, index: usize, now: i64) -> Result<Product, String> {
        let fast = self.fast_animals();
        let stock = self.animals.get_mut(index).ok_or("No such animal.")?;
        let Mood::Ready(animal) = stock.mood(now, fast) else { return Err("Nothing to collect there yet.".into()) };
        stock.fed_at = None;
        let product = animal.product();
        self.stock(product.id(), animal.xp());
        Ok(product)
    }

    /// Collect everything ready, then feed every hungry animal Coins allow.
    /// Returns (collected, fed).
    pub fn tend_all(&mut self, now: i64) -> (usize, usize) {
        let collected = (0..self.animals.len()).filter(|&i| self.collect(i, now).is_ok()).count();
        let fed = (0..self.animals.len()).filter(|&i| self.feed(i, now).is_ok()).count();
        (collected, fed)
    }

    /// Whether the barn holds what `recipe` uses.
    pub fn can_craft(&self, recipe: Recipe) -> bool {
        recipe.inputs().iter().all(|(id, n)| self.barn.get(*id).copied().unwrap_or(0) >= *n)
    }

    pub fn start_craft(&mut self, recipe: Recipe, now: i64) -> Result<(), String> {
        if !self.has_building(Building::Workshop) {
            return Err("Crafting needs a Workshop.".into());
        }
        if self.level() < recipe.level() {
            return Err(format!("{} unlocks at farm level {}.", recipe.name(), recipe.level()));
        }
        if self.job.is_some() {
            return Err("The Workshop is busy.".into());
        }
        if !self.can_craft(recipe) {
            return Err(format!("{} needs {}.", recipe.name(), describe(recipe.inputs())));
        }
        for (id, n) in recipe.inputs() {
            let left = self.barn.get_mut(*id).expect("checked above");
            *left -= n;
            if *left == 0 {
                self.barn.remove(*id);
            }
        }
        self.job = Some(Job { recipe: recipe.id().into(), started_at: now });
        Ok(())
    }

    /// Take a finished craft to the barn.
    pub fn collect_craft(&mut self, now: i64) -> Result<Recipe, String> {
        let Some(JobState::Ready(recipe)) = self.job.as_ref().map(|j| j.state(now)) else {
            return Err("Nothing is ready in the Workshop.".into());
        };
        self.job = None;
        self.stock(recipe.id(), recipe.xp());
        Ok(recipe)
    }

    /// Goods an order may ask for: ones this farm can make now.
    fn orderable(&self) -> Vec<(&'static str, u64)> {
        let level = self.level();
        let crops = Crop::ALL.into_iter().filter(|c| c.level() <= level).map(|c| (c.id(), c.sell_price()));
        let products = Animal::ALL
            .into_iter()
            .filter(|a| self.count(*a) > 0)
            .map(|a| (a.product().id(), a.product().sell_price()));
        let workshop = self.has_building(Building::Workshop);
        let crafts =
            Recipe::ALL.into_iter().filter(|r| workshop && r.level() <= level).map(|r| (r.id(), r.sell_price()));
        crops.chain(products).chain(crafts).collect()
    }

    fn new_order(&mut self, today: &str) -> Option<Order> {
        self.order_serial += 1;
        orders::make_order(&self.orderable(), today, self.order_serial)
    }

    /// On a new day, retire orders that have waited too long and fill the
    /// board. Returns whether anything changed.
    pub fn refresh_orders(&mut self, today: &str) -> bool {
        if self.orders_day == today {
            return false;
        }
        self.orders_day = today.into();
        self.orders
            .retain(|o| orders::days_between(&o.day, today).is_some_and(|d| (0..orders::ORDER_DAYS).contains(&d)));
        while self.orders.len() < BOARD_SIZE {
            let Some(order) = self.new_order(today) else { break };
            self.orders.push(order);
        }
        true
    }

    pub fn fulfil(&mut self, index: usize) -> Result<Order, String> {
        let order = self.orders.get(index).ok_or("No such order.")?;
        let have = self.barn.get(&order.good).copied().unwrap_or(0);
        if have < order.count {
            let name = good_name(&order.good).unwrap_or("that");
            return Err(format!("{} wants {} {name}; the barn has {have}.", order.from, order.count));
        }
        let order = self.orders.remove(index);
        if have == order.count {
            self.barn.remove(&order.good);
        } else {
            *self.barn.get_mut(&order.good).expect("checked above") -= order.count;
        }
        self.coins += order.coins;
        self.xp += order.xp;
        self.orders_done += 1;
        Ok(order)
    }

    /// Swap one order for another, once a day.
    pub fn skip_order(&mut self, index: usize, today: &str) -> Result<(), String> {
        if self.skipped_day == today {
            return Err("One skip a day. New orders arrive tomorrow.".into());
        }
        if index >= self.orders.len() {
            return Err("No such order.".into());
        }
        let order = self.new_order(today).ok_or("No other orders today.")?;
        self.orders[index] = order;
        self.skipped_day = today.into();
        Ok(())
    }

    /// Sell everything of one good in the barn; returns the Coins earned.
    /// Unknown goods stay put.
    pub fn sell(&mut self, id: &str) -> u64 {
        let Some(price) = sell_price(id) else { return 0 };
        let count = self.barn.remove(id).unwrap_or(0);
        let coins = count * price;
        self.coins += coins;
        coins
    }

    /// Credit an earning event, within the daily cap. Returns the Bits added.
    pub fn earn(&mut self, source: Source, key: &str, now: i64, today: &str) -> u64 {
        let bits = self.ledger.award(source, key, now, today);
        self.bits += bits;
        self.lifetime_bits += bits;
        bits
    }
}

/// "3 Wheat, 2 Egg".
pub fn describe(goods: &[(&str, u64)]) -> String {
    goods.iter().map(|(id, n)| format!("{n} {}", good_name(id).unwrap_or(id))).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "2026-12-11";

    fn at_level(level: u32) -> Farm {
        Farm { xp: xp_for(level), bits: 100_000, coins: 10_000, ..Farm::default() }
    }

    #[test]
    fn plant_grow_harvest_sell() {
        let mut farm = Farm::default();
        assert_eq!((farm.coins, farm.plots.len(), farm.level()), (10, 4, 1));
        farm.plant(0, Crop::Wheat, 1000).unwrap();
        assert_eq!(farm.coins, 7);
        assert!(farm.plant(0, Crop::Radish, 1000).is_err(), "occupied");
        assert!(
            matches!(farm.plots[0].growth(1000 + 300, false), Growth::Growing(Crop::Wheat, f) if (f - 0.5).abs() < 1e-6)
        );
        assert!(farm.harvest(0, 1000 + 599).is_err());
        assert_eq!(farm.harvest(0, 1000 + 600).unwrap(), Crop::Wheat);
        assert_eq!(farm.plots[0], Plot::default());
        assert_eq!((farm.xp, farm.produced["wheat"]), (2, 1));
        assert_eq!(farm.sell("wheat"), 8);
        assert_eq!(farm.coins, 15);
        assert_eq!(farm.sell("wheat"), 0, "barn empty");
    }

    #[test]
    fn cannot_overspend_and_radish_is_free() {
        let mut farm = Farm { coins: 2, ..Farm::default() };
        assert!(farm.plant(0, Crop::Wheat, 0).is_err());
        assert_eq!(farm.coins, 2);
        farm.coins = 0;
        assert_eq!(farm.plant_all(Crop::Radish, 0), 4);
        assert_eq!(farm.harvest_all(Crop::Radish.grow_secs()), 4);
        assert!(farm.buy_plot().is_err());
        farm.bits = 150;
        farm.buy_plot().unwrap();
        assert_eq!((farm.bits, farm.plots.len(), farm.next_plot_cost()), (0, 5, Some(225)));
    }

    #[test]
    fn levels_gate_crops_buildings_and_recipes() {
        assert_eq!([0, 49, 50, 149, 150, 300, 750].map(level_for), [1, 1, 2, 2, 3, 4, 6]);
        assert_eq!(unlocks_at(3), ["Strawberry", "Sheepfold", "Workshop", "Flour", "Jam"]);
        let mut farm = Farm { bits: 10_000, coins: 100, ..Farm::default() };
        assert!(farm.plant(0, Crop::Carrot, 0).unwrap_err().contains("level 2"));
        assert!(farm.buy_building(Building::Coop).unwrap_err().contains("level 2"));
        farm.xp = 50;
        farm.plant(0, Crop::Carrot, 0).unwrap();
        farm.buy_building(Building::Coop).unwrap();
    }

    #[test]
    fn field_stops_at_the_limit_and_unknown_crops_stay() {
        let mut farm = Farm { bits: 1_000_000, ..Farm::default() };
        while farm.buy_plot().is_ok() {}
        assert_eq!((farm.plots.len(), farm.next_plot_cost()), (PLOTS_PER_FIELD, None));
        farm.plots[0].crop = Some("future_melon".into());
        assert_eq!(farm.plots[0].growth(i64::MAX / 2, false), Growth::Unknown);
        assert!(farm.harvest(0, i64::MAX / 2).is_err());
        assert!(farm.plant(0, Crop::Radish, 0).is_err());
        // A clock running backwards leaves a fresh crop at zero.
        farm.plant(1, Crop::Radish, 500).unwrap();
        assert_eq!(farm.plots[1].growth(100, false), Growth::Growing(Crop::Radish, 0.0));
    }

    #[test]
    fn land_raises_the_plot_limit() {
        let mut farm = Farm { bits: 799, ..Farm::default() };
        assert!(farm.buy_land().is_err());
        farm.bits = 100_000;
        while farm.buy_plot().is_ok() {}
        farm.buy_land().unwrap();
        assert_eq!(farm.max_plots(), 24);
        assert!(farm.buy_plot().is_ok(), "room again");
        farm.buy_land().unwrap();
        assert_eq!((farm.next_land_cost(), farm.max_plots()), (None, 36));
        assert!(farm.buy_land().is_err());
        assert_eq!(farm.bits, 100_000 - 2800 - (4..13).map(|n| 150 + 75 * (n - 4)).sum::<u64>());
    }

    #[test]
    fn strawberries_regrow_and_sprinklers_speed_crops() {
        let mut farm = at_level(4);
        farm.plant(0, Crop::Strawberry, 0).unwrap();
        let ready = Crop::Strawberry.grow_secs();
        farm.harvest(0, ready).unwrap();
        assert_eq!(farm.plots[0], Plot { crop: Some("strawberry".into()), planted_at: ready }, "still planted");
        farm.buy_building(Building::Sprinkler).unwrap();
        assert!(farm.harvest(0, ready + ready * 3 / 4 - 1).is_err());
        farm.harvest(0, ready + ready * 3 / 4).unwrap();
        assert_eq!(farm.barn["strawberry"], 2);
    }

    #[test]
    fn animals_need_a_building_feed_and_time() {
        let mut farm = Farm { bits: 1000, coins: 1, xp: xp_for(2), ..Farm::default() };
        assert!(farm.buy_animal(Animal::Chicken).unwrap_err().contains("needs a Coop"));
        farm.buy_building(Building::Coop).unwrap();
        assert!(farm.buy_building(Building::Coop).is_err(), "one of each");
        for _ in 0..ANIMALS_PER_BUILDING {
            farm.buy_animal(Animal::Chicken).unwrap();
        }
        assert!(farm.buy_animal(Animal::Chicken).unwrap_err().contains("full"));
        assert_eq!(farm.bits, 1000 - 200 - 4 * 60);
        assert_eq!(farm.animals[0].mood(0, false), Mood::Hungry(Animal::Chicken));
        assert!(farm.collect(0, 0).is_err());
        farm.feed(0, 100).unwrap();
        assert_eq!(farm.coins, 0);
        assert!(farm.feed(1, 100).unwrap_err().contains("Coins"), "no Coins for feed");
        assert!(farm.feed(0, 100).is_err(), "already fed");
        assert!(matches!(farm.animals[0].mood(250, false), Mood::Producing(Animal::Chicken, _)));
        assert_eq!(farm.collect(0, 400).unwrap(), Product::Egg);
        assert_eq!(farm.animals[0].mood(400, false), Mood::Hungry(Animal::Chicken));
        assert_eq!(farm.sell("egg"), 3);
        farm.coins = 10;
        assert_eq!(farm.tend_all(1000), (0, 4));
        assert_eq!(farm.tend_all(1000 + 300), (4, 4));
        assert_eq!((farm.barn["egg"], farm.coins), (4, 2));
        farm.animals.push(Livestock { kind: "future_llama".into(), fed_at: None });
        assert_eq!(farm.animals[4].mood(0, false), Mood::Unknown);
        assert_eq!(farm.tend_all(0), (0, 0));
        farm.barn.insert("future_cheese".into(), 3);
        assert_eq!(farm.sell("future_cheese"), 0);
        assert_eq!(farm.barn["future_cheese"], 3, "unknown goods stay");
    }

    #[test]
    fn workshop_turns_goods_into_better_ones() {
        let mut farm = at_level(3);
        farm.barn.insert("wheat".into(), 4);
        assert!(farm.start_craft(Recipe::Flour, 0).unwrap_err().contains("Workshop"));
        farm.buy_building(Building::Workshop).unwrap();
        assert!(farm.start_craft(Recipe::Cake, 0).unwrap_err().contains("level 6"));
        assert!(farm.start_craft(Recipe::Jam, 0).unwrap_err().contains("4 Strawberry"));
        farm.start_craft(Recipe::Flour, 0).unwrap();
        assert_eq!(farm.barn["wheat"], 1, "inputs used up");
        assert!(farm.start_craft(Recipe::Flour, 0).unwrap_err().contains("busy"));
        assert!(farm.collect_craft(Recipe::Flour.secs() - 1).is_err());
        let xp = farm.xp;
        assert_eq!(farm.collect_craft(Recipe::Flour.secs()).unwrap(), Recipe::Flour);
        assert_eq!((farm.barn["flour"], farm.produced["flour"], farm.xp - xp), (1, 1, Recipe::Flour.xp()));
        assert!(farm.job.is_none());
        farm.barn.insert("wheat".into(), 3);
        farm.start_craft(Recipe::Flour, 0).unwrap();
        assert!(!farm.barn.contains_key("wheat"), "emptied goods leave the barn");
    }

    #[test]
    fn orders_arrive_daily_pay_more_than_selling_and_carry_over() {
        let mut farm = Farm::default();
        assert!(farm.refresh_orders(DAY));
        assert!(!farm.refresh_orders(DAY), "once a day");
        assert_eq!(farm.orders.len(), BOARD_SIZE);
        for order in &farm.orders {
            assert!(["radish", "wheat"].contains(&order.good.as_str()), "only what level 1 can grow");
            assert!(order.coins > order.count * sell_price(&order.good).unwrap());
            assert_eq!(order.day, DAY);
        }
        let mut same = Farm::default();
        same.refresh_orders(DAY);
        assert_eq!(same.orders, farm.orders, "the same day gives the same orders");

        let order = farm.orders[0].clone();
        assert!(farm.fulfil(0).unwrap_err().contains("the barn has 0"));
        farm.barn.insert(order.good.clone(), order.count + 1);
        let coins = farm.coins;
        farm.fulfil(0).unwrap();
        assert_eq!((farm.coins - coins, farm.xp, farm.orders_done), (order.coins, order.xp, 1));
        assert_eq!(farm.barn[&order.good], 1);
        assert_eq!(farm.orders.len(), 2, "no refill until tomorrow");

        let kept = farm.orders.clone();
        farm.refresh_orders("2026-12-12");
        assert_eq!(&farm.orders[..2], &kept[..], "unfinished orders stay");
        assert_eq!(farm.orders.len(), 3);
        farm.refresh_orders("2026-12-14");
        assert!(farm.orders.iter().all(|o| o.day != DAY), "three days later they are replaced");
        assert_eq!(farm.orders.len(), 3);
    }

    #[test]
    fn one_free_skip_a_day() {
        let mut farm = Farm::default();
        farm.refresh_orders(DAY);
        let before = farm.orders[1].clone();
        farm.skip_order(1, DAY).unwrap();
        assert_ne!(farm.orders[1], before);
        assert!(farm.skip_order(0, DAY).is_err());
        farm.skip_order(0, "2026-12-12").unwrap();
        assert!(farm.skip_order(9, "2026-12-13").is_err());
    }

    #[test]
    fn goods_cover_every_crop_product_and_craft() {
        let ids: Vec<_> = goods().into_iter().map(|g| g.0).collect();
        assert_eq!(ids.len(), Crop::ALL.len() + Product::ALL.len() + Recipe::ALL.len());
        assert_eq!(
            (good_name("oil"), sell_price("cake"), sell_price("nope")),
            (Some("Sunflower oil"), Some(110), None)
        );
        for recipe in Recipe::ALL {
            let inputs: u64 = recipe.inputs().iter().map(|(id, n)| n * sell_price(id).unwrap()).sum();
            assert!(recipe.sell_price() > inputs, "{recipe:?} is worth crafting");
        }
    }
}

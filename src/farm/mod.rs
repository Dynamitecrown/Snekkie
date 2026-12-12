//! Network Farm: a small private farm, hidden behind About Snekkie.
//!
//! Bits are earned by using Snekkie (see [`earn`]) and buy land; Coins come
//! from selling crops and buy seeds. Crops grow on wall-clock time, so they
//! keep growing while Snekkie is closed. The farm never sees sessions,
//! terminal contents, what the user types or the clipboard: the app only
//! reports that an earning event happened.

pub mod earn;
pub mod store;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use earn::{ActivityClock, ConnectionWatch, Ledger, Source};
pub use store::FarmStore;

/// The save file's name, beside settings.json.
pub const FARM_FILE: &str = "farm.json";

pub const STARTING_PLOTS: usize = 4;
pub const MAX_PLOTS: usize = 12;
pub const STARTING_COINS: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crop {
    Radish,
    Wheat,
    Carrot,
    Pumpkin,
}

impl Crop {
    pub const ALL: [Crop; 4] = [Crop::Radish, Crop::Wheat, Crop::Carrot, Crop::Pumpkin];

    pub fn id(self) -> &'static str {
        match self {
            Crop::Radish => "radish",
            Crop::Wheat => "wheat",
            Crop::Carrot => "carrot",
            Crop::Pumpkin => "pumpkin",
        }
    }

    pub fn from_id(id: &str) -> Option<Crop> {
        Crop::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Crop::Radish => "Radish",
            Crop::Wheat => "Wheat",
            Crop::Carrot => "Carrot",
            Crop::Pumpkin => "Pumpkin",
        }
    }

    /// Seed price in Coins. Radish is free, so a broke farm can always restart.
    pub fn seed_cost(self) -> u64 {
        match self {
            Crop::Radish => 0,
            Crop::Wheat => 3,
            Crop::Carrot => 8,
            Crop::Pumpkin => 20,
        }
    }

    /// Seconds from planting to ready.
    pub fn grow_secs(self) -> i64 {
        match self {
            Crop::Radish => 2 * 60,
            Crop::Wheat => 10 * 60,
            Crop::Carrot => 30 * 60,
            Crop::Pumpkin => 2 * 60 * 60,
        }
    }

    /// Coins for one harvested crop.
    pub fn sell_price(self) -> u64 {
        match self {
            Crop::Radish => 2,
            Crop::Wheat => 8,
            Crop::Carrot => 22,
            Crop::Pumpkin => 70,
        }
    }

    /// The ready crop's two-character picture.
    pub fn glyph(self) -> &'static str {
        match self {
            Crop::Radish => "oo",
            Crop::Wheat => "##",
            Crop::Carrot => "VV",
            Crop::Pumpkin => "@@",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Plot {
    /// The crop growing here; unknown ids from a newer build are kept.
    #[serde(default)]
    pub crop: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub planted_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Growth {
    Empty,
    /// Fraction grown, 0.0 to below 1.0.
    Growing(Crop, f32),
    Ready(Crop),
    /// Planted by a newer build; left alone.
    Unknown,
}

impl Plot {
    pub fn growth(&self, now: i64) -> Growth {
        let Some(id) = &self.crop else { return Growth::Empty };
        let Some(crop) = Crop::from_id(id) else { return Growth::Unknown };
        // A clock set backwards never un-grows a crop past zero.
        let age = (now - self.planted_at).max(0);
        if age >= crop.grow_secs() {
            Growth::Ready(crop)
        } else {
            Growth::Growing(crop, age as f32 / crop.grow_secs() as f32)
        }
    }
}

/// Everything that persists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Farm {
    #[serde(default)]
    pub bits: u64,
    #[serde(default = "starting_coins")]
    pub coins: u64,
    #[serde(default = "starting_plots")]
    pub plots: Vec<Plot>,
    /// Harvested crops waiting to be sold, by crop id.
    #[serde(default)]
    pub barn: BTreeMap<String, u64>,
    #[serde(default)]
    pub ledger: Ledger,
    #[serde(default)]
    pub lifetime_bits: u64,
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
            plots: starting_plots(),
            barn: BTreeMap::new(),
            ledger: Ledger::default(),
            lifetime_bits: 0,
            other: BTreeMap::new(),
        }
    }
}

impl Farm {
    /// Bits for the next plot, or `None` at the limit.
    pub fn next_plot_cost(&self) -> Option<u64> {
        let owned = self.plots.len();
        (owned < MAX_PLOTS).then(|| 150 + 75 * owned.saturating_sub(STARTING_PLOTS) as u64)
    }

    pub fn buy_plot(&mut self) -> Result<(), String> {
        let cost = self.next_plot_cost().ok_or("The field is full.")?;
        if self.bits < cost {
            return Err(format!("A new plot costs {cost} Bits."));
        }
        self.bits -= cost;
        self.plots.push(Plot::default());
        Ok(())
    }

    pub fn plant(&mut self, plot: usize, crop: Crop, now: i64) -> Result<(), String> {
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

    /// Move a ready crop to the barn.
    pub fn harvest(&mut self, plot: usize, now: i64) -> Result<Crop, String> {
        let spot = self.plots.get_mut(plot).ok_or("No such plot.")?;
        let Growth::Ready(crop) = spot.growth(now) else { return Err("Nothing is ready there yet.".into()) };
        *spot = Plot::default();
        *self.barn.entry(crop.id().into()).or_default() += 1;
        Ok(crop)
    }

    /// Harvest every ready plot; returns how many.
    pub fn harvest_all(&mut self, now: i64) -> usize {
        (0..self.plots.len()).filter(|&i| self.harvest(i, now).is_ok()).count()
    }

    /// Sell everything of one crop in the barn; returns the Coins earned.
    pub fn sell(&mut self, crop: Crop) -> u64 {
        let count = self.barn.remove(crop.id()).unwrap_or(0);
        let coins = count * crop.sell_price();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plant_grow_harvest_sell() {
        let mut farm = Farm::default();
        assert_eq!((farm.coins, farm.plots.len()), (10, 4));
        farm.plant(0, Crop::Wheat, 1000).unwrap();
        assert_eq!(farm.coins, 7);
        assert!(farm.plant(0, Crop::Radish, 1000).is_err(), "occupied");
        assert!(matches!(farm.plots[0].growth(1000 + 300), Growth::Growing(Crop::Wheat, f) if (f - 0.5).abs() < 1e-6));
        assert!(farm.harvest(0, 1000 + 599).is_err());
        assert_eq!(farm.harvest(0, 1000 + 600).unwrap(), Crop::Wheat);
        assert_eq!(farm.plots[0], Plot::default());
        assert_eq!(farm.sell(Crop::Wheat), 8);
        assert_eq!(farm.coins, 15);
        assert_eq!(farm.sell(Crop::Wheat), 0, "barn empty");
    }

    #[test]
    fn cannot_overspend_and_radish_is_free() {
        let mut farm = Farm { coins: 2, ..Farm::default() };
        assert!(farm.plant(0, Crop::Wheat, 0).is_err());
        assert_eq!(farm.coins, 2);
        farm.coins = 0;
        farm.plant(0, Crop::Radish, 0).unwrap();
        assert_eq!(farm.harvest_all(Crop::Radish.grow_secs()), 1);
        assert!(farm.buy_plot().is_err());
        farm.bits = 150;
        farm.buy_plot().unwrap();
        assert_eq!((farm.bits, farm.plots.len(), farm.next_plot_cost()), (0, 5, Some(225)));
    }

    #[test]
    fn field_stops_at_the_limit_and_unknown_crops_stay() {
        let mut farm = Farm { bits: 1_000_000, ..Farm::default() };
        while farm.buy_plot().is_ok() {}
        assert_eq!((farm.plots.len(), farm.next_plot_cost()), (MAX_PLOTS, None));
        farm.plots[0].crop = Some("future_melon".into());
        assert_eq!(farm.plots[0].growth(i64::MAX / 2), Growth::Unknown);
        assert!(farm.harvest(0, i64::MAX / 2).is_err());
        assert!(farm.plant(0, Crop::Radish, 0).is_err());
        // A clock running backwards leaves a fresh crop at zero.
        farm.plant(1, Crop::Radish, 500).unwrap();
        assert_eq!(farm.plots[1].growth(100), Growth::Growing(Crop::Radish, 0.0));
    }
}

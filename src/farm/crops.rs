//! Crops and the plots they grow in. Growth runs on wall-clock time.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crop {
    Radish,
    Wheat,
    Carrot,
    Strawberry,
    Pumpkin,
    Sunflower,
    Melon,
}

impl Crop {
    pub const ALL: [Crop; 7] =
        [Crop::Radish, Crop::Wheat, Crop::Carrot, Crop::Strawberry, Crop::Pumpkin, Crop::Sunflower, Crop::Melon];

    pub fn id(self) -> &'static str {
        match self {
            Crop::Radish => "radish",
            Crop::Wheat => "wheat",
            Crop::Carrot => "carrot",
            Crop::Strawberry => "strawberry",
            Crop::Pumpkin => "pumpkin",
            Crop::Sunflower => "sunflower",
            Crop::Melon => "melon",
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
            Crop::Strawberry => "Strawberry",
            Crop::Pumpkin => "Pumpkin",
            Crop::Sunflower => "Sunflower",
            Crop::Melon => "Melon",
        }
    }

    /// Farm level needed to plant it.
    pub fn level(self) -> u32 {
        match self {
            Crop::Radish | Crop::Wheat => 1,
            Crop::Carrot => 2,
            Crop::Strawberry => 3,
            Crop::Pumpkin => 4,
            Crop::Sunflower => 5,
            Crop::Melon => 7,
        }
    }

    /// Seed price in Coins. Radish is free, so a broke farm can always restart.
    pub fn seed_cost(self) -> u64 {
        match self {
            Crop::Radish => 0,
            Crop::Wheat => 3,
            Crop::Carrot => 8,
            Crop::Strawberry => 12,
            Crop::Pumpkin => 20,
            Crop::Sunflower => 10,
            Crop::Melon => 35,
        }
    }

    /// Seconds from planting (or the last harvest, for regrowing crops) to ready.
    pub fn grow_secs(self) -> i64 {
        match self {
            Crop::Radish => 2 * 60,
            Crop::Wheat => 10 * 60,
            Crop::Carrot => 30 * 60,
            Crop::Strawberry => 20 * 60,
            Crop::Pumpkin => 2 * 60 * 60,
            Crop::Sunflower => 45 * 60,
            Crop::Melon => 3 * 60 * 60,
        }
    }

    /// Stays planted after a harvest and grows again.
    pub fn regrows(self) -> bool {
        self == Crop::Strawberry
    }

    /// Coins for one harvested crop.
    pub fn sell_price(self) -> u64 {
        match self {
            Crop::Radish => 2,
            Crop::Wheat => 8,
            Crop::Carrot => 22,
            Crop::Strawberry => 6,
            Crop::Pumpkin => 70,
            Crop::Sunflower => 30,
            Crop::Melon => 120,
        }
    }

    /// Experience for one harvest.
    pub fn xp(self) -> u64 {
        match self {
            Crop::Radish => 1,
            Crop::Wheat => 2,
            Crop::Carrot => 4,
            Crop::Strawberry => 3,
            Crop::Pumpkin => 10,
            Crop::Sunflower => 6,
            Crop::Melon => 15,
        }
    }

    /// The ready crop's two-character picture.
    pub fn glyph(self) -> &'static str {
        match self {
            Crop::Radish => "oo",
            Crop::Wheat => "##",
            Crop::Carrot => "VV",
            Crop::Strawberry => "%%",
            Crop::Pumpkin => "@@",
            Crop::Sunflower => "**",
            Crop::Melon => "()",
        }
    }
}

/// How long something takes with a 25% speed-up, or without.
pub fn boosted(secs: i64, fast: bool) -> i64 {
    if fast { secs * 3 / 4 } else { secs }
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
    /// `fast` when a Sprinkler waters the fields.
    pub fn growth(&self, now: i64, fast: bool) -> Growth {
        let Some(id) = &self.crop else { return Growth::Empty };
        let Some(crop) = Crop::from_id(id) else { return Growth::Unknown };
        let needed = boosted(crop.grow_secs(), fast);
        // A clock set backwards never un-grows a crop past zero.
        let age = (now - self.planted_at).max(0);
        if age >= needed { Growth::Ready(crop) } else { Growth::Growing(crop, age as f32 / needed as f32) }
    }

    /// Seconds until ready, 0 when ready or empty.
    pub fn secs_left(&self, now: i64, fast: bool) -> i64 {
        let Some(crop) = self.crop.as_deref().and_then(Crop::from_id) else { return 0 };
        (boosted(crop.grow_secs(), fast) - (now - self.planted_at).max(0)).max(0)
    }
}

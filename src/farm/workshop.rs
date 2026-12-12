//! The Workshop turns barn goods into more valuable ones, one job at a time.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    Flour,
    Jam,
    Sweater,
    Cheese,
    Oil,
    Cake,
}

impl Recipe {
    pub const ALL: [Recipe; 6] =
        [Recipe::Flour, Recipe::Jam, Recipe::Sweater, Recipe::Cheese, Recipe::Oil, Recipe::Cake];

    /// The good it makes; also the recipe's id.
    pub fn id(self) -> &'static str {
        match self {
            Recipe::Flour => "flour",
            Recipe::Jam => "jam",
            Recipe::Sweater => "sweater",
            Recipe::Cheese => "cheese",
            Recipe::Oil => "oil",
            Recipe::Cake => "cake",
        }
    }

    pub fn from_id(id: &str) -> Option<Recipe> {
        Recipe::ALL.into_iter().find(|r| r.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Recipe::Flour => "Flour",
            Recipe::Jam => "Jam",
            Recipe::Sweater => "Sweater",
            Recipe::Cheese => "Cheese",
            Recipe::Oil => "Sunflower oil",
            Recipe::Cake => "Cake",
        }
    }

    /// Farm level needed to make it.
    pub fn level(self) -> u32 {
        match self {
            Recipe::Flour | Recipe::Jam => 3,
            Recipe::Sweater => 4,
            Recipe::Cheese | Recipe::Oil => 5,
            Recipe::Cake => 6,
        }
    }

    /// Barn goods used up, by id.
    pub fn inputs(self) -> &'static [(&'static str, u64)] {
        match self {
            Recipe::Flour => &[("wheat", 3)],
            Recipe::Jam => &[("strawberry", 4)],
            Recipe::Sweater => &[("wool", 2)],
            Recipe::Cheese => &[("milk", 2)],
            Recipe::Oil => &[("sunflower", 2)],
            Recipe::Cake => &[("flour", 1), ("egg", 2), ("milk", 1)],
        }
    }

    pub fn secs(self) -> i64 {
        match self {
            Recipe::Flour => 10 * 60,
            Recipe::Jam => 20 * 60,
            Recipe::Sweater | Recipe::Cheese | Recipe::Oil => 30 * 60,
            Recipe::Cake => 60 * 60,
        }
    }

    pub fn sell_price(self) -> u64 {
        match self {
            Recipe::Flour => 35,
            Recipe::Jam => 40,
            Recipe::Sweater => 35,
            Recipe::Cheese => 45,
            Recipe::Oil => 85,
            Recipe::Cake => 110,
        }
    }

    pub fn xp(self) -> u64 {
        5 + self.sell_price() / 20
    }
}

/// What the Workshop is making.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Unknown ids from a newer build are kept.
    #[serde(default)]
    pub recipe: String,
    #[serde(default)]
    pub started_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JobState {
    Working(Recipe, f32),
    Ready(Recipe),
    Unknown,
}

impl Job {
    pub fn state(&self, now: i64) -> JobState {
        let Some(recipe) = Recipe::from_id(&self.recipe) else { return JobState::Unknown };
        let age = (now - self.started_at).max(0);
        if age >= recipe.secs() {
            JobState::Ready(recipe)
        } else {
            JobState::Working(recipe, age as f32 / recipe.secs() as f32)
        }
    }

    pub fn secs_left(&self, now: i64) -> i64 {
        Recipe::from_id(&self.recipe).map_or(0, |r| (r.secs() - (now - self.started_at).max(0)).max(0))
    }
}

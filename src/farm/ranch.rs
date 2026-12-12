//! Animals, the buildings that house them, and the farm's other buildings.
//! Bits buy buildings and animals; Coins buy feed. A fed animal makes one
//! product after a while, then is hungry again.

use serde::{Deserialize, Serialize};

use super::crops::boosted;

/// Each building houses this many of its animal.
pub const ANIMALS_PER_BUILDING: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Building {
    Coop,
    Fold,
    Workshop,
    Sprinkler,
    Cowshed,
    Feeder,
}

impl Building {
    pub const ALL: [Building; 6] =
        [Building::Coop, Building::Fold, Building::Workshop, Building::Sprinkler, Building::Cowshed, Building::Feeder];

    pub fn id(self) -> &'static str {
        match self {
            Building::Coop => "coop",
            Building::Fold => "fold",
            Building::Workshop => "workshop",
            Building::Sprinkler => "sprinkler",
            Building::Cowshed => "cowshed",
            Building::Feeder => "feeder",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Building::Coop => "Coop",
            Building::Fold => "Sheepfold",
            Building::Workshop => "Workshop",
            Building::Sprinkler => "Sprinkler",
            Building::Cowshed => "Cowshed",
            Building::Feeder => "Feeder",
        }
    }

    /// What it does, for the shop.
    pub fn about(self) -> String {
        match self.houses() {
            Some(animal) => format!("Houses up to {ANIMALS_PER_BUILDING} {}", animal.name()),
            None => match self {
                Building::Workshop => "Turns goods into more valuable ones".into(),
                Building::Sprinkler => "Crops grow 25% faster".into(),
                _ => "Animals produce 25% faster".into(),
            },
        }
    }

    /// Farm level needed to build it.
    pub fn level(self) -> u32 {
        match self {
            Building::Coop => 2,
            Building::Fold | Building::Workshop => 3,
            Building::Sprinkler => 4,
            Building::Cowshed => 5,
            Building::Feeder => 6,
        }
    }

    pub fn cost_bits(self) -> u64 {
        match self {
            Building::Coop => 200,
            Building::Fold => 400,
            Building::Workshop => 500,
            Building::Sprinkler | Building::Feeder => 1200,
            Building::Cowshed => 600,
        }
    }

    pub fn houses(self) -> Option<Animal> {
        match self {
            Building::Coop => Some(Animal::Chicken),
            Building::Fold => Some(Animal::Sheep),
            Building::Cowshed => Some(Animal::Cow),
            Building::Workshop | Building::Sprinkler | Building::Feeder => None,
        }
    }

    /// A three-line ASCII picture, each line seven characters wide.
    pub fn art(self) -> [&'static str; 3] {
        match self {
            Building::Coop => ["  /\\   ", " /__\\  ", " |[]|  "],
            Building::Fold => [" _____ ", " |~~~| ", " |___| "],
            Building::Cowshed => ["  /^\\  ", " /___\\ ", " || || "],
            Building::Workshop => ["  _||_ ", " |=  =|", " |_##_|"],
            Building::Sprinkler => ["  \\|/  ", " --o-- ", "   |   "],
            Building::Feeder => [" \\___/ ", "  |::| ", "  |__| "],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animal {
    Chicken,
    Sheep,
    Cow,
}

impl Animal {
    pub const ALL: [Animal; 3] = [Animal::Chicken, Animal::Sheep, Animal::Cow];

    pub fn id(self) -> &'static str {
        match self {
            Animal::Chicken => "chicken",
            Animal::Sheep => "sheep",
            Animal::Cow => "cow",
        }
    }

    pub fn from_id(id: &str) -> Option<Animal> {
        Animal::ALL.into_iter().find(|a| a.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Animal::Chicken => "Chicken",
            Animal::Sheep => "Sheep",
            Animal::Cow => "Cow",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Animal::Chicken => ">o",
            Animal::Sheep => "@~",
            Animal::Cow => "Mn",
        }
    }

    pub fn building(self) -> Building {
        match self {
            Animal::Chicken => Building::Coop,
            Animal::Sheep => Building::Fold,
            Animal::Cow => Building::Cowshed,
        }
    }

    pub fn cost_bits(self) -> u64 {
        match self {
            Animal::Chicken => 60,
            Animal::Sheep => 150,
            Animal::Cow => 250,
        }
    }

    /// Coins for one feeding.
    pub fn feed_cost(self) -> u64 {
        match self {
            Animal::Chicken => 1,
            Animal::Sheep => 3,
            Animal::Cow => 4,
        }
    }

    /// Experience for collecting one product.
    pub fn xp(self) -> u64 {
        match self {
            Animal::Chicken => 1,
            Animal::Sheep => 3,
            Animal::Cow => 4,
        }
    }

    /// Seconds from feeding to a product.
    pub fn produce_secs(self) -> i64 {
        match self {
            Animal::Chicken => 5 * 60,
            Animal::Sheep => 15 * 60,
            Animal::Cow => 20 * 60,
        }
    }

    pub fn product(self) -> Product {
        match self {
            Animal::Chicken => Product::Egg,
            Animal::Sheep => Product::Wool,
            Animal::Cow => Product::Milk,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Egg,
    Wool,
    Milk,
}

impl Product {
    pub const ALL: [Product; 3] = [Product::Egg, Product::Wool, Product::Milk];

    pub fn id(self) -> &'static str {
        match self {
            Product::Egg => "egg",
            Product::Wool => "wool",
            Product::Milk => "milk",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Product::Egg => "Egg",
            Product::Wool => "Wool",
            Product::Milk => "Milk",
        }
    }

    pub fn sell_price(self) -> u64 {
        match self {
            Product::Egg => 3,
            Product::Wool => 11,
            Product::Milk => 15,
        }
    }
}

/// One animal on the farm.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Livestock {
    /// Unknown ids from a newer build are kept.
    #[serde(default)]
    pub kind: String,
    /// Unix seconds of the last feeding; `None` while hungry.
    #[serde(default)]
    pub fed_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mood {
    Hungry(Animal),
    /// Fraction of the way to a product.
    Producing(Animal, f32),
    Ready(Animal),
    Unknown,
}

impl Livestock {
    /// `fast` when a Feeder is built.
    pub fn mood(&self, now: i64, fast: bool) -> Mood {
        let Some(animal) = Animal::from_id(&self.kind) else { return Mood::Unknown };
        let Some(fed_at) = self.fed_at else { return Mood::Hungry(animal) };
        let needed = boosted(animal.produce_secs(), fast);
        let age = (now - fed_at).max(0);
        if age >= needed { Mood::Ready(animal) } else { Mood::Producing(animal, age as f32 / needed as f32) }
    }

    /// Seconds until the product, 0 when hungry or ready.
    pub fn secs_left(&self, now: i64, fast: bool) -> i64 {
        let (Some(animal), Some(fed_at)) = (Animal::from_id(&self.kind), self.fed_at) else { return 0 };
        (boosted(animal.produce_secs(), fast) - (now - fed_at).max(0)).max(0)
    }
}

//! The order board: requests from the network's nodes for barn goods, paid
//! in Coins and experience. New orders arrive each day; unfinished ones stay
//! for a few days, so a missed day costs nothing.

use serde::{Deserialize, Serialize};

/// Orders on the board at once.
pub const BOARD_SIZE: usize = 3;
/// Days an order stays before a new day replaces it.
pub const ORDER_DAYS: i64 = 3;

const SENDERS: [&str; 10] = [
    "Router-7",
    "Core switch",
    "Edge firewall",
    "Access point 3",
    "Print server",
    "The NAS",
    "Jump host",
    "DNS resolver",
    "Lab VLAN",
    "Serial console",
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Order {
    /// Barn good id.
    #[serde(default)]
    pub good: String,
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub coins: u64,
    #[serde(default)]
    pub xp: u64,
    #[serde(default)]
    pub from: String,
    /// Local date it arrived, YYYY-MM-DD.
    #[serde(default)]
    pub day: String,
}

/// splitmix64: small, fast and good enough to pick orders.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn seed(day: &str, serial: u64) -> u64 {
    day.bytes().fold(serial, |acc, b| mix(acc ^ u64::from(b)))
}

/// An order for one of `goods` (id, sell price), chosen from the day and a
/// running serial so the same farm on the same day sees the same orders.
pub fn make_order(goods: &[(&'static str, u64)], day: &str, serial: u64) -> Option<Order> {
    if goods.is_empty() {
        return None;
    }
    let roll = seed(day, serial);
    let (good, price) = goods[(roll % goods.len() as u64) as usize];
    let (low, high) = match price {
        0..=3 => (3, 8),
        4..=15 => (2, 4),
        _ => (1, 2),
    };
    let count = low + (roll >> 16) % (high - low + 1);
    let value = count * price;
    // Worth more than selling, so orders are the better use of goods.
    let coins = (value * 3 / 2).max(value + 2);
    Some(Order {
        good: good.into(),
        count,
        coins,
        xp: 2 + coins / 8,
        from: SENDERS[((roll >> 32) % SENDERS.len() as u64) as usize].into(),
        day: day.into(),
    })
}

/// Whole days from `from` to `to`, or `None` if either isn't a date.
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    let parse = |d: &str| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok();
    Some((parse(to)? - parse(from)?).num_days())
}

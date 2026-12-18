use soroban_sdk::contracttype;

/// Basis-point denominator (100%).
pub const BPS: u32 = 10_000;

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Verdict {
    None = 0,
    Yes = 1,
    No = 2,
    Invalid = 3,
}

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum XpKind {
    Back = 0,
    Predict = 1,
    Jury = 2,
    Clip = 3,
    Tip = 4,
    Governance = 5,
}

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Role {
    Knight = 0,
    Seer = 1,
    Judge = 2,
    Bard = 3,
}

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Split {
    pub creator_bps: u32,
    pub treasury_bps: u32,
    pub community_bps: u32,
}

/// Per-`(creator, asset)` balances held by `split_vault`. `treasury` is the LIQUID part only.
#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Buckets {
    pub creator: i128,
    pub treasury: i128,
    pub community: i128,
}

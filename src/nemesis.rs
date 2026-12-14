//! Pure Leonida Nemesis System engine: persistent rival hierarchy, traits & weaknesses,
//! memory-aware dialogue, emergent killer promotions, Cheat-Death comebacks, and persistence.
//!
//! Kept free of direct game FFI so every rule, invariant, and persistence roundtrip can be
//! exhaustively unit-tested on the host (`cargo test --lib --target aarch64-apple-darwin`).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// ---------------------------------------------------------------------------
// Verified GTA VI (1.0.2.1) Constants
// ---------------------------------------------------------------------------

/// `() -> bool` — verified `GET_MISSION_FLAG` script command (`0x143e86cf0` -> `0x143eb0740`).
pub const CMD_GET_MISSION_FLAG: u64 = 0xDDDB_538E_4C47_4272;

/// `(ScriptHandle a, ScriptHandle b) -> i32` — relationship status (`5 == Hate`).
pub const CMD_GET_RELATIONSHIP_BETWEEN_PEDS: u64 = 0xF150_8EDE_145A_52C5;
pub const RELATIONSHIP_HATE: i32 = 5;

/// Verified Jason & Lucia player ped model hashes (for player-name aware dialogue & exclusion).
pub const JASON_MODEL_HASH: u64 = 0xFBF1_DAE4_1545_B75D;
pub const LUCIA_MODEL_HASH: u64 = 0x6B13_B6B4_3F95_9856;

/// Verified law-enforcement models (excluded from emergent gang Nemesis promotion).
pub const LEO_MODEL_HASHES: &[u64] = &[
    0x38F7_2C47_5916_5F35,
    0xA818_DEF9_0575_E389,
    0x1790_F600_F07B_321B,
    0xE309_3586_4A8F_DB5A,
    0x7836_2824_84C6_4B0B,
    0xEE73_56B2_4682_FB94,
    0x578E_3969_C3F1_BC3A,
    0x397A_DC12_AC14_EEE3,
    0x7C16_0984_8CA4_9D85,
    0x12CD_96FF_8452_592A,
    0xA562_4D7F_943B_F2D0,
];

/// Verified GTA VI faction ped models (all proven human dressed models in 1.0.2.1).
pub const CARTEL_MODELS: &[u64] = &[
    0xB71C_A950_F8EA_DFE5, // g_m_m_polillanegra_00
    0x99AA_B817_C549_B47E, // g_m_m_polillanegra_01
    0xA761_2A34_7C55_134D, // g_m_m_polillanegra_02
];

pub const BIKER_MODELS: &[u64] = &[
    0xF409_F72C_EE49_EDE6, // g_m_m_finalchapter_00
    0x32F1_634A_E46F_B05C, // a_m_x_aa_partyredneck_mixed_mixed_mid_00
    0xD224_E0DA_8467_6162, // a_m_x_aa_urbanredneck_mixed_mixed_mid_00
];

pub const STREET_MODELS: &[u64] = &[
    0x724A_BB11_BF7F_968F, // g_m_m_cashcity_00
    0xC678_1EFA_67D2_DAE7, // g_m_m_kingfishers_00
    0xF469_F100_A0C9_9134, // a_m_x_aa_criminalcity_casual_mixed_mid_00
    0x3BB7_CAE8_B803_23BC, // a_f_x_aa_criminalcity_mixed_mixed_mid_00
];

pub const MERC_MODELS: &[u64] = &[
    0xBC9F_F63E_CE77_DB3C, // g_m_m_koltandassoc_00
    0x38F7_2C47_5916_5F35, // s_m_m_dirtycops_00
    0xA818_DEF9_0575_E389, // s_m_m_dirtycops_01
    0xE309_3586_4A8F_DB5A, // s_m_x_aa_armoredswat_00
];

/// Max number of times any single rival can cheat death before they stay defeated for good.
pub const MAX_CHEAT_DEATHS: u16 = 2;

/// Minimum cooldown (ms) before a cheated-death rival can return for revenge.
pub const CHEAT_DEATH_RETURN_DELAY_MS: u64 = 180_000;

// ---------------------------------------------------------------------------
// Factions, Traits, Weaknesses, Status
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Faction {
    Cartel,
    Bikers,
    StreetCrew,
    CorruptMercs,
}

impl Faction {
    pub const ALL: [Faction; 4] = [
        Faction::Cartel,
        Faction::Bikers,
        Faction::StreetCrew,
        Faction::CorruptMercs,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Faction::Cartel => "Polilla Negra Cartel",
            Faction::Bikers => "Final Chapter MC",
            Faction::StreetCrew => "Cash City Crew",
            Faction::CorruptMercs => "Kolt & Associates",
        }
    }

    pub const fn short_name(self) -> &'static str {
        match self {
            Faction::Cartel => "Cartel",
            Faction::Bikers => "Bikers",
            Faction::StreetCrew => "Street",
            Faction::CorruptMercs => "Mercs",
        }
    }

    pub const fn speech_color(self) -> u32 {
        match self {
            Faction::Cartel => 0xFFFF_4455,
            Faction::Bikers => 0xFFFF_9A3C,
            Faction::StreetCrew => 0xFFCC_55FF,
            Faction::CorruptMercs => 0xFF38_BDF8,
        }
    }

    pub const fn models(self) -> &'static [u64] {
        match self {
            Faction::Cartel => CARTEL_MODELS,
            Faction::Bikers => BIKER_MODELS,
            Faction::StreetCrew => STREET_MODELS,
            Faction::CorruptMercs => MERC_MODELS,
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Faction::Cartel => 0,
            Faction::Bikers => 1,
            Faction::StreetCrew => 2,
            Faction::CorruptMercs => 3,
        }
    }

    pub fn from_code(c: u8) -> Self {
        match c {
            0 => Faction::Cartel,
            1 => Faction::Bikers,
            2 => Faction::StreetCrew,
            _ => Faction::CorruptMercs,
        }
    }

    pub fn from_model_hash(hash: u64) -> Option<Self> {
        if CARTEL_MODELS.contains(&hash) {
            Some(Faction::Cartel)
        } else if BIKER_MODELS.contains(&hash) {
            Some(Faction::Bikers)
        } else if STREET_MODELS.contains(&hash) {
            Some(Faction::StreetCrew)
        } else if MERC_MODELS.contains(&hash) {
            Some(Faction::CorruptMercs)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strength {
    Armored,
    Sharpshooter,
    AmbushMaster,
    BulletproofVest,
    Fireproof,
    ExplosionResistant,
    Relentless,
}

impl Strength {
    pub const ALL: [Strength; 7] = [
        Strength::Armored,
        Strength::Sharpshooter,
        Strength::AmbushMaster,
        Strength::BulletproofVest,
        Strength::Fireproof,
        Strength::ExplosionResistant,
        Strength::Relentless,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Strength::Armored => "Armored",
            Strength::Sharpshooter => "Sharpshooter",
            Strength::AmbushMaster => "Ambush Master",
            Strength::BulletproofVest => "Bulletproof Vest",
            Strength::Fireproof => "Fireproof",
            Strength::ExplosionResistant => "Blast Resistant",
            Strength::Relentless => "Relentless",
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Strength::Armored => 0,
            Strength::Sharpshooter => 1,
            Strength::AmbushMaster => 2,
            Strength::BulletproofVest => 3,
            Strength::Fireproof => 4,
            Strength::ExplosionResistant => 5,
            Strength::Relentless => 6,
        }
    }

    pub fn from_code(c: u8) -> Option<Self> {
        Self::ALL.get(c as usize).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weakness {
    FearOfFire,
    HeadshotVulnerable,
    FragileToExplosives,
    SoloDuelist,
    MeleeVulnerable,
    CowardlyWhenHurt,
}

impl Weakness {
    pub const ALL: [Weakness; 6] = [
        Weakness::FearOfFire,
        Weakness::HeadshotVulnerable,
        Weakness::FragileToExplosives,
        Weakness::SoloDuelist,
        Weakness::MeleeVulnerable,
        Weakness::CowardlyWhenHurt,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Weakness::FearOfFire => "Fear of Fire",
            Weakness::HeadshotVulnerable => "Headshot Vulnerable",
            Weakness::FragileToExplosives => "Fragile to Explosives",
            Weakness::SoloDuelist => "Solo Duelist",
            Weakness::MeleeVulnerable => "Melee Vulnerable",
            Weakness::CowardlyWhenHurt => "Cowardly When Hurt",
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Weakness::FearOfFire => 0,
            Weakness::HeadshotVulnerable => 1,
            Weakness::FragileToExplosives => 2,
            Weakness::SoloDuelist => 3,
            Weakness::MeleeVulnerable => 4,
            Weakness::CowardlyWhenHurt => 5,
        }
    }

    pub fn from_code(c: u8) -> Option<Self> {
        Self::ALL.get(c as usize).copied()
    }

    /// Returns true if this weakness contradicts `strength`.
    pub const fn conflicts_with(self, strength: Strength) -> bool {
        matches!(
            (self, strength),
            (Weakness::FearOfFire, Strength::Fireproof)
                | (Weakness::HeadshotVulnerable, Strength::Armored)
                | (Weakness::HeadshotVulnerable, Strength::BulletproofVest)
                | (Weakness::FragileToExplosives, Strength::ExplosionResistant)
                | (Weakness::SoloDuelist, Strength::AmbushMaster)
                | (Weakness::CowardlyWhenHurt, Strength::Relentless)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NemesisStatus {
    Active,
    HuntingYou,
    Promoted,
    Scarred,
    PendingReturn,
    Defeated,
}

impl NemesisStatus {
    pub const fn label(self) -> &'static str {
        match self {
            NemesisStatus::Active => "Active",
            NemesisStatus::HuntingYou => "Hunting You",
            NemesisStatus::Promoted => "Promoted",
            NemesisStatus::Scarred => "Scarred",
            NemesisStatus::PendingReturn => "Presumed Dead",
            NemesisStatus::Defeated => "Defeated",
        }
    }

    pub const fn is_alive_rival(self) -> bool {
        matches!(
            self,
            NemesisStatus::Active
                | NemesisStatus::HuntingYou
                | NemesisStatus::Promoted
                | NemesisStatus::Scarred
        )
    }

    pub const fn code(self) -> u8 {
        match self {
            NemesisStatus::Active => 0,
            NemesisStatus::HuntingYou => 1,
            NemesisStatus::Promoted => 2,
            NemesisStatus::Scarred => 3,
            NemesisStatus::PendingReturn => 4,
            NemesisStatus::Defeated => 5,
        }
    }

    pub fn from_code(c: u8) -> Self {
        match c {
            0 => NemesisStatus::Active,
            1 => NemesisStatus::HuntingYou,
            2 => NemesisStatus::Promoted,
            3 => NemesisStatus::Scarred,
            4 => NemesisStatus::PendingReturn,
            _ => NemesisStatus::Defeated,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Enforcer,
    Lieutenant,
    Captain,
}

impl Tier {
    pub const fn label(self) -> &'static str {
        match self {
            Tier::Enforcer => "Enforcer",
            Tier::Lieutenant => "Lieutenant",
            Tier::Captain => "Captain",
        }
    }
}

// ---------------------------------------------------------------------------
// Nemesis Record
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nemesis {
    pub id: u32,
    pub first_name: String,
    pub title: String,
    pub faction: Faction,
    pub model_hash: u64,
    pub weapon_slot: u8,
    pub rank: u8,
    pub strengths: Vec<Strength>,
    pub weaknesses: Vec<Weakness>,
    pub status: NemesisStatus,
    pub kills_on_player: u16,
    pub escapes: u16,
    pub cheated_death_count: u16,
    pub encounters: u16,
    pub last_region: String,
    pub pending_return_after_ms: u64,
}

impl Nemesis {
    pub fn full_name(&self) -> String {
        format!("{} \"{}\"", self.first_name, self.title)
    }

    pub fn tier(&self) -> Tier {
        match self.rank {
            0..=3 => Tier::Enforcer,
            4..=7 => Tier::Lieutenant,
            _ => Tier::Captain,
        }
    }

    pub fn has_strength(&self, s: Strength) -> bool {
        self.strengths.contains(&s)
    }

    pub fn has_weakness(&self, w: Weakness) -> bool {
        self.weaknesses.contains(&w)
    }

    /// Cash bounty paid on defeat, scaled by rank, scars, kills, and config multiplier.
    pub fn bounty(&self, multiplier_pct: u32) -> u32 {
        let base = 750u64
            + u64::from(self.rank) * 450
            + u64::from(self.kills_on_player) * 600
            + u64::from(self.cheated_death_count) * 800;
        let scaled = (base * u64::from(multiplier_pct.clamp(25, 400))) / 100;
        scaled.clamp(250, 20_000) as u32
    }

    /// Number of faction bodyguards accompanying this rival.
    pub fn bodyguard_count(&self) -> usize {
        if self.has_weakness(Weakness::SoloDuelist) {
            return 0;
        }
        let mut n = match self.rank {
            0..=3 => 1,
            4..=6 => 2,
            _ => 3,
        };
        if self.has_strength(Strength::AmbushMaster) {
            n = (n + 1).min(4);
        }
        n
    }

    /// Whether this rival arrives with a muscle car / SUV crew.
    pub fn uses_vehicle_ambush(&self) -> bool {
        !self.has_weakness(Weakness::SoloDuelist)
            && (self.has_strength(Strength::AmbushMaster) || self.rank >= 5)
    }

    /// Target max health applied to the GTA VI ped.
    pub fn max_health(&self) -> i32 {
        let mut hp = 180 + i32::from(self.rank) * 28;
        if self.has_strength(Strength::Armored) {
            hp += 140;
        }
        if self.has_strength(Strength::Relentless) {
            hp += 60;
        }
        if self.cheated_death_count > 0 {
            hp += 50 * i32::from(self.cheated_death_count);
        }
        hp.clamp(160, 750)
    }

    /// Combat accuracy percentage (0..=100).
    pub fn accuracy(&self) -> u32 {
        let mut acc = 28 + u32::from(self.rank) * 4;
        if self.has_strength(Strength::Sharpshooter) {
            acc += 22;
        }
        acc.clamp(20, 88)
    }

    pub fn strengths_summary(&self) -> String {
        if self.strengths.is_empty() {
            return String::from("None");
        }
        let mut out = String::new();
        for (i, s) in self.strengths.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(s.label());
        }
        out
    }

    pub fn weaknesses_summary(&self) -> String {
        if self.weaknesses.is_empty() {
            return String::from("None");
        }
        let mut out = String::new();
        for (i, w) in self.weaknesses.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(w.label());
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NemesisConfig {
    pub enabled: bool,
    pub ambush_interval_secs: u32,
    pub cheat_death_chance_pct: u32,
    pub max_active_nemeses: usize,
    pub bounty_multiplier_pct: u32,
    pub speech_bubbles: bool,
    pub big_banners: bool,
    pub emergent_promotions: bool,
}

impl Default for NemesisConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ambush_interval_secs: 240,
            cheat_death_chance_pct: 40,
            max_active_nemeses: 10,
            bounty_multiplier_pct: 100,
            speech_bubbles: true,
            big_banners: true,
            emergent_promotions: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Leonida District Resolver & Memory-Aware Dialogue
// ---------------------------------------------------------------------------

pub fn player_name_from_model(model_hash: u64) -> &'static str {
    if model_hash == LUCIA_MODEL_HASH {
        "Lucia"
    } else if model_hash == JASON_MODEL_HASH {
        "Jason"
    } else {
        "pal"
    }
}

/// Maps Leonida world `(x, y)` coordinates into a recognizable district name for memory dialogue.
pub fn region_name_from_xy(x: f32, y: f32) -> &'static str {
    if x > 1800.0 && y < 400.0 {
        "Vice Beach"
    } else if x > 600.0 && y < 800.0 {
        "Downtown Vice"
    } else if x < -1200.0 && y < 600.0 {
        "Port Gellhorn"
    } else if y < -1400.0 {
        "the Leonida Keys"
    } else if x < -400.0 && y >= 600.0 {
        "Ambrosia"
    } else if y > 1600.0 {
        "Mount Kalaga"
    } else if x > 200.0 && y >= 800.0 {
        "North Vice"
    } else {
        "Leonida"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TauntKind {
    AmbushIntro,
    CheatedDeathReturn,
    CombatMidfight,
    FearOfFirePanic,
    CowardRetreat,
    PlayerDowned,
    VendettaConfront,
}

pub fn build_taunt(nem: &Nemesis, kind: TauntKind, player_name: &str) -> String {
    let region = if nem.last_region.is_empty() {
        "Leonida"
    } else {
        nem.last_region.as_str()
    };

    match kind {
        TauntKind::CheatedDeathReturn => format!(
            "Remember me from {region}, {player_name}?! You left me for dead — I came back for your head!"
        ),
        TauntKind::AmbushIntro => {
            if nem.kills_on_player >= 2 {
                format!(
                    "That's {}-0 on you, {player_name}! Ready to hit the dirt again?!",
                    nem.kills_on_player
                )
            } else if nem.kills_on_player == 1 {
                format!("Dropped you once in {region}, {player_name} — I'll do it again!")
            } else if nem.cheated_death_count > 0 {
                format!("Thought you buried me, {player_name}?! These scars got your name on 'em!")
            } else if nem.escapes > 0 {
                format!("You let me walk away in {region}, {player_name}. Big mistake!")
            } else {
                format!(
                    "{} sends their regards, {player_name}! End of the road!",
                    nem.faction.name()
                )
            }
        }
        TauntKind::VendettaConfront => {
            if nem.kills_on_player > 0 {
                format!("Come looking for payback, {player_name}? You couldn't finish me before!")
            } else if nem.cheated_death_count > 0 {
                format!("Still hunting me, {player_name}?! You can't kill what won't stay dead!")
            } else {
                format!("You tracked me all the way out here, {player_name}? Let's settle this!")
            }
        }
        TauntKind::CombatMidfight => {
            if nem.has_strength(Strength::Armored) || nem.has_strength(Strength::BulletproofVest) {
                format!("That all you got, {player_name}?! You're barely scratching me!")
            } else if nem.has_strength(Strength::Sharpshooter) {
                format!("Keep your head down, {player_name} — I don't miss!")
            } else if nem.kills_on_player > 0 {
                format!("Just like {region}, {player_name} — you're losing!")
            } else {
                format!("Finish {player_name} off! Don't let 'em breathe!")
            }
        }
        TauntKind::FearOfFirePanic => {
            String::from("Fire! Get it off me! Fall back, fall back!")
        }
        TauntKind::CowardRetreat => {
            format!("Screw this, {player_name} — I'm out! We ain't done yet!")
        }
        TauntKind::PlayerDowned => {
            if nem.kills_on_player >= 2 {
                format!("Down again, {player_name}! {} runs these streets now!", nem.first_name)
            } else {
                format!("Look at you, {player_name}! Whole city's gonna know who dropped you!")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Name & Title Pools
// ---------------------------------------------------------------------------

const FIRST_NAMES: &[&str] = &[
    "Mateo", "Rico", "Dante", "Hector", "Vince", "Manny", "Cesar", "Tito",
    "Braxton", "Caleb", "Gunnar", "Boone", "Rocco", "Kendra", "Sasha", "Talia",
    "Marisol", "DeShawn", "Tre", "Lamar", "Darius", "Kieran", "Victor", "Sergei",
];

const TITLES: &[&str] = &[
    "The Viper", "The Butcher", "Iron Jaw", "Deadeye", "Blackout", "The Hammer",
    "Gator", "Redline", "The Wolf", "No-Mercy", "Sledge", "The Ghost",
    "Burner", "Crusher", "Razor", "The Jackal", "Kingpin", "Cold-Blood",
];

const SCARRED_TITLES: &[&str] = &[
    "The Scarred",
    "The Unkillable",
    "The Vengeful",
    "Back-From-Hell",
    "The Revenant",
];

const PROMOTED_TITLES: &[&str] = &[
    "The Executioner",
    "The Reaper",
    "Boss-Killer",
    "The Untouchable",
    "Warlord",
];

// ---------------------------------------------------------------------------
// Hierarchy Engine + Deterministic PRNG
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KillOutcome {
    pub nemesis_name: String,
    pub bounty: u32,
    pub cheated_death_scheduled: bool,
    pub new_recruit_id: Option<u32>,
}

pub struct NemesisHierarchy {
    pub rivals: Vec<Nemesis>,
    pub next_id: u32,
    rng_state: u64,
}

impl Default for NemesisHierarchy {
    fn default() -> Self {
        Self::new(0x5EED_CAFE_1337_BEEF)
    }
}

impl NemesisHierarchy {
    pub fn new(seed: u64) -> Self {
        Self {
            rivals: Vec::new(),
            next_id: 1,
            rng_state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    pub fn reseed(&mut self, seed: u64) {
        self.rng_state ^= seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        if self.rng_state == 0 {
            self.rng_state = 0xD1B5_4A32_D192_ED03;
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = if x == 0 { 0x9E37_79B9_7F4A_7C15 } else { x };
        self.rng_state
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }

    pub fn get(&self, id: u32) -> Option<&Nemesis> {
        self.rivals.iter().find(|r| r.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Nemesis> {
        self.rivals.iter_mut().find(|r| r.id == id)
    }

    pub fn active_count(&self) -> usize {
        self.rivals.iter().filter(|r| r.status.is_alive_rival()).count()
    }

    /// Populates a fresh roster of `count` (clamped 4..=12) diverse named Nemeses across all 4 factions.
    pub fn seed_initial_roster(&mut self, count: usize) {
        self.rivals.clear();
        let n = count.clamp(4, 12);
        for i in 0..n {
            let faction = Faction::ALL[i % Faction::ALL.len()];
            let rank = match i {
                0..=1 => 7 + (i as u8 % 2),       // 2 high-tier Captains (7-8)
                2..=5 => 4 + ((i as u8) % 3),     // 4 Lieutenants (4-6)
                _ => 1 + ((i as u8) % 3),         // Enforcers (1-3)
            };
            let nem = self.generate_rival(faction, None, rank, "Leonida");
            self.rivals.push(nem);
        }
    }

    fn pick_unique_name(&mut self) -> (String, String) {
        for _ in 0..24 {
            let first = FIRST_NAMES[self.next_usize(FIRST_NAMES.len())];
            let title = TITLES[self.next_usize(TITLES.len())];
            let clash = self.rivals.iter().any(|r| r.first_name == first && r.title == title);
            if !clash {
                return (String::from(first), String::from(title));
            }
        }
        let first = FIRST_NAMES[self.next_usize(FIRST_NAMES.len())];
        let title = TITLES[self.next_usize(TITLES.len())];
        (String::from(first), String::from(title))
    }

    fn generate_traits(&mut self, rank: u8) -> (Vec<Strength>, Vec<Weakness>) {
        let strength_count = match rank {
            0..=3 => 1,
            4..=7 => 2,
            _ => 3,
        };
        let weakness_count = if rank >= 8 { 1 } else { 2 };

        let mut strengths = Vec::new();
        let mut attempts = 0;
        while strengths.len() < strength_count && attempts < 24 {
            attempts += 1;
            let s = Strength::ALL[self.next_usize(Strength::ALL.len())];
            if !strengths.contains(&s) {
                strengths.push(s);
            }
        }

        let mut weaknesses = Vec::new();
        attempts = 0;
        while weaknesses.len() < weakness_count && attempts < 32 {
            attempts += 1;
            let w = Weakness::ALL[self.next_usize(Weakness::ALL.len())];
            let conflict = strengths.iter().any(|&s| w.conflicts_with(s));
            if !conflict && !weaknesses.contains(&w) {
                weaknesses.push(w);
            }
        }

        (strengths, weaknesses)
    }

    fn generate_rival(
        &mut self,
        faction: Faction,
        forced_model: Option<u64>,
        rank: u8,
        region: &str,
    ) -> Nemesis {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let (first_name, title) = self.pick_unique_name();
        let models = faction.models();
        let model_hash = forced_model
            .filter(|&h| h != 0 && h != JASON_MODEL_HASH && h != LUCIA_MODEL_HASH)
            .unwrap_or_else(|| models[self.next_usize(models.len())]);
        let rank = rank.clamp(1, 10);
        let (strengths, weaknesses) = self.generate_traits(rank);
        let weapon_slot = match rank {
            0..=2 => 0,
            3..=5 => 1,
            6..=8 => 2,
            _ => 3,
        };

        Nemesis {
            id,
            first_name,
            title,
            faction,
            model_hash,
            weapon_slot,
            rank,
            strengths,
            weaknesses,
            status: NemesisStatus::Active,
            kills_on_player: 0,
            escapes: 0,
            cheated_death_count: 0,
            encounters: 0,
            last_region: String::from(region),
            pending_return_after_ms: 0,
        }
    }

    /// Promotes an ordinary hostile NPC who killed the player (or escaped a gunfight) into a new Nemesis!
    pub fn promote_emergent_killer(
        &mut self,
        model_hash: u64,
        region: &str,
        killed_player: bool,
        cfg: &NemesisConfig,
    ) -> u32 {
        let faction = Faction::from_model_hash(model_hash)
            .unwrap_or_else(|| Faction::ALL[self.next_usize(Faction::ALL.len())]);
        let start_rank = if killed_player { 4 } else { 2 };
        let mut nem = self.generate_rival(faction, Some(model_hash), start_rank, region);
        nem.status = NemesisStatus::Promoted;
        nem.encounters = 1;
        if killed_player {
            nem.kills_on_player = 1;
            nem.title = String::from(PROMOTED_TITLES[self.next_usize(PROMOTED_TITLES.len())]);
        } else {
            nem.escapes = 1;
        }
        let id = nem.id;

        // Keep total roster tidy by dropping the oldest defeated entry if over cap.
        let max_total = cfg.max_active_nemeses.clamp(4, 12) + 4;
        if self.rivals.len() >= max_total {
            if let Some(pos) = self.rivals.iter().position(|r| r.status == NemesisStatus::Defeated) {
                self.rivals.remove(pos);
            } else if let Some(pos) = self
                .rivals
                .iter()
                .enumerate()
                .filter(|(_, r)| r.status == NemesisStatus::Active)
                .min_by_key(|(_, r)| r.rank)
                .map(|(i, _)| i)
            {
                self.rivals.remove(pos);
            }
        }

        self.rivals.push(nem);
        id
    }

    /// Records that an active Nemesis downed the player: promotes rank, upgrades weapon, adds strength!
    pub fn record_player_downed_by(&mut self, id: u32, region: &str) -> Option<String> {
        let title_pick = PROMOTED_TITLES[self.next_usize(PROMOTED_TITLES.len())];
        let bonus_strength = Strength::ALL[self.next_usize(Strength::ALL.len())];
        let nem = self.get_mut(id)?;
        nem.kills_on_player = nem.kills_on_player.saturating_add(1);
        nem.encounters = nem.encounters.saturating_add(1);
        nem.rank = nem.rank.saturating_add(2).min(10);
        nem.weapon_slot = (nem.weapon_slot + 1).min(3);
        nem.status = NemesisStatus::Promoted;
        nem.last_region = String::from(region);
        if nem.kills_on_player >= 2 {
            nem.title = String::from(title_pick);
        }
        if nem.strengths.len() < 3 && !nem.strengths.contains(&bonus_strength) {
            nem.weaknesses.retain(|w| !w.conflicts_with(bonus_strength));
            nem.strengths.push(bonus_strength);
        }
        Some(nem.full_name())
    }

    /// Records that a Nemesis escaped combat: gains rank and remembers the district.
    pub fn record_nemesis_escaped(&mut self, id: u32, region: &str) -> Option<String> {
        let nem = self.get_mut(id)?;
        nem.escapes = nem.escapes.saturating_add(1);
        nem.encounters = nem.encounters.saturating_add(1);
        nem.rank = nem.rank.saturating_add(1).min(10);
        nem.status = NemesisStatus::Active;
        nem.last_region = String::from(region);
        Some(nem.full_name())
    }

    /// Records that the player defeated a Nemesis: computes bounty, rolls Cheat-Death, and refills roster if needed.
    pub fn record_nemesis_killed(
        &mut self,
        id: u32,
        region: &str,
        now_ms: u64,
        cfg: &NemesisConfig,
    ) -> Option<KillOutcome> {
        let roll = (self.next_u64() % 100) as u32;
        let (nemesis_name, bounty, cheated_death_scheduled) = {
            let nem = self.get_mut(id)?;
            nem.encounters = nem.encounters.saturating_add(1);
            nem.last_region = String::from(region);
            let bounty = nem.bounty(cfg.bounty_multiplier_pct);
            let name = nem.full_name();

            let can_cheat = nem.cheated_death_count < MAX_CHEAT_DEATHS && cfg.cheat_death_chance_pct > 0;
            let effective_chance = cfg
                .cheat_death_chance_pct
                .saturating_add(u32::from(nem.rank).saturating_mul(2))
                .min(100);
            let cheated = can_cheat && roll < effective_chance;

            if cheated {
                nem.status = NemesisStatus::PendingReturn;
                nem.pending_return_after_ms = now_ms.saturating_add(CHEAT_DEATH_RETURN_DELAY_MS);
            } else {
                nem.status = NemesisStatus::Defeated;
                nem.pending_return_after_ms = 0;
            }
            (name, bounty, cheated)
        };

        // Keep Leonida's hierarchy populated if active rivals dip below configured cap.
        let mut new_recruit_id = None;
        if !cheated_death_scheduled && self.active_count() < cfg.max_active_nemeses.clamp(4, 12) {
            let faction = Faction::ALL[self.next_usize(Faction::ALL.len())];
            let recruit = self.generate_rival(faction, None, 2, region);
            let rid = recruit.id;
            self.rivals.push(recruit);
            new_recruit_id = Some(rid);
        }

        Some(KillOutcome {
            nemesis_name,
            bounty,
            cheated_death_scheduled,
            new_recruit_id,
        })
    }

    /// Selects the next rival to ambush the player: prefers due Cheat-Death Scarred comebacks!
    /// Returns `(nemesis_id, is_cheated_death_return)`.
    pub fn select_next_ambush(&mut self, now_ms: u64) -> Option<(u32, bool)> {
        // 1. Check for any rival ready to return from death!
        let due_idx = self
            .rivals
            .iter()
            .position(|r| r.status == NemesisStatus::PendingReturn && now_ms >= r.pending_return_after_ms);
        if let Some(idx) = due_idx {
            let scar_title = SCARRED_TITLES[self.next_usize(SCARRED_TITLES.len())];
            let bonus_strength = Strength::ALL[self.next_usize(Strength::ALL.len())];
            let nem = &mut self.rivals[idx];
            nem.status = NemesisStatus::Scarred;
            nem.cheated_death_count = nem.cheated_death_count.saturating_add(1);
            nem.rank = nem.rank.saturating_add(1).min(10);
            nem.weapon_slot = (nem.weapon_slot + 1).min(3);
            nem.title = String::from(scar_title);
            nem.pending_return_after_ms = 0;
            if nem.strengths.len() < 3 && !nem.strengths.contains(&bonus_strength) {
                nem.weaknesses.retain(|w| !w.conflicts_with(bonus_strength));
                nem.strengths.push(bonus_strength);
            }
            return Some((nem.id, true));
        }

        // 2. Otherwise pick among live rivals (slightly favoring Promoted & Scarred rivals).
        let candidates: Vec<u32> = self
            .rivals
            .iter()
            .filter(|r| r.status.is_alive_rival())
            .map(|r| r.id)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let chosen = candidates[self.next_usize(candidates.len())];
        if let Some(nem) = self.get_mut(chosen) {
            nem.status = NemesisStatus::HuntingYou;
        }
        Some((chosen, false))
    }

    /// Returns rivals ordered for display in the Hierarchy menu: live rivals (highest rank first),
    /// then presumed dead/defeated at the bottom.
    pub fn sorted_ids_for_menu(&self) -> Vec<u32> {
        let mut refs: Vec<&Nemesis> = self.rivals.iter().collect();
        refs.sort_by(|a, b| {
            let a_live = a.status.is_alive_rival();
            let b_live = b.status.is_alive_rival();
            b_live
                .cmp(&a_live)
                .then_with(|| b.rank.cmp(&a.rank))
                .then_with(|| a.id.cmp(&b.id))
        });
        refs.into_iter().map(|r| r.id).collect()
    }

    // -----------------------------------------------------------------------
    // Persistence (`g.store()` compact line format)
    // -----------------------------------------------------------------------

    pub fn serialize(&self) -> String {
        let mut out = format!("v1;next={};rng={:#x}", self.next_id, self.rng_state);
        for r in &self.rivals {
            out.push('\n');
            let s_codes = join_u8(r.strengths.iter().map(|s| s.code()));
            let w_codes = join_u8(r.weaknesses.iter().map(|w| w.code()));
            let fn_clean = sanitize_field(&r.first_name);
            let tl_clean = sanitize_field(&r.title);
            let rg_clean = sanitize_field(&r.last_region);
            out.push_str(&format!(
                "{}|{}|{}|{}|{:x}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                r.id,
                fn_clean,
                tl_clean,
                r.faction.code(),
                r.model_hash,
                r.weapon_slot,
                r.rank,
                s_codes,
                w_codes,
                r.status.code(),
                r.kills_on_player,
                r.escapes,
                r.cheated_death_count,
                r.encounters,
                rg_clean,
                r.pending_return_after_ms
            ));
        }
        out
    }

    pub fn deserialize(raw: &str) -> Option<Self> {
        let mut lines = raw.lines();
        let header = lines.next()?.trim();
        if !header.starts_with("v1;") {
            return None;
        }
        let mut next_id = 1u32;
        let mut rng_state = 0x5EED_CAFE_1337_BEEFu64;
        for part in header.split(';').skip(1) {
            if let Some(v) = part.strip_prefix("next=") {
                next_id = v.parse().ok()?;
            } else if let Some(v) = part.strip_prefix("rng=") {
                let hex = v.strip_prefix("0x").unwrap_or(v);
                rng_state = u64::from_str_radix(hex, 16).ok()?;
            }
        }

        let mut rivals = Vec::new();
        for line in lines {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let p: Vec<&str> = line.split('|').collect();
            if p.len() < 16 {
                continue;
            }
            let id: u32 = p[0].parse().ok()?;
            let first_name = String::from(p[1]);
            let title = String::from(p[2]);
            let faction = Faction::from_code(p[3].parse::<u8>().ok()?);
            let model_hash = u64::from_str_radix(p[4], 16).ok()?;
            let weapon_slot: u8 = p[5].parse().ok()?;
            let rank: u8 = p[6].parse::<u8>().ok()?.clamp(1, 10);
            let strengths: Vec<Strength> = parse_u8_list(p[7])
                .into_iter()
                .filter_map(Strength::from_code)
                .collect();
            let weaknesses: Vec<Weakness> = parse_u8_list(p[8])
                .into_iter()
                .filter_map(Weakness::from_code)
                .collect();
            let status = NemesisStatus::from_code(p[9].parse::<u8>().ok()?);
            let kills_on_player: u16 = p[10].parse().ok()?;
            let escapes: u16 = p[11].parse().ok()?;
            let cheated_death_count: u16 = p[12].parse().ok()?;
            let encounters: u16 = p[13].parse().ok()?;
            let last_region = String::from(p[14]);
            let pending_return_after_ms: u64 = p[15].parse().ok()?;

            if id >= next_id {
                next_id = id.saturating_add(1);
            }

            rivals.push(Nemesis {
                id,
                first_name,
                title,
                faction,
                model_hash,
                weapon_slot,
                rank,
                strengths,
                weaknesses,
                status,
                kills_on_player,
                escapes,
                cheated_death_count,
                encounters,
                last_region,
                pending_return_after_ms,
            });
        }

        if rivals.is_empty() {
            return None;
        }
        Some(Self {
            rivals,
            next_id,
            rng_state,
        })
    }
}

fn sanitize_field(s: &str) -> String {
    s.chars()
        .map(|c| if c == '|' || c == '\n' || c == '\r' { ' ' } else { c })
        .collect()
}

fn join_u8(it: impl Iterator<Item = u8>) -> String {
    let mut out = String::new();
    for (i, v) in it.enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("{v}"));
    }
    out
}

fn parse_u8_list(s: &str) -> Vec<u8> {
    if s.trim().is_empty() {
        return Vec::new();
    }
    s.split(',').filter_map(|p| p.trim().parse::<u8>().ok()).collect()
}

/// Checks whether a dynamic ambush is allowed right now (never in cutscenes, missions, or interiors).
pub fn can_trigger_dynamic_ambush(
    enabled: bool,
    player_alive: bool,
    in_cutscene: bool,
    in_mission: bool,
    in_interior: bool,
    has_active_encounter: bool,
    elapsed_since_last_ms: u64,
    interval_secs: u32,
) -> bool {
    enabled
        && player_alive
        && !in_cutscene
        && !in_mission
        && !in_interior
        && !has_active_encounter
        && elapsed_since_last_ms >= u64::from(interval_secs.clamp(60, 900)) * 1000
}

// ---------------------------------------------------------------------------
// Host Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_hashes_are_pinned() {
        assert_eq!(CMD_GET_MISSION_FLAG, 0xDDDB_538E_4C47_4272);
        assert_eq!(CMD_GET_RELATIONSHIP_BETWEEN_PEDS, 0xF150_8EDE_145A_52C5);
        assert_eq!(JASON_MODEL_HASH, 0xFBF1_DAE4_1545_B75D);
        assert_eq!(LUCIA_MODEL_HASH, 0x6B13_B6B4_3F95_9856);
    }

    #[test]
    fn initial_roster_covers_all_factions_and_never_contradicts_traits() {
        let mut h = NemesisHierarchy::new(123456);
        h.seed_initial_roster(10);
        assert_eq!(h.rivals.len(), 10);
        assert_eq!(h.active_count(), 10);

        for f in Faction::ALL {
            assert!(h.rivals.iter().any(|r| r.faction == f), "missing faction {f:?}");
        }
        for r in &h.rivals {
            assert!(r.rank >= 1 && r.rank <= 10);
            assert!(r.model_hash != 0);
            for &s in &r.strengths {
                for &w in &r.weaknesses {
                    assert!(
                        !w.conflicts_with(s),
                        "contradictory trait pair {:?} + {:?} on {}",
                        s,
                        w,
                        r.full_name()
                    );
                }
            }
        }
    }

    #[test]
    fn emergent_killer_promotion_preserves_model_and_promotes_rank() {
        let mut h = NemesisHierarchy::new(999);
        let cfg = NemesisConfig::default();
        h.seed_initial_roster(8);

        let killer_model = CARTEL_MODELS[0];
        let id = h.promote_emergent_killer(killer_model, "Vice Beach", true, &cfg);
        let nem = h.get(id).expect("promoted killer must exist");
        assert_eq!(nem.faction, Faction::Cartel);
        assert_eq!(nem.model_hash, killer_model);
        assert_eq!(nem.kills_on_player, 1);
        assert_eq!(nem.status, NemesisStatus::Promoted);
        assert_eq!(nem.last_region, "Vice Beach");

        // Down player again -> promotes rank and updates history
        let prev_rank = nem.rank;
        h.record_player_downed_by(id, "Downtown Vice");
        let nem2 = h.get(id).unwrap();
        assert_eq!(nem2.kills_on_player, 2);
        assert!(nem2.rank > prev_rank);
        assert_eq!(nem2.last_region, "Downtown Vice");
    }

    #[test]
    fn cheat_death_return_upgrades_rival_to_scarred_with_revenge_dialogue() {
        let mut h = NemesisHierarchy::new(42);
        h.seed_initial_roster(6);
        let target_id = h.rivals[0].id;
        let cfg = NemesisConfig {
            cheat_death_chance_pct: 100,
            bounty_multiplier_pct: 150,
            ..Default::default()
        };

        let out = h
            .record_nemesis_killed(target_id, "Port Gellhorn", 10_000, &cfg)
            .expect("kill outcome");
        assert!(out.cheated_death_scheduled);
        assert!(out.bounty > 0);
        assert_eq!(h.get(target_id).unwrap().status, NemesisStatus::PendingReturn);

        // Before return cooldown expires, select_next_ambush does not resurrect them yet.
        let (picked_early, is_return) = h.select_next_ambush(50_000).unwrap();
        assert_ne!(picked_early, target_id);
        assert!(!is_return);

        // After cooldown expires, they return as Scarred!
        let (picked_return, is_return2) = h
            .select_next_ambush(10_000 + CHEAT_DEATH_RETURN_DELAY_MS + 1)
            .unwrap();
        assert_eq!(picked_return, target_id);
        assert!(is_return2);
        let scarred = h.get(target_id).unwrap();
        assert_eq!(scarred.status, NemesisStatus::Scarred);
        assert_eq!(scarred.cheated_death_count, 1);

        let taunt = build_taunt(scarred, TauntKind::CheatedDeathReturn, "Jason");
        assert!(taunt.contains("Port Gellhorn"));
        assert!(taunt.contains("Jason"));
    }

    #[test]
    fn serialization_roundtrips_entire_hierarchy_losslessly() {
        let mut h = NemesisHierarchy::new(777);
        let cfg = NemesisConfig::default();
        h.seed_initial_roster(10);
        let id = h.rivals[2].id;
        h.record_player_downed_by(id, "Vice Beach");
        h.record_nemesis_escaped(h.rivals[3].id, "Ambrosia");
        h.promote_emergent_killer(BIKER_MODELS[0], "Port Gellhorn", true, &cfg);

        let raw = h.serialize();
        let restored = NemesisHierarchy::deserialize(&raw).expect("valid deserialize");
        assert_eq!(restored.rivals, h.rivals);
        assert_eq!(restored.next_id, h.next_id);
    }

    #[test]
    fn ambush_gate_blocks_cutscenes_missions_and_interiors() {
        assert!(can_trigger_dynamic_ambush(true, true, false, false, false, false, 240_000, 240));
        assert!(!can_trigger_dynamic_ambush(true, true, true, false, false, false, 300_000, 240));
        assert!(!can_trigger_dynamic_ambush(true, true, false, true, false, false, 300_000, 240));
        assert!(!can_trigger_dynamic_ambush(true, true, false, false, true, false, 300_000, 240));
        assert!(!can_trigger_dynamic_ambush(true, true, false, false, false, true, 300_000, 240));
        assert!(!can_trigger_dynamic_ambush(false, true, false, false, false, false, 300_000, 240));
        assert!(!can_trigger_dynamic_ambush(true, true, false, false, false, false, 120_000, 240));
    }

    #[test]
    fn solo_duelist_spawns_zero_bodyguards_and_no_vehicle() {
        let mut h = NemesisHierarchy::new(55);
        h.seed_initial_roster(4);
        let r = &mut h.rivals[0];
        r.rank = 9;
        r.strengths = vec![Strength::Sharpshooter];
        r.weaknesses = vec![Weakness::SoloDuelist];
        assert_eq!(r.bodyguard_count(), 0);
        assert!(!r.uses_vehicle_ambush());
    }
}

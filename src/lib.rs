//! Leonida Nemesis (`viper_nemesis.dll`)
//!
//! Shadow-of-Mordor-style persistent Nemesis System for GTA VI:
//! - Persistent hierarchy of named Captains, Lieutenants, and Enforcers across 4 Leonida factions
//!   (Polilla Negra Cartel, Final Chapter MC, Cash City Crew, Kolt & Associates).
//! - Real combat Strengths & exploitable Weaknesses (Fear of Fire, Cowardly When Hurt, Armored,
//!   Sharpshooter, Ambush Master, Solo Duelist, etc.).
//! - Emergent killer promotion when hostile NPCs down the player.
//! - Dynamic free-roam ambushes (automatically suppressed during cutscenes and story missions),
//!   memory-aware world-space Speech Bubbles, dramatic banners, Cheat-Death Scarred comebacks,
//!   and Mark & Hunt Vendetta missions with cash bounties.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod nemesis;

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::commands::Args;
use viper::menu::{Event, Menu, MenuHandler, Page, Row};
use viper::query::Hits;
use viper::speech::{self, SayOpts, Style};
use viper::{
    Blip, BlipType, Chord, DamageType, Game, Key, Mod, Model, Ped, Relationship,
    RelationshipGroup, Result, ScriptHandle, Vec3, Weapon,
};

use crate::nemesis::{
    build_taunt, can_trigger_dynamic_ambush, player_name_from_model, region_name_from_xy,
    Nemesis, NemesisConfig, NemesisHierarchy, NemesisStatus, Strength, TauntKind, Weakness,
    CMD_GET_MISSION_FLAG, CMD_GET_RELATIONSHIP_BETWEEN_PEDS, JASON_MODEL_HASH, LEO_MODEL_HASHES,
    LUCIA_MODEL_HASH, RELATIONSHIP_HATE,
};

#[cfg(not(test))]
viper::register!(register);

const TICK_MS: u64 = 400;
const TAUNT_COOLDOWN_MS: u64 = 14_000;
const ESCAPE_DISTANCE: f32 = 220.0;
const HUNT_ENGAGE_DISTANCE: f32 = 55.0;
const FEAR_FIRE_RADIUS: f32 = 10.0;

// Store keys (`g.store()`).
const STORE_HIERARCHY: &str = "hierarchy_v1";

// Menu page IDs.
const PAGE_MAIN: u32 = 1;
const PAGE_DOSSIER: u32 = 2;
const PAGE_SETTINGS: u32 = 3;

const RING_DIRS: [(f32, f32); 8] = [
    (1.0, 0.0),
    (0.7071, 0.7071),
    (0.0, 1.0),
    (-0.7071, 0.7071),
    (-1.0, 0.0),
    (-0.7071, -0.7071),
    (0.0, -1.0),
    (0.7071, -0.7071),
];

// ---------------------------------------------------------------------------
// Active Encounter & Runtime State
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EncounterMode {
    Ambush,
    VendettaHunt,
}

struct ActiveEncounter {
    nemesis_id: u32,
    mode: EncounterMode,
    ped_handle: ScriptHandle,
    ped_blip: Option<Blip>,
    guard_blips: Vec<Blip>,
    started_ms: u64,
    last_taunt_ms: u64,
    engaged: bool,
    fire_panicked: bool,
    coward_fleeing: bool,
}

struct PendingSpawn {
    nemesis_id: u32,
    mode: EncounterMode,
    is_cheated_death_return: bool,
    retries_left: u8,
}

struct ModState {
    cfg: NemesisConfig,
    hierarchy: NemesisHierarchy,
    active: Option<ActiveEncounter>,
    pending_spawn: Option<PendingSpawn>,
    last_ambush_ms: u64,
    was_player_alive: bool,
    /// Last hostile non-LEO human ped model seen near the player (for emergent killer promotion).
    last_hostile_npc_model: Option<u64>,
    last_hostile_seen_ms: u64,
    /// Catalog-derived muscle/SUV vehicle models for Ambush Master & high-rank crews.
    crew_vehicles: Vec<Model>,
    /// Currently selected rival ID in the Dossier submenu.
    selected_dossier_id: Option<u32>,
    /// Cached menu rival IDs in displayed order.
    menu_rival_ids: Vec<u32>,
}

impl Default for ModState {
    fn default() -> Self {
        Self {
            cfg: NemesisConfig::default(),
            hierarchy: NemesisHierarchy::default(),
            active: None,
            pending_spawn: None,
            last_ambush_ms: 0,
            was_player_alive: true,
            last_hostile_npc_model: None,
            last_hostile_seen_ms: 0,
            crew_vehicles: Vec::new(),
            selected_dossier_id: None,
            menu_rival_ids: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Verified GTA VI Native Helpers & World Utilities
// ---------------------------------------------------------------------------

fn get_mission_flag(g: &Game<'_>) -> bool {
    // SAFETY: 0xDDDB_538E_4C47_4272 verified in 1.0.2.1 (wrapper 0x143e86cf0): () -> bool.
    unsafe { g.call_by_hash(CMD_GET_MISSION_FLAG, &Args::new(), 1) }
        .is_some_and(|r| r.bool())
}

fn get_relationship_between_peds(
    g: &Game<'_>,
    ped_a: ScriptHandle,
    ped_b: ScriptHandle,
) -> Option<i32> {
    let mut a = Args::new();
    a.handle(ped_a).handle(ped_b);
    // SAFETY: 0xF150_8EDE_145A_52C5 verified in 1.0.2.1: (Handle, Handle) -> i32.
    let res = unsafe { g.call_by_hash(CMD_GET_RELATIONSHIP_BETWEEN_PEDS, &a, 1) }?;
    Some(res.i32())
}

fn resolve_ground_z(g: &Game<'_>, x: f32, y: f32, fallback_z: f32) -> f32 {
    let from = Vec3::new(x, y, fallback_z + 35.0);
    let to = Vec3::new(x, y, fallback_z - 35.0);
    if let Ok(Some(hit)) = g.raycast(from, to, Hits::MAP, None) {
        if hit.position.z.is_finite() {
            return hit.position.z + 0.6;
        }
    }
    fallback_z + 0.5
}

fn dist_xy(a: Vec3, b: Vec3) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let d2 = dx * dx + dy * dy;
    if d2 <= 0.0001 {
        return 0.0;
    }
    // Fast Newton-Raphson sqrt without external crates.
    let mut x = d2;
    let mut i = 0;
    while i < 8 {
        x = 0.5 * (x + d2 / x);
        i += 1;
    }
    x
}

fn hostile_relationship_group(g: &Game<'_>) -> Option<RelationshipGroup> {
    const CANDIDATES: &[&str] = &[
        "HATES_PLAYER",
        "CRIMINAL",
        "GANG_1",
        "GANG_2",
        "MISSION_2",
        "AGGRESSIVE_INVESTIGATE",
    ];
    for name in CANDIDATES {
        let grp = RelationshipGroup::from_name(name);
        if g.has_relationship_group(grp) {
            let _ = g.set_relationship_both(grp, RelationshipGroup::PLAYER, Relationship::Hate);
            return Some(grp);
        }
    }
    None
}

fn pick_weapon_for_slot(g: &Game<'_>, slot: u8, sharpshooter: bool) -> Option<Weapon> {
    let weapons = g.weapons();
    let wants: &[&str] = if sharpshooter {
        &["rifle", "sniper", "smg", "pistol"]
    } else {
        match slot {
            0 => &["pistol", "smg", "rifle"],
            1 => &["smg", "shotgun", "pistol"],
            2 => &["rifle", "shotgun", "smg"],
            _ => &["rifle", "mg", "shotgun", "smg"],
        }
    };
    wants
        .iter()
        .find_map(|tag| {
            weapons
                .iter()
                .find(|w| w.group.to_ascii_lowercase().contains(tag))
        })
        .or_else(|| weapons.first())
        .map(|w| w.weapon)
}

fn index_crew_vehicles(g: &Game<'_>, st: &mut ModState) {
    st.crew_vehicles.clear();
    for vm in g.vehicle_models() {
        let low = vm.name.to_ascii_lowercase();
        if low.contains("gauntlet")
            || low.contains("dominator")
            || low.contains("granger")
            || low.contains("cavalcade")
            || low.contains("buffalo")
            || low.contains("baller")
            || low.contains("sultan")
            || low.contains("sabre")
            || low.contains("vigero")
            || low.contains("mesa")
        {
            st.crew_vehicles.push(vm.model);
        }
    }
    if st.crew_vehicles.is_empty() {
        for m in viper::vehicle::CHEAT_TABLE {
            st.crew_vehicles.push(m);
        }
    }
}

fn speak_nemesis(g: &Game<'_>, ped: &Ped<'_>, nem: &Nemesis, text: &str, cfg: &NemesisConfig) {
    if !cfg.speech_bubbles || text.is_empty() {
        return;
    }
    let name = nem.full_name();
    let opts = SayOpts::new()
        .name(&name)
        .color(nem.faction.speech_color())
        .secs(5.5);
    let _ = speech::say(g, ped, text, opts);
}

// ---------------------------------------------------------------------------
// Config & Hierarchy Persistence
// ---------------------------------------------------------------------------

fn load_state(g: &Game<'_>, st: &mut ModState) {
    let s = g.settings();
    if let Some(v) = s.get_bool("enabled") {
        st.cfg.enabled = v;
    }
    if let Some(v) = s.get_u64("ambush_interval_secs") {
        st.cfg.ambush_interval_secs = (v as u32).clamp(60, 900);
    }
    if let Some(v) = s.get_u64("cheat_death_chance_pct") {
        st.cfg.cheat_death_chance_pct = (v as u32).clamp(0, 100);
    }
    if let Some(v) = s.get_u64("max_active_nemeses") {
        st.cfg.max_active_nemeses = (v as usize).clamp(4, 12);
    }
    if let Some(v) = s.get_u64("bounty_multiplier_pct") {
        st.cfg.bounty_multiplier_pct = (v as u32).clamp(25, 400);
    }
    if let Some(v) = s.get_bool("speech_bubbles") {
        st.cfg.speech_bubbles = v;
    }
    if let Some(v) = s.get_bool("big_banners") {
        st.cfg.big_banners = v;
    }
    if let Some(v) = s.get_bool("emergent_promotions") {
        st.cfg.emergent_promotions = v;
    }

    let force_reset = s.get_bool("reset_hierarchy").unwrap_or(false);
    if force_reset {
        let _ = s.set("reset_hierarchy", false);
        let _ = s.save();
    }

    let store = g.store();
    if !force_reset {
        if let Some(raw) = store.get(STORE_HIERARCHY) {
            if let Some(h) = NemesisHierarchy::deserialize(&raw) {
                st.hierarchy = h;
                return;
            }
        }
    }

    // Seed fresh persistent hierarchy.
    st.hierarchy = NemesisHierarchy::new(g.now_ms() ^ 0xA5A5_1337_C0DE_0001);
    st.hierarchy.seed_initial_roster(st.cfg.max_active_nemeses);
    save_hierarchy(g, &st.hierarchy);
}

fn save_config(g: &Game<'_>, cfg: &NemesisConfig) {
    let s = g.settings();
    let _ = s.set("enabled", cfg.enabled);
    let _ = s.set("ambush_interval_secs", cfg.ambush_interval_secs);
    let _ = s.set("cheat_death_chance_pct", cfg.cheat_death_chance_pct);
    let _ = s.set("max_active_nemeses", cfg.max_active_nemeses);
    let _ = s.set("bounty_multiplier_pct", cfg.bounty_multiplier_pct);
    let _ = s.set("speech_bubbles", cfg.speech_bubbles);
    let _ = s.set("big_banners", cfg.big_banners);
    let _ = s.set("emergent_promotions", cfg.emergent_promotions);
    let _ = s.save();
}

fn save_hierarchy(g: &Game<'_>, hierarchy: &NemesisHierarchy) {
    let raw = hierarchy.serialize();
    let _ = g.store().set(STORE_HIERARCHY, &raw);
}

// ---------------------------------------------------------------------------
// Spawning & Applying Real Strengths / Weaknesses
// ---------------------------------------------------------------------------

fn apply_nemesis_traits_to_ped(ped: &Ped<'_>, nem: &Nemesis) {
    let hp = nem.max_health();
    let _ = ped.set_max_health(hp);
    let _ = ped.set_health(hp);
    let _ = ped.set_accuracy(nem.accuracy());

    // Bullet damage multiplier (Armored / BulletproofVest vs HeadshotVulnerable)
    if nem.has_strength(Strength::BulletproofVest) {
        let _ = ped.set_damage_multiplier(DamageType::BULLET, 0.55);
        let _ = ped.set_can_ragdoll(false);
    } else if nem.has_strength(Strength::Armored) {
        let _ = ped.set_damage_multiplier(DamageType::BULLET, 0.70);
    } else if nem.has_weakness(Weakness::HeadshotVulnerable) {
        let _ = ped.set_damage_multiplier(DamageType::BULLET, 1.40);
        let _ = ped.set_can_ragdoll(true);
    }

    // Fire traits
    if nem.has_strength(Strength::Fireproof) {
        let _ = ped.set_proof(DamageType::FIRE, true);
    } else if nem.has_weakness(Weakness::FearOfFire) {
        let _ = ped.set_damage_multiplier(DamageType::FIRE, 2.5);
    }

    // Explosive traits
    if nem.has_strength(Strength::ExplosionResistant) {
        let _ = ped.set_damage_multiplier(DamageType::EXPLOSION, 0.40);
    } else if nem.has_weakness(Weakness::FragileToExplosives) {
        let _ = ped.set_damage_multiplier(DamageType::EXPLOSION, 2.5);
    }

    // Melee vulnerability
    if nem.has_weakness(Weakness::MeleeVulnerable) {
        let _ = ped.set_damage_multiplier(DamageType::MELEE, 3.0);
    }
}

fn cleanup_encounter(g: &Game<'_>, enc: ActiveEncounter) {
    if let Some(b) = enc.ped_blip {
        let _ = g.remove_blip(b);
    }
    for b in enc.guard_blips {
        let _ = g.remove_blip(b);
    }
    if let Some(p) = g.ped_from_handle(enc.ped_handle) {
        let _ = speech::clear(g, &p);
    }
}

fn spawn_nemesis_encounter(
    g: &Game<'_>,
    st: &mut ModState,
    nemesis_id: u32,
    mode: EncounterMode,
    is_cheated_death_return: bool,
) -> Result<()> {
    if let Some(old) = st.active.take() {
        cleanup_encounter(g, old);
    }

    let me = g.player()?;
    let me_pos = me.position()?;
    let player_model = me.model().map(|m| m.hash()).unwrap_or(0);
    let player_name = player_name_from_model(player_model);

    let nem = st
        .hierarchy
        .get(nemesis_id)
        .cloned()
        .ok_or(viper::Error::NotFound)?;

    let spawn_dist = match mode {
        EncounterMode::Ambush => 34.0,
        EncounterMode::VendettaHunt => 125.0,
    };
    let dir_idx = ((g.now_ms() as usize) ^ (nemesis_id as usize)) % RING_DIRS.len();
    let (dx, dy) = RING_DIRS[dir_idx];
    let cx = me_pos.x + dx * spawn_dist;
    let cy = me_pos.y + dy * spawn_dist;
    let cz = resolve_ground_z(g, cx, cy, me_pos.z);
    let center = Vec3::new(cx, cy, cz);

    // Spawn the Nemesis Captain ped using their persistent GTA VI ped model hash.
    let boss_model = Model::from_hash(nem.model_hash);
    let boss_ped = g.spawn_ped(boss_model, center, 0.0).or_else(|_| {
        // Fallback to first verified faction model if an emergent NPC model failed to stream.
        g.spawn_ped(Model::from_hash(nem.faction.models()[0]), center, 0.0)
    })?;

    let grp = hostile_relationship_group(g);
    if let Some(gr) = grp {
        let _ = boss_ped.set_relationship_group(gr);
    }

    apply_nemesis_traits_to_ped(&boss_ped, &nem);

    if let Some(w) = pick_weapon_for_slot(g, nem.weapon_slot, nem.has_strength(Strength::Sharpshooter)) {
        let _ = g.give_weapon(&boss_ped, w, 400);
        let _ = boss_ped.select_weapon(w);
    }

    let _ = boss_ped.fight_nearby(me_pos, 160.0);

    let boss_blip = g.add_blip_on_ped(BlipType::ENEMY, &boss_ped).ok();
    if let Some(b) = boss_blip {
        let _ = g.set_blip_style(b, BlipType::RED, true);
        let _ = g.set_blip_style(b, BlipType::FLASH, true);
        let _ = g.set_blip_name(b, &nem.full_name());
    }

    // Spawn crew muscle car / SUV if Ambush Master or Rank >= 5 (and not Solo Duelist).
    let mut vehicle_handle = None;
    if nem.uses_vehicle_ambush() && !st.crew_vehicles.is_empty() {
        let veh_model = st.crew_vehicles[(nemesis_id as usize) % st.crew_vehicles.len()];
        let vx = cx + dy * 6.0;
        let vy = cy - dx * 6.0;
        let vz = resolve_ground_z(g, vx, vy, cz);
        if let Ok(veh) = g.spawn_vehicle(veh_model, Vec3::new(vx, vy, vz), 0.0) {
            vehicle_handle = veh.entity().handle().ok();
        }
    }

    // Spawn faction bodyguards (0 for Solo Duelist, 1-4 based on Rank & AmbushMaster).
    let guard_count = nem.bodyguard_count();
    let guard_weapon = pick_weapon_for_slot(g, nem.weapon_slot.saturating_sub(1), false);
    let faction_models = nem.faction.models();
    let mut guard_handles = Vec::new();
    let mut guard_blips = Vec::new();

    for i in 0..guard_count {
        let (gx_d, gy_d) = RING_DIRS[(dir_idx + i * 2 + 1) % RING_DIRS.len()];
        let gx = cx + gx_d * (4.0 + i as f32 * 1.5);
        let gy = cy + gy_d * (4.0 + i as f32 * 1.5);
        let gz = resolve_ground_z(g, gx, gy, cz);
        let gmodel = Model::from_hash(faction_models[i % faction_models.len()]);
        if let Ok(gp) = g.spawn_ped(gmodel, Vec3::new(gx, gy, gz), 0.0) {
            if let Some(gr) = grp {
                let _ = gp.set_relationship_group(gr);
            }
            if let Some(gw) = guard_weapon {
                let _ = g.give_weapon(&gp, gw, 240);
                let _ = gp.select_weapon(gw);
            }
            let _ = gp.set_accuracy(25 + u32::from(nem.rank) * 2);
            let _ = gp.fight_nearby(me_pos, 160.0);
            if let Ok(gb) = g.add_blip_on_ped(BlipType::ENEMY, &gp) {
                let _ = g.set_blip_style(gb, BlipType::RED, true);
                guard_blips.push(gb);
            }
            if let Ok(gh) = gp.entity().handle() {
                guard_handles.push(gh);
            }
        }
    }

    let ped_handle = boss_ped.entity().handle()?;
    let now_ms = g.now_ms();

    // Update rival status & save.
    if let Some(r) = st.hierarchy.get_mut(nemesis_id) {
        if !is_cheated_death_return {
            r.status = NemesisStatus::HuntingYou;
        }
    }
    save_hierarchy(g, &st.hierarchy);

    // Dramatic entrance presentation!
    let taunt_kind = if is_cheated_death_return {
        TauntKind::CheatedDeathReturn
    } else if mode == EncounterMode::VendettaHunt {
        TauntKind::VendettaConfront
    } else {
        TauntKind::AmbushIntro
    };
    let taunt = build_taunt(&nem, taunt_kind, player_name);

    match mode {
        EncounterMode::Ambush => {
            speak_nemesis(g, &boss_ped, &nem, &taunt, &st.cfg);
            let headline = if is_cheated_death_return {
                "CHEATED DEATH — NEMESIS RETURNS!"
            } else {
                "NEMESIS AMBUSH!"
            };
            let sub = format!(
                "{} (Rank {} {}) — {}",
                nem.full_name(),
                nem.rank,
                nem.tier().label(),
                nem.faction.name()
            );
            if st.cfg.big_banners {
                let _ = g.big_message(headline, &sub, 4.5);
            }
            let _ = g.notify(&format!("{headline} {sub} | Weakness: {}", nem.weaknesses_summary()));
        }
        EncounterMode::VendettaHunt => {
            let _ = g.set_waypoint(center);
            let sub = format!(
                "Hunt {} (Rank {}) — Bounty ${}",
                nem.full_name(),
                nem.rank,
                nem.bounty(st.cfg.bounty_multiplier_pct)
            );
            if st.cfg.big_banners {
                let _ = g.big_message("VENDETTA HUNT", &sub, 4.0);
            }
            let _ = g.notify(&format!("Vendetta marked on map: {sub}"));
        }
    }

    viper::log!(
        "nemesis: spawned {:?} id={} {} (rank={}, guards={}, veh={}, return={})",
        mode,
        nemesis_id,
        nem.full_name(),
        nem.rank,
        guard_handles.len(),
        vehicle_handle.is_some(),
        is_cheated_death_return
    );

    st.last_ambush_ms = now_ms;
    st.active = Some(ActiveEncounter {
        nemesis_id,
        mode,
        ped_handle,
        ped_blip: boss_blip,
        guard_blips,
        started_ms: now_ms,
        last_taunt_ms: now_ms,
        engaged: mode == EncounterMode::Ambush,
        fire_panicked: false,
        coward_fleeing: false,
    });

    Ok(())
}

/// Attempts to spawn a Nemesis encounter; if the ped model needs a moment to stream in,
/// queues an automatic background retry instead of surfacing a transient error.
fn request_nemesis_encounter(
    g: &Game<'_>,
    st: &mut ModState,
    nemesis_id: u32,
    mode: EncounterMode,
    is_cheated_death_return: bool,
) -> Result<()> {
    match spawn_nemesis_encounter(g, st, nemesis_id, mode, is_cheated_death_return) {
        Ok(()) => {
            st.pending_spawn = None;
            Ok(())
        }
        Err(viper::Error::ModelStreaming) => {
            st.pending_spawn = Some(PendingSpawn {
                nemesis_id,
                mode,
                is_cheated_death_return,
                retries_left: 8,
            });
            let _ = g.notify("Nemesis approaching — streaming rival crew...");
            Ok(())
        }
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// Main Tick Loop: Active Encounters, Weakness Triggers, Emergent Promotion, Dynamic Ambushes
// ---------------------------------------------------------------------------

fn tick_nemesis(g: &Game<'_>, state: &Rc<RefCell<ModState>>) {
    let now_ms = g.now_ms();
    let Ok(me) = g.player() else { return };
    let me_pos = match me.position() {
        Ok(p) => p,
        Err(_) => return,
    };
    let player_alive = me.is_alive();
    let player_model = me.model().map(|m| m.hash()).unwrap_or(0);
    let player_name = player_name_from_model(player_model);
    let region = region_name_from_xy(me_pos.x, me_pos.y);

    let mut st = state.borrow_mut();

    // 0. Finish any pending model-streaming Nemesis spawn queued from the menu or dynamic ambush.
    if let Some(mut pend) = st.pending_spawn.take() {
        match spawn_nemesis_encounter(
            g,
            &mut st,
            pend.nemesis_id,
            pend.mode,
            pend.is_cheated_death_return,
        ) {
            Ok(()) => {
                st.was_player_alive = player_alive;
                return;
            }
            Err(viper::Error::ModelStreaming) if pend.retries_left > 0 => {
                pend.retries_left -= 1;
                st.pending_spawn = Some(pend);
                st.was_player_alive = player_alive;
                return;
            }
            Err(e) => {
                viper::log!("nemesis: pending spawn ended ({e:?})");
            }
        }
    }

    // 1. Track active encounter if one is running.
    if let Some(mut enc) = st.active.take() {
        let nem_snapshot = st.hierarchy.get(enc.nemesis_id).cloned();

        // Check if player was downed during this encounter -> Nemesis gets PROMOTED!
        if st.was_player_alive && !player_alive {
            if let Some(ref nem) = nem_snapshot {
                if let Some(ped) = g.ped_from_handle(enc.ped_handle) {
                    if ped.is_alive() {
                        let taunt = build_taunt(nem, TauntKind::PlayerDowned, player_name);
                        speak_nemesis(g, &ped, nem, &taunt, &st.cfg);
                    }
                }
            }
            if let Some(new_name) = st.hierarchy.record_player_downed_by(enc.nemesis_id, region) {
                save_hierarchy(g, &st.hierarchy);
                if let Some(updated) = st.hierarchy.get(enc.nemesis_id) {
                    let sub = format!(
                        "{new_name} promoted to Rank {} ({})!",
                        updated.rank,
                        updated.tier().label()
                    );
                    if st.cfg.big_banners {
                        let _ = g.big_message("NEMESIS PROMOTED", &sub, 4.5);
                    }
                    let _ = g.notify(&sub);
                    viper::log!("nemesis: player downed -> {sub}");
                }
            }
            cleanup_encounter(g, enc);
            st.last_ambush_ms = now_ms;
            st.was_player_alive = player_alive;
            return;
        }

        // Inspect active Nemesis ped state.
        let boss_ped_opt = g.ped_from_handle(enc.ped_handle);
        let boss_dead = match &boss_ped_opt {
            None => true,
            Some(p) => !p.is_alive() || p.death_state().is_ok_and(|ds| ds.is_dead()),
        };

        if boss_dead {
            let cfg_snap = st.cfg.clone();
            if let Some(out) = st
                .hierarchy
                .record_nemesis_killed(enc.nemesis_id, region, now_ms, &cfg_snap)
            {
                save_hierarchy(g, &st.hierarchy);
                if let Some(me_ped) = me.entity().as_ped() {
                    let _ = me_ped.give_cash(out.bounty);
                }
                let sub = format!("{} — +${} Bounty", out.nemesis_name, out.bounty);
                if st.cfg.big_banners {
                    let _ = g.big_message("NEMESIS DEFEATED", &sub, 4.5);
                }
                let _ = g.notify(&format!("Nemesis Defeated! {sub}"));
                viper::log!(
                    "nemesis: defeated {} bounty=${} cheat_death_scheduled={}",
                    out.nemesis_name,
                    out.bounty,
                    out.cheated_death_scheduled
                );
            }
            cleanup_encounter(g, enc);
            st.last_ambush_ms = now_ms;
            st.was_player_alive = player_alive;
            return;
        }

        if let (Some(boss_ped), Some(nem)) = (boss_ped_opt, nem_snapshot) {
            if let Ok(bpos) = boss_ped.entity().position() {
                let dist = dist_xy(me_pos, bpos);

                // First confrontation for a Vendetta Hunt when player arrives in range!
                if !enc.engaged && dist <= HUNT_ENGAGE_DISTANCE {
                    enc.engaged = true;
                    enc.last_taunt_ms = now_ms;
                    let taunt = build_taunt(&nem, TauntKind::VendettaConfront, player_name);
                    speak_nemesis(g, &boss_ped, &nem, &taunt, &st.cfg);
                    let _ = boss_ped.fight_nearby(me_pos, 140.0);
                }

                // Check Nemesis escape after combat started.
                if enc.engaged && dist > ESCAPE_DISTANCE && now_ms.saturating_sub(enc.started_ms) > 15_000 {
                    if let Some(name) = st.hierarchy.record_nemesis_escaped(enc.nemesis_id, region) {
                        save_hierarchy(g, &st.hierarchy);
                        let _ = g.notify(&format!("{name} escaped! They gained power and will hunt you again."));
                        viper::log!("nemesis: {name} escaped in {region}");
                    }
                    cleanup_encounter(g, enc);
                    st.last_ambush_ms = now_ms;
                    st.was_player_alive = player_alive;
                    return;
                }

                // Live Weakness #1: Fear of Fire -> panic & flee!
                if !enc.fire_panicked && nem.has_weakness(Weakness::FearOfFire) {
                    let on_fire = boss_ped.is_on_fire().unwrap_or(false);
                    let near_fire = g.fire_count_in_range(bpos, FEAR_FIRE_RADIUS).unwrap_or(0) > 0;
                    if on_fire || near_fire {
                        enc.fire_panicked = true;
                        enc.last_taunt_ms = now_ms;
                        let taunt = build_taunt(&nem, TauntKind::FearOfFirePanic, player_name);
                        speak_nemesis(g, &boss_ped, &nem, &taunt, &st.cfg);
                        let _ = boss_ped.flee_from(&me.entity());
                        let _ = g.notify(&format!("{} panicked from Fire!", nem.full_name()));
                    }
                }

                // Live Weakness #2: Cowardly When Hurt -> retreat below 35% HP!
                if !enc.coward_fleeing && nem.has_weakness(Weakness::CowardlyWhenHurt) {
                    if let (Ok(hp), Ok(max_hp)) = (boss_ped.health(), boss_ped.max_health()) {
                        if max_hp > 0 && hp > 0 && hp * 100 < max_hp * 35 {
                            enc.coward_fleeing = true;
                            enc.last_taunt_ms = now_ms;
                            let taunt = build_taunt(&nem, TauntKind::CowardRetreat, player_name);
                            speak_nemesis(g, &boss_ped, &nem, &taunt, &st.cfg);
                            let _ = boss_ped.flee_from(&me.entity());
                            let _ = g.notify(&format!("{} is fleeing! Stop them before they escape!", nem.full_name()));
                        }
                    }
                }

                // Periodic mid-fight speech bubble taunt.
                if enc.engaged
                    && !enc.fire_panicked
                    && !enc.coward_fleeing
                    && dist <= 65.0
                    && now_ms.saturating_sub(enc.last_taunt_ms) >= TAUNT_COOLDOWN_MS
                {
                    enc.last_taunt_ms = now_ms;
                    let taunt = build_taunt(&nem, TauntKind::CombatMidfight, player_name);
                    speak_nemesis(g, &boss_ped, &nem, &taunt, &st.cfg);
                }
            }
        }

        st.active = Some(enc);
        st.was_player_alive = player_alive;
        return;
    }

    // 2. Outside active Nemesis encounters: track nearby hostile human NPCs for emergent killer promotion.
    if st.cfg.enabled && st.cfg.emergent_promotions {
        if player_alive {
            if let Ok(me_handle) = me.entity().handle() {
                let me_addr = me.entity().address();
                if let Ok(peds) = g.nearby_peds(55.0) {
                    for p in peds {
                        let ent = p.entity();
                        if ent.address() == me_addr || !p.is_alive() {
                            continue;
                        }
                        let mh = p.model().map(|m| m.hash()).unwrap_or(0);
                        if mh == 0
                            || mh == JASON_MODEL_HASH
                            || mh == LUCIA_MODEL_HASH
                            || LEO_MODEL_HASHES.contains(&mh)
                        {
                            continue;
                        }
                        if let Ok(oh) = ent.handle() {
                            if get_relationship_between_peds(g, oh, me_handle) == Some(RELATIONSHIP_HATE)
                                || p.is_armed().unwrap_or(false)
                                    && p.last_fired_ms().is_ok_and(|t| t > 0 && now_ms.saturating_sub(u64::from(t)) < 8_000)
                            {
                                st.last_hostile_npc_model = Some(mh);
                                st.last_hostile_seen_ms = now_ms;
                                break;
                            }
                        }
                    }
                }
            }
        } else if st.was_player_alive {
            // Player just died outside an active Nemesis encounter -> promote killer if seen within 15s!
            if let Some(killer_model) = st.last_hostile_npc_model {
                if now_ms.saturating_sub(st.last_hostile_seen_ms) <= 15_000 {
                    let cfg_snap = st.cfg.clone();
                    let new_id = st
                        .hierarchy
                        .promote_emergent_killer(killer_model, region, true, &cfg_snap);
                    save_hierarchy(g, &st.hierarchy);
                    if let Some(nem) = st.hierarchy.get(new_id) {
                        let sub = format!(
                            "{} joined {} (Rank {})!",
                            nem.full_name(),
                            nem.faction.name(),
                            nem.rank
                        );
                        if st.cfg.big_banners {
                            let _ = g.big_message("A NEMESIS RISES", &sub, 4.5);
                        }
                        let _ = g.notify(&format!("New Nemesis Promoted! {sub}"));
                        viper::log!("nemesis: emergent killer promoted id={new_id} {sub}");
                    }
                    st.last_hostile_npc_model = None;
                }
            }
        }
    }

    st.was_player_alive = player_alive;

    // 3. Dynamic free-roam ambushes (strictly suppressed in cutscenes, story missions, and interiors).
    let in_cutscene = g.cutscene_active();
    let in_mission = get_mission_flag(g);
    let in_interior = me
        .entity()
        .interior()
        .ok()
        .flatten()
        .is_some_and(|id| id != 0);
    let elapsed = now_ms.saturating_sub(st.last_ambush_ms);

    if can_trigger_dynamic_ambush(
        st.cfg.enabled,
        player_alive,
        in_cutscene,
        in_mission,
        in_interior,
        st.active.is_some(),
        elapsed,
        st.cfg.ambush_interval_secs,
    ) {
        st.hierarchy.reseed(now_ms);
        if let Some((nem_id, is_return)) = st.hierarchy.select_next_ambush(now_ms) {
            if let Err(e) = request_nemesis_encounter(g, &mut st, nem_id, EncounterMode::Ambush, is_return) {
                viper::log!("nemesis: ambush spawn deferred ({e:?})");
                st.last_ambush_ms = now_ms.saturating_sub(u64::from(st.cfg.ambush_interval_secs) * 1000 - 30_000);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// In-Game Nemesis Hierarchy Menu (default Alt+N, rebindable)
// ---------------------------------------------------------------------------

struct NemesisMenu {
    state: Rc<RefCell<ModState>>,
}

impl NemesisMenu {
    fn new(state: Rc<RefCell<ModState>>) -> Self {
        Self { state }
    }

    fn main_rows(&self, now_ms: u64) -> Vec<Row> {
        let mut st = self.state.borrow_mut();
        let ids = st.hierarchy.sorted_ids_for_menu();
        st.menu_rival_ids = ids.clone();

        let mut rows = Vec::with_capacity(ids.len() + 3);

        // Row 0: Trigger Ambush Now / Active Status
        if let Some(ref enc) = st.active {
            let name = st
                .hierarchy
                .get(enc.nemesis_id)
                .map_or_else(|| String::from("Nemesis"), Nemesis::full_name);
            let tag = match enc.mode {
                EncounterMode::Ambush => "Ambush Active",
                EncounterMode::VendettaHunt => "Vendetta Hunt",
            };
            rows.push(
                Row::action(format!("Dismiss Active: {name}"))
                    .detail(tag)
                    .description("Clears the current active encounter and removes map blips."),
            );
        } else {
            let rem_s = {
                let wait_ms = u64::from(st.cfg.ambush_interval_secs) * 1000;
                wait_ms.saturating_sub(now_ms.saturating_sub(st.last_ambush_ms)) / 1000
            };
            rows.push(
                Row::action("Trigger Ambush Now")
                    .detail(format!("Next auto: {rem_s}s"))
                    .description("Immediately spawns an active Nemesis ambush near you (disabled in cutscenes/missions)."),
            );
        }

        // Row 1: Settings & Hierarchy submenu
        rows.push(
            Row::submenu("Settings & Hierarchy")
                .detail(format!("{} active", st.hierarchy.active_count()))
                .description("Adjust ambush interval, Cheat-Death chance, bounty multiplier, or reset hierarchy."),
        );

        // Rows 2..: Every Nemesis rival in the persistent hierarchy
        for id in ids {
            if let Some(r) = st.hierarchy.get(id) {
                let label = format!("R{} {}", r.rank, r.full_name());
                let detail = format!("{} | {}", r.faction.short_name(), r.status.label());
                let desc = format!(
                    "{} ({}) | Strengths: {} | Weaknesses: {} | Kills on you: {} | Scars: {}",
                    r.tier().label(),
                    r.faction.name(),
                    r.strengths_summary(),
                    r.weaknesses_summary(),
                    r.kills_on_player,
                    r.cheated_death_count
                );
                rows.push(Row::submenu(label).detail(detail).description(desc));
            }
        }

        rows
    }

    fn dossier_rows(&self, id: u32) -> Vec<Row> {
        let st = self.state.borrow();
        let Some(r) = st.hierarchy.get(id) else {
            return vec![Row::action("Rival not found")];
        };
        let bounty = r.bounty(st.cfg.bounty_multiplier_pct);
        vec![
            Row::action("Mark & Hunt (Vendetta Mission)")
                .detail(format!("${bounty} Bounty"))
                .description("Spawns this rival and their crew nearby with a red map blip and GPS waypoint."),
            Row::action("Summon Ambush Now")
                .detail(r.status.label())
                .description("Triggers an immediate ambush right near your current position."),
            Row::action("Rank & Faction")
                .detail(format!("Rank {} {} — {}", r.rank, r.tier().label(), r.faction.name()))
                .description(format!("Last seen in {}.", r.last_region)),
            Row::action("Strengths")
                .detail(r.strengths_summary())
                .description("Active combat modifiers applied when this rival spawns."),
            Row::action("Weaknesses")
                .detail(r.weaknesses_summary())
                .description("Exploit these in combat (e.g. fire panic, explosives, melee, or breaking morale)."),
            Row::action("Encounter History")
                .detail(format!(
                    "{} kills | {} esc | {} scars",
                    r.kills_on_player, r.escapes, r.cheated_death_count
                ))
                .description(format!("Total encounters: {} | Guard crew: {}", r.encounters, r.bodyguard_count())),
        ]
    }

    fn settings_rows(&self) -> Vec<Row> {
        let st = self.state.borrow();
        let c = &st.cfg;
        vec![
            Row::toggle("Mod Enabled", c.enabled)
                .description("Master toggle for dynamic ambushes and emergent killer promotions."),
            Row::action("Ambush Interval")
                .detail(format!("{}s", c.ambush_interval_secs))
                .description("Select to cycle time between dynamic free-roam ambushes (60s - 900s)."),
            Row::action("Cheat-Death Chance")
                .detail(format!("{}%", c.cheat_death_chance_pct))
                .description("Select to cycle probability that a defeated rival returns later Scarred."),
            Row::action("Max Active Nemeses")
                .detail(format!("{}", c.max_active_nemeses))
                .description("Select to cycle roster size (4 - 12 rivals)."),
            Row::action("Bounty Multiplier")
                .detail(format!("{}%", c.bounty_multiplier_pct))
                .description("Select to cycle cash bounty payout multiplier (50% - 400%)."),
            Row::toggle("Speech Bubbles", c.speech_bubbles)
                .description("Show world-space memory-aware dialogue above Nemesis rivals."),
            Row::toggle("Dramatic Banners", c.big_banners)
                .description("Show big on-screen banners for ambushes, promotions, and defeats."),
            Row::toggle("Emergent Promotions", c.emergent_promotions)
                .description("Promote ordinary hostile NPCs who down you into named Nemesis Captains."),
            Row::action("Reset Nemesis Hierarchy")
                .detail("Fresh Roster")
                .description("Wipes all saved rivals and generates a brand-new Leonida hierarchy."),
        ]
    }
}

impl MenuHandler for NemesisMenu {
    fn open(&mut self, g: &Game<'_>) -> Result<Page> {
        Ok(Page::new(PAGE_MAIN, "Leonida Nemesis", self.main_rows(g.now_ms())))
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        match event {
            Event::Selected { page: PAGE_MAIN, row: 0 } => {
                let mut st = self.state.borrow_mut();
                if let Some(old) = st.active.take() {
                    cleanup_encounter(g, old);
                    let _ = g.notify("Active Nemesis encounter dismissed.");
                } else {
                    st.hierarchy.reseed(g.now_ms());
                    if let Some((id, is_return)) = st.hierarchy.select_next_ambush(g.now_ms()) {
                        if let Err(e) = request_nemesis_encounter(g, &mut st, id, EncounterMode::Ambush, is_return) {
                            let _ = g.notify(&format!("Could not start ambush: {e:?}"));
                        } else {
                            menu.close();
                            return Ok(());
                        }
                    } else {
                        let _ = g.notify("No active Nemeses left — reset hierarchy in Settings!");
                    }
                }
                drop(st);
                if let Some(p) = menu.page_mut() {
                    p.set_rows(self.main_rows(g.now_ms()));
                }
            }
            Event::Selected { page: PAGE_MAIN, row: 1 } => {
                menu.push(Page::new(PAGE_SETTINGS, "Nemesis Settings", self.settings_rows()));
            }
            Event::Selected { page: PAGE_MAIN, row } if row >= 2 => {
                let target = {
                    let mut st = self.state.borrow_mut();
                    let id = st.menu_rival_ids.get(row - 2).copied();
                    st.selected_dossier_id = id;
                    id.and_then(|i| st.hierarchy.get(i).map(|r| (i, r.full_name())))
                };
                if let Some((id, title)) = target {
                    menu.push(Page::new(PAGE_DOSSIER, title, self.dossier_rows(id)));
                }
            }
            Event::Selected { page: PAGE_DOSSIER, row } => {
                let id_opt = self.state.borrow().selected_dossier_id;
                if let Some(id) = id_opt {
                    match row {
                        0 | 1 => {
                            let mode = if row == 0 {
                                EncounterMode::VendettaHunt
                            } else {
                                EncounterMode::Ambush
                            };
                            let res = {
                                let mut st = self.state.borrow_mut();
                                request_nemesis_encounter(g, &mut st, id, mode, false)
                            };
                            match res {
                                Ok(()) => menu.close(),
                                Err(e) => {
                                    let _ = g.notify(&format!("Could not spawn Nemesis: {e:?}"));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::Toggled { page: PAGE_SETTINGS, row, on } => {
                {
                    let mut st = self.state.borrow_mut();
                    match row {
                        0 => st.cfg.enabled = on,
                        5 => st.cfg.speech_bubbles = on,
                        6 => st.cfg.big_banners = on,
                        7 => st.cfg.emergent_promotions = on,
                        _ => {}
                    }
                    save_config(g, &st.cfg);
                }
                if let Some(p) = menu.page_mut() {
                    p.set_rows(self.settings_rows());
                }
            }
            Event::Selected { page: PAGE_SETTINGS, row } => {
                {
                    let mut st = self.state.borrow_mut();
                    match row {
                        1 => {
                            st.cfg.ambush_interval_secs = match st.cfg.ambush_interval_secs {
                                0..=119 => 120,
                                120..=179 => 180,
                                180..=239 => 240,
                                240..=359 => 360,
                                360..=599 => 600,
                                600..=899 => 900,
                                _ => 60,
                            };
                            save_config(g, &st.cfg);
                        }
                        2 => {
                            st.cfg.cheat_death_chance_pct = (st.cfg.cheat_death_chance_pct + 20) % 120;
                            save_config(g, &st.cfg);
                        }
                        3 => {
                            st.cfg.max_active_nemeses = if st.cfg.max_active_nemeses >= 12 {
                                4
                            } else {
                                st.cfg.max_active_nemeses + 2
                            };
                            save_config(g, &st.cfg);
                        }
                        4 => {
                            st.cfg.bounty_multiplier_pct = match st.cfg.bounty_multiplier_pct {
                                0..=99 => 100,
                                100..=149 => 150,
                                150..=199 => 200,
                                200..=299 => 300,
                                300..=399 => 400,
                                _ => 50,
                            };
                            save_config(g, &st.cfg);
                        }
                        8 => {
                            if let Some(old) = st.active.take() {
                                cleanup_encounter(g, old);
                            }
                            let max_n = st.cfg.max_active_nemeses;
                            st.hierarchy = NemesisHierarchy::new(g.now_ms() ^ 0xBEEF_CAFE_7777);
                            st.hierarchy.seed_initial_roster(max_n);
                            save_hierarchy(g, &st.hierarchy);
                            let _ = g.notify(&format!("Leonida Nemesis hierarchy reset ({max_n} new rivals)!"));
                        }
                        _ => {}
                    }
                }
                if let Some(p) = menu.page_mut() {
                    p.set_rows(self.settings_rows());
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn tick(&mut self, g: &Game<'_>, menu: &mut Menu) {
        if let Some(p) = menu.page_mut() {
            if p.id == PAGE_MAIN {
                p.set_rows(self.main_rows(g.now_ms()));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Mod Registration
// ---------------------------------------------------------------------------

fn register(m: &mut Mod) {
    m.author("VIper Community, bobinson");
    m.description(
        "Leonida Nemesis: persistent Shadow-of-Mordor-style Nemesis System with named faction \
         Captains, Strengths/Weaknesses, emergent killer promotions, dynamic ambushes, speech \
         bubbles, Cheat-Death comebacks, and Vendetta Hunts (Alt+N, rebindable).",
    );

    let state = Rc::new(RefCell::new(ModState::default()));

    // Default Alt+N (free in hotkeys.md, rebindable in Key Bindings & Launcher UI).
    m.menu(Chord::new(Key::N).alt(), NemesisMenu::new(Rc::clone(&state)));

    let start_state = Rc::clone(&state);
    m.on_start(move |g| {
        speech::define_style(
            g,
            "nemesis",
            Style::new(0xFFFF_4455).name("Nemesis"),
        );

        {
            let mut st = start_state.borrow_mut();
            load_state(g, &mut st);
            index_crew_vehicles(g, &mut st);
            st.last_ambush_ms = g.now_ms();
            viper::log!(
                "leonida-nemesis v{} loaded (enabled={}, rivals={}, active={}, crew_vehicles={})",
                env!("CARGO_PKG_VERSION"),
                st.cfg.enabled,
                st.hierarchy.rivals.len(),
                st.hierarchy.active_count(),
                st.crew_vehicles.len()
            );
        }

        let tick_state = Rc::clone(&start_state);
        g.every(TICK_MS, move |g| {
            tick_nemesis(g, &tick_state);
            Ok(viper::Flow::Continue)
        });

        Ok(())
    });

    let unload_state = Rc::clone(&state);
    m.on_unload(move |g| {
        let mut st = unload_state.borrow_mut();
        if let Some(enc) = st.active.take() {
            cleanup_encounter(g, enc);
        }
        save_hierarchy(g, &st.hierarchy);
        let _ = speech::clear_mine(g);
        viper::log!("leonida-nemesis unloaded cleanly; hierarchy saved.");
        Ok(())
    });
}

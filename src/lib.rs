//! Underground Fight Club: the story's fight-club warehouse, open in free roam.
//!
//! The club is the abandoned warehouse in La Perle by Felisa Field (map blip "Fight Club"). Open
//! the mod's menu (its key is assigned in the launcher's Key Bindings tab), go to the club, pick an
//! opponent and a bet, and fight: a real bare-knuckle melee fight against an AI fighter (the
//! game's own combat task with empty hands) inside a ring of spectators.
//!
//! * Win: the opponent is knocked out: down to a third of their health, where the game itself
//!   knocks them down (or downed, dying, dead). You get the tier's purse plus your bet back times
//!   the odds, and the opponent stays down knocked out.
//! * Lose: your health drops below a fifth (or you go down). The bet is gone; you are patched up.
//! * Forfeit: drawing a weapon, leaving the ring, or the menu's Forfeit row.
//!
//! The wallet holds at most $20,000, so a fight only starts when the winnings fit in it. Bets are
//! taken from the wallet when the fight starts. No police while you are at the club.
//!
//! Test hook: a store key `fight_club.autotest = <tier 0-3>` starts that fight by itself
//! once the player is in the world (and teleports to the club first); it is removed when used.

#![no_std]
// `viper_bundle` is set only when a test bundle compiles this file in.
#![allow(unexpected_cfgs)]

extern crate alloc;

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::menu::{Event, Menu, MenuHandler, Page, Row};
use viper::{
    BlipType, DamageType, DeathState, Error, Flow, Game, Gait, Item, Mod, Model, Ped, Result, ScriptHandle, Vec3,
};
use viper_rt::math::{forward, heading_of};

// Linked on its own, this crate is a mod; inside a test bundle (which sets `viper_bundle`) the
// bundle registers it.
#[cfg(not(viper_bundle))]
viper::register!(register);

const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---------------------------------------------------------------------------------------------
// The venue
// ---------------------------------------------------------------------------------------------

/// The middle of the fight floor: the La Perle warehouse by Felisa Field (interior proxy at
/// -1171.1, 1235.4; floor height measured in game).
const RING: Vec3 = Vec3::new(-1171.7, 1235.3, 5.3);
/// Where "Go to the club" puts the player: the edge of the floor, facing the middle.
const ENTRY: Vec3 = Vec3::new(-1171.7, 1229.8, 5.3);
/// Within this distance of the ring the player is "at the club" (menu rows, no police).
const CLUB_RADIUS: f32 = 30.0;
/// Leaving this circle around the ring during a fight forfeits it.
const RING_LEAVE: f32 = 14.0;
/// Spectators stand on this circle around the ring.
const CROWD_RADIUS: f32 = 6.5;
const CROWD_SIZE: usize = 8;
/// Where the opponent starts, from the ring middle.
const OPPONENT_OFFSET: f32 = 2.5;

/// The wallet cap measured in game (`CURRENCY_CASH`).
const WALLET_CAP: u32 = 20_000;

const TICK_MS: u64 = 100;
/// Countdown before the opponent attacks.
const COUNTDOWN_MS: u64 = 3_000;
/// The opponent's fight task is given again this often (the combat task can end on its own).
const RETASK_MS: u64 = 4_000;
/// After the result: how long the loser stays in the ring before everyone goes home.
const AFTERMATH_MS: u64 = 8_000;
/// Give up spawning after this long (models that never stream).
const SPAWN_TIMEOUT_MS: u64 = 15_000;

/// Fighter models: gang members (named in the game's ped list).
const FIGHTER_MODELS: &[u64] = &[
    0xC678_1EFA_67D2_DAE7, // g_m_m_kingfishers_00
    0x724A_BB11_BF7F_968F, // g_m_m_cashcity_00
    0xB71C_A950_F8EA_DFE5, // g_m_m_polillanegra_00
    0x99AA_B817_C549_B47E, // g_m_m_polillanegra_01
    0x3A97_8560_BD62_CDE3, // g_m_m_guardia_00
    0xDB2B_16EA_614D_F668, // g_m_m_fap_00
];

/// Spectator models: young city locals and nightlife crowd.
const CROWD_MODELS: &[u64] = &[
    0xF404_154F_7CFD_ECAE, // a_m_y_aa_nightlife_casual_mixed_mid_00
    0x462C_A400_8CE9_CB29, // a_f_y_aa_nightlife_casual_mixed_mid_00
    0x2A18_3FEB_65E8_4A8C, // a_m_y_aa_hiphop_casual_mixed_mid_00
    0x09BA_59DF_13C7_2376, // a_f_y_aa_hiphop_casual_mixed_mid_00
    0x13BB_5F76_1689_9F6D, // a_m_y_aa_genpop_casual_mixed_mid_00
    0xB46A_7A51_2AEC_747B, // a_m_y_aa_basketball_casual_mixed_mid_00
    0x9A3A_5AAA_EE35_D3E4, // a_f_y_aa_genpop_casual_mixed_mid_00
    0x4335_FD49_DDA5_620F, // a_m_y_aa_motocross_mixed_mixed_low_00
];

const FIGHTER_NAMES: &[&str] = &[
    "Dice", "Tank", "Hector", "Big Lou", "Razor", "Moose", "Junior", "Smokey", "Brick", "Cuervo",
    "Diesel", "Nacho", "Truck", "Pitbull",
];

// ---------------------------------------------------------------------------------------------
// Tiers and bets
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Tier {
    name: &'static str,
    /// The opponent's health (and max health).
    health: i32,
    /// Melee damage the opponent takes, times this (lower = tougher).
    takes: f32,
    /// Melee damage the player takes, times this (higher = harder hitter).
    hits: f32,
    /// Paid on a win, bet or not.
    purse: u32,
    /// A winning bet comes back times this (stake included).
    odds_x10: u32,
}

const TIERS: [Tier; 4] = [
    Tier { name: "Rookie", health: 150, takes: 1.2, hits: 0.6, purse: 150, odds_x10: 15 },
    Tier { name: "Brawler", health: 220, takes: 1.0, hits: 0.9, purse: 400, odds_x10: 20 },
    Tier { name: "Bruiser", health: 300, takes: 0.85, hits: 1.2, purse: 900, odds_x10: 25 },
    Tier { name: "Champion", health: 400, takes: 0.7, hits: 1.5, purse: 2_000, odds_x10: 35 },
];

const BETS: [u32; 7] = [0, 100, 250, 500, 1_000, 2_500, 5_000];

/// The opponent is knocked out at this share of their max health. The game itself knocks a melee
/// opponent down at a third of their health: their death state turns to its third injury level
/// ([`BEATEN`]), they fall (ragdoll) and then give up and flee, and a further punch or two kills
/// them. Measured in game (Rookie 150 hp: down at 50; Champion 400 hp: injury levels at the same
/// shares). Version 0.1.0 waited for 15%, which a knocked-down opponent never reaches unless the
/// player keeps hitting them on the floor.
const KO_SHARE: f32 = 1.0 / 3.0;
/// The game's injury levels of a ped that is still up (`GET_PED_DEATH_STATE` 1-3; 4 is downed,
/// 5 dying, 6 dead): 1 below ~85% health, 2 below half, 3 below a third.
const BEATEN: u8 = 3;
/// The player loses below this share of their max health.
const PLAYER_LOSE_SHARE: f32 = 0.2;

fn payout(tier: &Tier, bet: u32) -> u32 {
    tier.purse + bet * tier.odds_x10 / 10
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Idle,
    /// Spawning the opponent and the crowd.
    Setup,
    /// Opponent in the ring, counting down.
    Countdown,
    Fighting,
    /// Result shown; cleaning up after a while.
    Aftermath,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    Won,
    Lost,
    Forfeit,
}

struct Fight {
    tier: usize,
    bet: u32,
    started_ms: u64,
    phase_ms: u64,
    opponent: Option<ScriptHandle>,
    opponent_name: &'static str,
    crowd: Vec<(ScriptHandle, Vec3)>,
    crowd_spawned: usize,
    last_task_ms: u64,
    outcome: Option<Outcome>,
    /// Player's max health, read at the start.
    player_max: i32,
    /// Lowest opponent health seen (for the log).
    opp_low: i32,
}

struct State {
    phase: Phase,
    tier: usize,
    bet_idx: usize,
    crowd_on: bool,
    fight: Option<Fight>,
    wins: u32,
    losses: u32,
    streak: u32,
    best_streak: u32,
    earned: i64,
    blip: Option<viper::Blip>,
    /// The max wanted level before we set it to 0 at the club.
    saved_max_wanted: Option<u32>,
    rng: u32,
    autotest: Option<usize>,
    autotest_cash: u32,
    last_status_ms: u64,
    autotest_after_ms: u64,
    last_crowd_ms: u64,
}

impl State {
    fn new() -> Self {
        Self {
            phase: Phase::Idle,
            tier: 0,
            bet_idx: 1,
            crowd_on: true,
            fight: None,
            wins: 0,
            losses: 0,
            streak: 0,
            best_streak: 0,
            earned: 0,
            blip: None,
            saved_max_wanted: None,
            rng: 0x2545_F491,
            autotest: None,
            autotest_cash: 0,
            last_status_ms: 0,
            autotest_after_ms: 0,
            last_crowd_ms: 0,
        }
    }

    fn rand(&mut self, n: usize) -> usize {
        // xorshift32
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as usize) % n.max(1)
    }

    fn load(&mut self, g: &Game<'_>) {
        let s = g.store();
        self.tier = (s.get_i64("fight_club.tier").unwrap_or(0).clamp(0, 3)) as usize;
        self.bet_idx = (s.get_i64("fight_club.bet").unwrap_or(1).clamp(0, BETS.len() as i64 - 1)) as usize;
        self.crowd_on = s.get_bool("fight_club.crowd").unwrap_or(true);
        self.wins = s.get_i64("fight_club.wins").unwrap_or(0).max(0) as u32;
        self.losses = s.get_i64("fight_club.losses").unwrap_or(0).max(0) as u32;
        self.streak = s.get_i64("fight_club.streak").unwrap_or(0).max(0) as u32;
        self.best_streak = s.get_i64("fight_club.best_streak").unwrap_or(0).max(0) as u32;
        self.earned = s.get_i64("fight_club.earned").unwrap_or(0);
        self.autotest = s.get_i64("fight_club.autotest").map(|t| t.clamp(0, 3) as usize);
        self.autotest_cash = s.get_i64("fight_club.autotest_cash").unwrap_or(0).clamp(0, 20_000) as u32;
        if self.autotest.is_some() {
            s.remove("fight_club.autotest");
            s.remove("fight_club.autotest_cash");
        }
        self.rng ^= g.now_ms() as u32 | 1;
    }

    fn save(&self, g: &Game<'_>) {
        let s = g.store();
        let _ = s.set("fight_club.tier", self.tier);
        let _ = s.set("fight_club.bet", self.bet_idx);
        let _ = s.set("fight_club.crowd", self.crowd_on);
        let _ = s.set("fight_club.wins", self.wins);
        let _ = s.set("fight_club.losses", self.losses);
        let _ = s.set("fight_club.streak", self.streak);
        let _ = s.set("fight_club.best_streak", self.best_streak);
        let _ = s.set("fight_club.earned", self.earned);
    }
}

type Shared = Rc<RefCell<State>>;

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn ped_of<'g>(g: &'g Game<'g>, h: ScriptHandle) -> Option<Ped<'g>> {
    g.entity_from_handle(h).ok().and_then(|e| e.as_ped())
}

fn is_down(p: &Ped<'_>) -> bool {
    !p.is_alive()
        || p.death_state().map(|d| d.is_dead() || d == DeathState::Downed).unwrap_or(true)
}

/// Whether the opponent is beaten: gone, downed, dying or dead, at the game's own knockdown
/// injury level, or at or under the knockout line (`ko_hp`).
fn knocked_out(p: &Ped<'_>, hp: i32, ko_hp: f32) -> bool {
    let beaten = match p.death_state() {
        Ok(DeathState::Alive) => false,
        Ok(DeathState::Other(level)) => level >= BEATEN,
        _ => true,
    };
    !p.is_alive() || beaten || hp as f32 <= ko_hp
}

/// Health, death state and whether it still exists, for the log.
fn diag(p: &Ped<'_>) -> String {
    format!("hp {:?} death {:?} exists {}", p.health(), p.death_state(), p.is_alive())
}

fn delete_ped(g: &Game<'_>, h: ScriptHandle) {
    if let Some(p) = ped_of(g, h) {
        let _ = p.clear_tasks();
        let _ = p.entity().delete();
    }
}

fn player_at_club(g: &Game<'_>) -> bool {
    g.player()
        .and_then(|p| p.position())
        .map(|p| p.distance(RING) < CLUB_RADIUS)
        .unwrap_or(false)
}

/// Puts the player (on foot) at the edge of the fight floor, facing the middle.
fn go_to_club(g: &Game<'_>) -> Result<()> {
    let me = g.player()?;
    if let Ok(Some(_)) = me.vehicle() {
        let _ = me.leave_any_vehicle(0, true);
    }
    let _ = g.request_collision_at(ENTRY);
    // Scripted idle tasks (leaning, sitting) would hold the ped where it was.
    let _ = me.clear_tasks();
    me.teleport(ENTRY)?;
    let _ = g.request_collision_at(ENTRY);
    me.set_heading(heading_to(ENTRY, RING))
}

fn heading_to(from: Vec3, to: Vec3) -> f32 {
    heading_of(Vec3::new(to.x - from.x, to.y - from.y, 0.0))
}

fn money(v: i64) -> String {
    let neg = v < 0;
    let mut n = v.unsigned_abs();
    let mut parts: Vec<String> = Vec::new();
    loop {
        if n >= 1000 {
            parts.push(format!("{:03}", n % 1000));
            n /= 1000;
        } else {
            parts.push(format!("{n}"));
            break;
        }
    }
    parts.reverse();
    format!("{}${}", if neg { "-" } else { "" }, parts.join(","))
}

/// Holds the wanted level at 0 while the player is at the club (the warehouse counts as
/// trespassing), and gives the old maximum back when they leave.
fn police_guard(g: &Game<'_>, st: &mut State) {
    let here = player_at_club(g) || st.phase != Phase::Idle;
    match (here, st.saved_max_wanted) {
        (true, None) => {
            st.saved_max_wanted = Some(g.max_wanted_level());
            let _ = g.set_max_wanted_level(0);
            if let Ok(p) = g.player() {
                let _ = p.clear_wanted_level();
            }
        }
        (true, Some(_)) => {
            if let Ok(p) = g.player() {
                if p.wanted_level().unwrap_or(0) > 0 {
                    let _ = p.clear_wanted_level();
                }
            }
        }
        (false, Some(old)) => {
            let _ = g.set_max_wanted_level(old);
            st.saved_max_wanted = None;
        }
        (false, None) => {}
    }
}

// ---------------------------------------------------------------------------------------------
// The fight
// ---------------------------------------------------------------------------------------------

/// Checks and takes the bet; moves to Setup. Errors are shown to the player.
fn start_fight(g: &Game<'_>, st: &mut State) -> core::result::Result<(), String> {
    if st.phase != Phase::Idle {
        return Err("A fight is already on.".into());
    }
    let me = g.player().map_err(|_| String::from("No player."))?;
    if me.vehicle().ok().flatten().is_some() {
        return Err("Get out of the car first.".into());
    }
    if !player_at_club(g) {
        return Err("You need to be at the Fight Club (use Go to the club).".into());
    }
    let tier = TIERS[st.tier];
    let bet = BETS[st.bet_idx];
    let cash = me.cash().unwrap_or(0);
    if bet > cash {
        return Err(format!("You only have {} on you; lower the bet.", money(cash as i64)));
    }
    let win = payout(&tier, bet);
    // After the bet is taken the wallet holds cash - bet; the winnings must fit under the cap.
    if cash - bet + win > WALLET_CAP {
        return Err(format!(
            "Your wallet can't hold the {} prize (max {}). Spend some cash or lower the bet.",
            money(win as i64),
            money(WALLET_CAP as i64)
        ));
    }
    if bet > 0 {
        let had = me.remove_item(Item::CURRENCY_CASH, bet).map_err(|e| format!("Couldn't take the bet: {e:?}"))?;
        viper::log!("fight-club: bet {bet} taken (wallet had {had})");
    }
    let _ = me.holster_weapon();
    let _ = me.heal();
    let player_max = me.max_health().unwrap_or(200).max(1);
    let _ = me.set_damage_multiplier(DamageType::MELEE, tier.hits);
    let now = g.now_ms();
    let name = FIGHTER_NAMES[st.rand(FIGHTER_NAMES.len())];
    st.fight = Some(Fight {
        tier: st.tier,
        bet,
        started_ms: now,
        phase_ms: now,
        opponent: None,
        opponent_name: name,
        crowd: Vec::new(),
        crowd_spawned: 0,
        last_task_ms: 0,
        outcome: None,
        player_max,
        opp_low: tier.health,
    });
    st.phase = Phase::Setup;
    viper::log!(
        "fight-club: fight {} vs {} bet={} purse={} odds={}x/10 cash_before={}",
        tier.name,
        name,
        bet,
        tier.purse,
        tier.odds_x10,
        cash
    );
    let _ = g.help_text(
        &format!("{} vs {}. Bet {}. Fists only!", tier.name, name, money(bet as i64)),
        4000,
    );
    Ok(())
}

fn spawn_opponent(g: &Game<'_>, st: &mut State) -> Result<bool> {
    let tier_i = st.fight.as_ref().map(|f| f.tier).unwrap_or(0);
    let tier = TIERS[tier_i];
    let me = g.player()?;
    let me_pos = me.position()?;
    // Opponent on the far side of the ring from the player.
    let away = {
        let d = Vec3::new(RING.x - me_pos.x, RING.y - me_pos.y, 0.0);
        let l = d.length();
        if l > 0.5 { Vec3::new(d.x / l, d.y / l, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) }
    };
    let at = Vec3::new(RING.x + away.x * OPPONENT_OFFSET, RING.y + away.y * OPPONENT_OFFSET, RING.z);
    let model = Model::from_hash(FIGHTER_MODELS[st.rand(FIGHTER_MODELS.len())]);
    let ped = match g.spawn_ped(model, at, heading_to(at, me_pos)) {
        Ok(p) => p,
        Err(Error::ModelStreaming) => return Ok(false),
        Err(e) => return Err(e),
    };
    let _ = ped.remove_all_weapons();
    let _ = ped.set_max_health(tier.health);
    let _ = ped.set_health(tier.health);
    let _ = ped.set_damage_multiplier(DamageType::MELEE, tier.takes);
    // Only fists hurt them in the ring; guns would end the fight anyway.
    let _ = ped.face(&me.entity(), None);
    let h = ped.handle()?;
    if let Some(f) = st.fight.as_mut() {
        f.opponent = Some(h);
        f.opp_low = tier.health;
    }
    viper::log!(
        "fight-club: opponent spawned {:#x} model {:#018x} hp {:?}",
        ped.address(),
        model.hash(),
        ped.health()
    );
    Ok(true)
}

fn spawn_crowd_step(g: &Game<'_>, st: &mut State) {
    let Some(i) = st.fight.as_ref().map(|f| f.crowd_spawned) else { return };
    if !st.crowd_on || i >= CROWD_SIZE {
        return;
    }
    let ang = (i as f32) * (core::f32::consts::TAU / CROWD_SIZE as f32);
    let dir = forward(ang);
    let spot = Vec3::new(RING.x + dir.x * CROWD_RADIUS, RING.y + dir.y * CROWD_RADIUS, RING.z);
    let model = Model::from_hash(CROWD_MODELS[(i + st.rand(3)) % CROWD_MODELS.len()]);
    match g.spawn_ped(model, spot, heading_to(spot, RING)) {
        Ok(p) => {
            let _ = p.remove_all_weapons();
            let _ = p.stand_still(None);
            if let (Ok(h), Some(f)) = (p.handle(), st.fight.as_mut()) {
                f.crowd.push((h, spot));
                f.crowd_spawned += 1;
            }
        }
        Err(Error::ModelStreaming) => {}
        Err(_) => {
            if let Some(f) = st.fight.as_mut() {
                f.crowd_spawned += 1; // skip this spot
            }
        }
    }
}

/// Keeps spectators on their spots and watching the fight.
fn tend_crowd(g: &Game<'_>, f: &Fight) -> (usize, usize) {
    let target = f.opponent.and_then(|h| ped_of(g, h));
    let (mut here, mut away) = (0, 0);
    for (h, spot) in &f.crowd {
        let Some(p) = ped_of(g, *h) else { continue };
        if is_down(&p) {
            continue;
        }
        let pos = p.position().unwrap_or(*spot);
        if pos.distance(*spot) > 2.0 {
            away += 1;
            let _ = p.go_to(*spot, Gait::Walk);
        } else if let Some(t) = target.as_ref() {
            here += 1;
            let _ = p.face(&t.entity(), Some(3_000));
        } else {
            here += 1;
            let _ = p.set_heading(heading_to(pos, RING));
        }
    }
    (here, away)
}

fn finish(g: &Game<'_>, st: &mut State, outcome: Outcome, why: &str) {
    let now = g.now_ms();
    let Some(f) = st.fight.as_mut() else { return };
    if f.outcome.is_some() {
        return;
    }
    f.outcome = Some(outcome);
    f.phase_ms = now;
    viper::log!(
        "fight-club: finish {:?} ({}) player [{}] opponent [{}]",
        outcome,
        why,
        g.player().map(|p| diag(&p)).unwrap_or_default(),
        f.opponent.and_then(|h| ped_of(g, h)).map(|p| diag(&p)).unwrap_or_else(|| String::from("gone"))
    );
    let tier = TIERS[f.tier];
    let bet = f.bet;
    let name = f.opponent_name;
    let secs = (now.saturating_sub(f.started_ms)) / 1000;
    // Stop the opponent.
    if let Some(p) = f.opponent.and_then(|h| ped_of(g, h)) {
        if outcome == Outcome::Won {
            // Knocked out, not killed: the game's own knockdown plays on, and nothing (a last
            // punch on the floor, the game finishing off a beaten ped) can kill them now.
            for kind in DamageType::all() {
                let _ = p.set_proof(kind, true);
            }
        } else {
            let _ = p.clear_tasks();
            if !is_down(&p) {
                let _ = p.stand_still(Some(AFTERMATH_MS as u32));
            }
        }
    }
    let me = g.player().ok();
    if let Some(me) = me.as_ref() {
        let _ = me.set_damage_multiplier(DamageType::MELEE, 1.0);
    }
    match outcome {
        Outcome::Won => {
            let win = payout(&tier, bet);
            let paid = me.as_ref().map(|m| m.give_cash(win).is_ok()).unwrap_or(false);
            st.wins += 1;
            st.streak += 1;
            st.best_streak = st.best_streak.max(st.streak);
            st.earned += win as i64 - bet as i64;
            let sub = if paid {
                format!("{} is down! You take {} (streak {}).", name, money(win as i64), st.streak)
            } else {
                format!("{} is down! Your wallet was full: the {} prize was lost.", name, money(win as i64))
            };
            let _ = g.big_message("KNOCKOUT", &sub, 5.0);
            viper::log!(
                "fight-club: WON vs {} ({}) in {}s, paid {} ok={} wallet {:?}",
                name,
                tier.name,
                secs,
                win,
                paid,
                me.as_ref().map(|m| m.cash())
            );
        }
        Outcome::Lost | Outcome::Forfeit => {
            st.losses += 1;
            st.streak = 0;
            st.earned -= bet as i64;
            if let Some(me) = me.as_ref() {
                if !is_down(me) {
                    let max = me.max_health().unwrap_or(200);
                    let hp = me.health().unwrap_or(0);
                    if hp < max / 2 {
                        let _ = me.set_health(max / 2);
                    }
                }
            }
            let title = if outcome == Outcome::Lost { "KNOCKED OUT" } else { "FORFEIT" };
            let sub = if bet > 0 {
                format!("{why} You lose your {} bet.", money(bet as i64))
            } else {
                String::from(why)
            };
            let _ = g.big_message(title, &sub, 5.0);
            viper::log!(
                "fight-club: {:?} vs {} ({}) in {}s: {} wallet {:?}",
                outcome,
                name,
                tier.name,
                secs,
                why,
                me.as_ref().map(|m| m.cash())
            );
        }
    }
    st.phase = Phase::Aftermath;
    st.save(g);
}

fn cleanup(g: &Game<'_>, st: &mut State) {
    if let Some(f) = st.fight.take() {
        if let Some(h) = f.opponent {
            delete_ped(g, h);
        }
        for (h, _) in f.crowd {
            delete_ped(g, h);
        }
        if f.outcome.is_none() {
            if let Ok(me) = g.player() {
                let _ = me.set_damage_multiplier(DamageType::MELEE, 1.0);
            }
        }
    }
    st.phase = Phase::Idle;
}

fn tick(g: &Game<'_>, st: &mut State) -> Result<()> {
    police_guard(g, st);
    let now = g.now_ms();

    if st.autotest.is_some() && st.autotest_after_ms == 0 {
        st.autotest_after_ms = now + 60_000;
    }
    if let Some(t) = st.autotest.filter(|_| now >= st.autotest_after_ms) {
        // Test hook: go to the club, then start the fight once there.
        if st.phase == Phase::Idle {
            if !player_at_club(g) {
                let _ = go_to_club(g);
                st.autotest_after_ms = now + 5_000;
                return Ok(());
            }
            if st.autotest_cash > 0 {
                if let Ok(me) = g.player() {
                    let r = me.give_cash(st.autotest_cash);
                    viper::log!("fight-club: autotest cash {} -> {:?}, wallet {:?}", st.autotest_cash, r, me.cash());
                }
                st.autotest_cash = 0;
                return Ok(()); // the cash lands on a later frame
            }
            st.autotest = None;
            st.tier = t;
            match start_fight(g, st) {
                Ok(()) => viper::log!("fight-club: autotest fight started (tier {t})"),
                Err(e) => viper::log!("fight-club: autotest couldn't start: {e}"),
            }
        }
    }

    match st.phase {
        Phase::Idle => {}
        Phase::Setup => {
            let (has_opp, started) = {
                let f = st.fight.as_ref().unwrap();
                (f.opponent.is_some(), f.started_ms)
            };
            if !has_opp {
                match spawn_opponent(g, st) {
                    Ok(true) => {}
                    Ok(false) => {}
                    Err(e) => viper::log!("fight-club: opponent spawn failed: {e:?}"),
                }
            }
            spawn_crowd_step(g, st);
            let f = st.fight.as_ref().unwrap();
            let crowd_done = !st.crowd_on || f.crowd_spawned >= CROWD_SIZE;
            if f.opponent.is_some() && (crowd_done || now - started > 5_000) {
                viper::log!("fight-club: countdown, {} spectators in place", f.crowd.len());
                st.phase = Phase::Countdown;
                st.fight.as_mut().unwrap().phase_ms = now;
                let _ = g.help_text("3... 2... 1...", 3000);
            } else if now - started > SPAWN_TIMEOUT_MS && f.opponent.is_none() {
                // Give the bet back: nobody showed up.
                let bet = f.bet;
                if bet > 0 {
                    if let Ok(me) = g.player() {
                        let _ = me.give_cash(bet);
                    }
                }
                let _ = g.notify("Fight Club: the opponent didn't show up. Your bet was returned.");
                viper::log!("fight-club: opponent never spawned; bet {bet} returned");
                cleanup(g, st);
            }
        }
        Phase::Countdown => {
            spawn_crowd_step(g, st);
            let f = st.fight.as_ref().unwrap();
            if now - f.phase_ms >= COUNTDOWN_MS {
                let me = g.player()?;
                if let Some(p) = f.opponent.and_then(|h| ped_of(g, h)) {
                    let _ = p.fight(&me);
                    viper::log!("fight-club: FIGHT (opponent {:#x})", p.address());
                }
                let _ = g.help_text("FIGHT! Knock them down. Fists only.", 2500);
                let f = st.fight.as_mut().unwrap();
                f.phase_ms = now;
                f.last_task_ms = now;
                st.phase = Phase::Fighting;
            }
        }
        Phase::Fighting => {
            let me = g.player()?;
            let (opp, max_p, last_task) = {
                let f = st.fight.as_ref().unwrap();
                (f.opponent, f.player_max, f.last_task_ms)
            };
            let Some(opp) = opp.and_then(|h| ped_of(g, h)) else {
                finish(g, st, Outcome::Won, "Your opponent left the ring.");
                return Ok(());
            };
            // Player state first: a knocked-out player loses even if the opponent fell too.
            let my_hp = me.health().unwrap_or(0);
            if is_down(&me) || (my_hp as f32) < max_p as f32 * PLAYER_LOSE_SHARE {
                finish(g, st, Outcome::Lost, "You were knocked out.");
                return Ok(());
            }
            if me.weapon_in_hand().ok().flatten().is_some() {
                finish(g, st, Outcome::Forfeit, "You pulled a weapon.");
                return Ok(());
            }
            if me.position().map(|p| p.distance(RING) > RING_LEAVE).unwrap_or(false) {
                finish(g, st, Outcome::Forfeit, "You left the ring.");
                return Ok(());
            }
            let tier = TIERS[st.fight.as_ref().unwrap().tier];
            let opp_hp = opp.health().unwrap_or(0);
            if let Some(f) = st.fight.as_mut() {
                if opp_hp < f.opp_low {
                    viper::log!("fight-club: opponent hp {} -> {} (player hp {})", f.opp_low, opp_hp, my_hp);
                    f.opp_low = opp_hp;
                }
            }
            if knocked_out(&opp, opp_hp, tier.health as f32 * KO_SHARE) {
                finish(g, st, Outcome::Won, "");
                return Ok(());
            }
            if now - st.last_status_ms >= 2_000 {
                st.last_status_ms = now;
                let d = me.position().ok().zip(opp.position().ok()).map(|(a, b)| a.distance(b)).unwrap_or(-1.0);
                viper::log!("fight-club: status player hp {} opp hp {} dist {:.1}", my_hp, opp_hp, d);
                if let Some(f) = st.fight.as_ref() {
                    let alive = f.crowd.iter().filter(|(h, _)| ped_of(g, *h).is_some()).count();
                    let near = f.crowd.iter().filter_map(|(h, s)| ped_of(g, *h).and_then(|p| p.position().ok()).map(|p| p.distance(*s))).filter(|d| *d < 2.5).count();
                    viper::log!("fight-club: crowd alive {alive}, on spot {near}");
                }
            }
            if now - last_task >= RETASK_MS {
                let _ = opp.fight(&me);
                st.fight.as_mut().unwrap().last_task_ms = now;
            }
            if now - st.last_crowd_ms >= 1_000 {
                st.last_crowd_ms = now;
                if let Some(f) = st.fight.as_ref() {
                    let (here, away) = tend_crowd(g, f);
                    if away > 0 {
                        viper::log!("fight-club: crowd {here} on their spots, {away} walking back");
                    }
                }
            }
        }
        Phase::Aftermath => {
            let f = st.fight.as_ref().unwrap();
            if now - f.phase_ms >= AFTERMATH_MS || !player_at_club(g) {
                cleanup(g, st);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Menu
// ---------------------------------------------------------------------------------------------

const PAGE_MAIN: u32 = 0;
const ROW_GO: usize = 0;
const ROW_TIER: usize = 1;
const ROW_BET: usize = 2;
const ROW_FIGHT: usize = 3;
const ROW_CROWD: usize = 4;
const ROW_WAYPOINT: usize = 5;

struct ClubMenu {
    st: Shared,
}

impl ClubMenu {
    fn page(&self, g: &Game<'_>) -> Page {
        let st = self.st.borrow();
        let tier = TIERS[st.tier];
        let bet = BETS[st.bet_idx];
        let here = player_at_club(g);
        let fight_row = match st.phase {
            Phase::Idle => Row::action("Fight!")
                .detail(if here { "ready" } else { "go to the club first" })
                .description("Start the fight: the bet is taken from your wallet now."),
            _ => Row::action("Forfeit").detail("fight on").description("Give up the fight (you lose your bet)."),
        };
        let rows = alloc::vec![
            Row::action("Go to the club")
                .detail(if here { "you're here" } else { "La Perle" })
                .description("Takes you to the fight floor of the La Perle warehouse by Felisa Field."),
            Row::action("Opponent")
                .detail(format!("{} ({} hp)", tier.name, tier.health))
                .description("Select to switch: Rookie, Brawler, Bruiser, Champion. Tougher opponents pay more."),
            Row::action("Bet")
                .detail(format!(
                    "{} -> wins {}",
                    money(bet as i64),
                    money(payout(&tier, bet) as i64)
                ))
                .description(format!(
                    "Select to switch. Purse {} plus your bet x{}.{}",
                    money(tier.purse as i64),
                    tier.odds_x10 / 10,
                    tier.odds_x10 % 10
                )),
            fight_row,
            Row::toggle("Crowd", st.crowd_on).description("Spectators around the ring."),
            Row::action("Mark the club on the map").description("Sets a GPS waypoint to the club."),
            Row::action("Record")
                .detail(format!("{}W {}L, streak {}", st.wins, st.losses, st.streak))
                .description(format!(
                    "Best streak {}. Net earnings {}.",
                    st.best_streak,
                    money(st.earned)
                )),
        ];
        Page::new(PAGE_MAIN, "Underground Fight Club", rows)
    }

    fn refresh(&self, g: &Game<'_>, menu: &mut Menu) {
        let p = self.page(g);
        if let Some(cur) = menu.page_mut() {
            cur.set_rows(p.rows);
        }
    }
}

impl MenuHandler for ClubMenu {
    fn open(&mut self, g: &Game<'_>) -> Result<Page> {
        Ok(self.page(g))
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        match event {
            Event::Selected { page: PAGE_MAIN, row } => match row {
                ROW_GO => {
                    if self.st.borrow().phase != Phase::Idle {
                        let _ = g.notify("Finish the fight first.");
                    } else {
                        go_to_club(g)?;
                        menu.close();
                        let _ = g.help_text("Welcome to the Fight Club. Open the menu and pick a fight.", 5000);
                    }
                }
                ROW_TIER => {
                    let mut st = self.st.borrow_mut();
                    if st.phase == Phase::Idle {
                        st.tier = (st.tier + 1) % TIERS.len();
                        st.save(g);
                    }
                }
                ROW_BET => {
                    let mut st = self.st.borrow_mut();
                    if st.phase == Phase::Idle {
                        st.bet_idx = (st.bet_idx + 1) % BETS.len();
                        st.save(g);
                    }
                }
                ROW_FIGHT => {
                    let mut st = self.st.borrow_mut();
                    if st.phase == Phase::Idle {
                        match start_fight(g, &mut st) {
                            Ok(()) => menu.close(),
                            Err(msg) => {
                                let _ = g.notify(&format!("Fight Club: {msg}"));
                            }
                        }
                    } else if st.phase == Phase::Fighting || st.phase == Phase::Countdown {
                        finish(g, &mut st, Outcome::Forfeit, "You gave up.");
                        menu.close();
                    }
                }
                ROW_WAYPOINT => {
                    let _ = g.set_waypoint(RING);
                    let _ = g.notify("Fight Club marked on your map.");
                }
                _ => {}
            },
            Event::Toggled { page: PAGE_MAIN, row: ROW_CROWD, on } => {
                let mut st = self.st.borrow_mut();
                st.crowd_on = on;
                st.save(g);
            }
            _ => {}
        }
        if menu.is_open() {
            self.refresh(g, menu);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------------------------

pub fn register(m: &mut Mod) {
    m.description("Underground Fight Club: bare-knuckle fights for money in free roam.");
    let st: Shared = Rc::new(RefCell::new(State::new()));

    let s = Rc::clone(&st);
    m.on_start(move |g| {
        {
            let mut st = s.borrow_mut();
            st.load(g);
            if st.blip.is_none() {
                if let Ok(b) = g.add_blip(BlipType::LOCATION, RING) {
                    let _ = g.set_blip_name(b, "Fight Club");
                    st.blip = Some(b);
                }
            }
            viper::log!(
                "fight-club v{VERSION} ready: record {}W {}L, autotest {:?}",
                st.wins,
                st.losses,
                st.autotest
            );
        }
        let s2 = Rc::clone(&s);
        g.every(TICK_MS, move |g| {
            let mut st = s2.borrow_mut();
            if let Err(e) = tick(g, &mut st) {
                viper::log!("fight-club: tick error {e:?}");
            }
            Ok(Flow::Continue)
        });
        Ok(())
    });

    let s = Rc::clone(&st);
    m.on_unload(move |g| {
        let mut st = s.borrow_mut();
        if st.phase != Phase::Idle && st.fight.as_ref().map(|f| f.outcome.is_none()).unwrap_or(false) {
            // Reloaded mid-fight: give the bet back.
            let bet = st.fight.as_ref().map(|f| f.bet).unwrap_or(0);
            if bet > 0 {
                if let Ok(me) = g.player() {
                    let _ = me.give_cash(bet);
                }
            }
        }
        cleanup(g, &mut st);
        if let Some(old) = st.saved_max_wanted.take() {
            let _ = g.set_max_wanted_level(old);
        }
        if let Some(b) = st.blip.take() {
            let _ = g.remove_blip(b);
        }
        Ok(())
    });

    let s = Rc::clone(&st);
    m.unbound_action("go_to_club", move |g| {
        if s.borrow().phase != Phase::Idle {
            return g.notify("Finish the fight first.");
        }
        go_to_club(g)
    });

    let s = Rc::clone(&st);
    m.unbound_action("start_fight", move |g| {
        let mut st = s.borrow_mut();
        if let Err(msg) = start_fight(g, &mut st) {
            g.notify(&format!("Fight Club: {msg}"))?;
        }
        Ok(())
    });

    m.mod_menu(ClubMenu { st });
}

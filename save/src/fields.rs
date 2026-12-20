// SPDX-License-Identifier: MIT
//! Where everything in a saved game is, and what it is called in the JSON file. What each one means was read off the
//! game's scripts (docs/RESEARCH.md, "Saved games").

use crate::names::{
    CARDS, CHANNELS, ITEMS, MINI_COLORS, MINI_GAMES, PADS, PLACES, WALLPAPERS, WARES,
};
use crate::SAVED_AT;

/// What a name stands for.
#[derive(Clone, Copy)]
pub enum At {
    /// A variable: a number.
    Number(usize),
    /// A variable: a time; 0 is never.
    Time(usize),
    /// A variable whose values have names.
    Choice(usize, &'static [&'static str]),
    /// A variable that is 1 or 0.
    Yes(usize),
    /// A text: the variable with its length; the letters follow, so many at most.
    Text(usize, usize),
    /// A bit of a variable.
    Bit(usize, u32),
    /// Bytes: the first variable, where in there and how many. The variables' types are bytes like the others here.
    Bytes(usize, usize, usize),
    /// Four letters among such bytes.
    Letters(usize, usize),
}

pub struct Field {
    /// Names with a dot between them.
    pub path: String,
    pub at: At,
}

/// The game's flags are bits from this variable on, 1024 of them.
const FLAGS: usize = 9;
/// Two bits for each thing.
const THINGS: usize = 41;
const BOUGHT: usize = 186;

/// The memory of the hand-held console's cartridges, and what a card reader brought.
pub const MINI: usize = 420;
pub const MINI_SIZE: usize = 10_240;
const MINI_SAVES: usize = 6;
const PATTERN: usize = 2469;
const PATTERN_SIZE: usize = 2880;

const TIMES_OF_DAY: &[&str] = &["morning", "noon", "evening", "night"];
const WEATHERS: &[&str] = &["cloudy", "fine", "rainy", "snowy"];
/// What a plant is at, as the game calls it.
const GROWTH: &[&str] = &[
    "seed",
    "sprout",
    "seedling",
    "small_bud",
    "bud",
    "flower",
    "fruit",
    "stalk",
    "withered",
];
const PLANTS: &[&str] = &["none", "a", "b", "c", "d", "e", "f", "g"];

fn flag(n: usize) -> At {
    At::Bit(FLAGS + n / 32, n as u32 % 32)
}

/// Flags and their names.
const SINGLE: &[(usize, &str)] = &[
    (1, "story.reached.day_1"),
    (3, "story.reached.day_3"),
    (4, "story.reached.day_4"),
    (5, "story.creature_01_errand"),
    (6, "watched.eggzamination"),
    (7, "watched.news"),
    (8, "watched.weather_report"),
    (9, "watched.sheep_farm"),
    (10, "watched.art_study"),
    (11, "watched.shopping"),
    (12, "watched.fortune_cookie"),
    (13, "watched.shape_up"),
    (14, "watched.ranking"),
    (15, "watched.quiz"),
    (16, "watched.odd_one_out"),
    (17, "watched.anime_part_1"),
    (18, "watched.anime_part_2"),
    (19, "watched.anime_part_3"),
    (20, "watched.anime_part_4"),
    (21, "watched.anime_part_5"),
    (22, "watched.anime_full_version"),
    (23, "watched.anime_japanese_version"),
    (24, "watched.anime_hosted_by_kasumi"),
    (45, "filming.begun"),
    (46, "news.features.creature_03"),
    (47, "news.features.creature_04"),
    (48, "news.features.creature_05"),
    (49, "news.features.creature_06"),
    (50, "news.features.creature_07"),
    (51, "news.features.creature_08"),
    (52, "met.creature_03"),
    (53, "met.creature_04"),
    (54, "met.creature_05"),
    (55, "met.creature_06"),
    (56, "met.creature_07"),
    (57, "met.creature_08"),
    (58, "mini.partner_has_watched_you_play"),
    (59, "partner.has_hidden_behind_the_door"),
    (60, "story.paint_system_shown"),
    (61, "shopping.cobalt_pass_ordered"),
    (62, "partner.wants_to_watch_with_you"),
    (64, "story.disc_given_back.anime_japanese_version"),
    (65, "story.disc_given_back.anime_full_version"),
    (66, "garden.left.watered"),
    (67, "garden.right.watered"),
    (68, "now.time_of_day.morning"),
    (69, "now.time_of_day.noon"),
    (70, "now.time_of_day.evening"),
    (71, "now.time_of_day.night"),
    (72, "now.weather.around_the_house.cloudy"),
    (73, "now.weather.around_the_house.fine"),
    (74, "now.weather.around_the_house.rainy"),
    (75, "now.weather.viridian_forest.cloudy"),
    (76, "now.weather.viridian_forest.fine"),
    (77, "now.weather.viridian_forest.rainy"),
    (78, "now.weather.cobalt_coast.cloudy"),
    (79, "now.weather.cobalt_coast.fine"),
    (80, "now.weather.cobalt_coast.rainy"),
    (81, "now.weather.mt_snowfall.cloudy"),
    (82, "now.weather.mt_snowfall.fine"),
    (83, "now.weather.mt_snowfall.snowy"),
    (524, "settings.rumble_off"),
    (525, "story.seen.daily_scene"),
    (526, "story.seen.first_anime"),
    (527, "story.seen.professor_about_the_wild_one"),
    (528, "story.seen.professor_thanks_for_the_reports"),
    (529, "story.seen.partner_missing"),
    (531, "partner.learned.next_and_previous_channel"),
    (532, "partner.learned.to_change_channels"),
    (533, "story.seen.first_day_done"),
    (534, "partner.learned.to_sing"),
    (535, "partner.learned.to_sing_a_little_better"),
    (536, "partner.learned.to_sing_very_well"),
    (537, "partner.has_played_music"),
    (538, "partner.has_danced"),
    (539, "garden.begun"),
    (540, "places_seen.springleaf_field"),
    (541, "places_seen.springleaf_field_with_partner"),
    (544, "places_seen.viridian_forest"),
    (546, "places_seen.viridian_forest_concert"),
    (547, "places_seen.camp_site"),
    (548, "places_seen.cobalt_coast"),
    (549, "story.tic_tac_toe_played"),
    (550, "places_seen.mt_snowfall"),
    (552, "story.fan_mail_written"),
    (553, "story.snowman_photographed"),
    (554, "places_seen.ice_cave"),
    (555, "story.creature_01_lamp_used"),
    (558, "story.ice_cave_open"),
    (559, "places_seen.ruins"),
    (560, "story.disc_of_part_5_found"),
    (562, "story.camp_show_seen"),
    (563, "binder.first_there"),
    (564, "binder.reward_for_25"),
    (565, "binder.reward_for_50"),
    (566, "binder.reward_for_101"),
    (567, "mini.found"),
    (568, "paint.first_picture_painted"),
    (569, "paint.system_usable"),
    (572, "watched.weather_report_to_the_end"),
    (573, "filming.going_on"),
    (574, "watched.anime_japanese_version_to_the_end"),
    (575, "partner.helped_to_move"),
    (576, "story.cobalt_pass_noticed"),
    (577, "paint.paid_for"),
    (579, "news.wooden_box_told"),
    (607, "story.snowfall_pass_there"),
    (608, "partner.learned.about_the_smell_of_tv"),
    (609, "partner.gave_first_present"),
    (610, "shopping.snowfall_pass_ordered"),
    (611, "shopping.binder_ordered"),
    (612, "fortune_cookie.eaten"),
    (613, "paint.picture_waits_for_the_professor"),
    (614, "eggzamination.begun"),
    (615, "sheep_farm.count_begun"),
    (616, "filming.shown"),
    (617, "story.disc_hidden_at_the_ruins"),
    (618, "settings.surround_sound"),
    (606, "paint.has_card_pattern"),
];

/// The variables that are one thing each.
const VARIABLES: &[(&str, At)] = &[
    ("saved_at", At::Time(SAVED_AT)),
    ("player.name", At::Text(296, 21)),
    ("player.money", At::Number(251)),
    ("story.day", At::Number(393)),
    ("story.days_done", At::Number(392)),
    ("story.day_began_at", At::Time(391)),
    ("story.first_played.month", At::Number(320)),
    ("story.first_played.day", At::Number(321)),
    ("story.report_step", At::Number(396)),
    ("story.creature_09_explained", At::Yes(394)),
    ("story.demo_to_show", At::Yes(395)),
    ("story.ruins_searched", At::Number(403)),
    ("story.snow_scene_step", At::Number(402)),
    ("story.disc_thrown_out_at", At::Time(3236)),
    ("partner.name", At::Text(334, 20)),
    ("partner.trust", At::Number(319)),
    ("partner.times_on_guard", At::Number(327)),
    ("partner.song_level", At::Number(318)),
    ("partner.exercise_level", At::Number(325)),
    ("partner.helped_to_move_at", At::Time(355)),
    ("partner.wishes.channel", At::Choice(322, &CHANNELS)),
    ("partner.wishes.anime_channel", At::Choice(323, &CHANNELS)),
    ("partner.wishes.something_tomorrow_since", At::Time(324)),
    (
        "partner.wishes.time_of_day.value",
        At::Choice(328, TIMES_OF_DAY),
    ),
    ("partner.wishes.time_of_day.place", At::Choice(329, &PLACES)),
    ("partner.wishes.time_of_day.since", At::Time(330)),
    ("partner.wishes.weather.value", At::Choice(331, WEATHERS)),
    ("partner.wishes.weather.place", At::Choice(332, &PLACES)),
    ("partner.wishes.weather.since", At::Time(333)),
    ("tv.channel", At::Choice(388, &CHANNELS)),
    ("settings.language", At::Number(3238)),
    ("garden.left.plant", At::Choice(397, PLANTS)),
    ("garden.right.plant", At::Choice(398, PLANTS)),
    ("garden.left.growth", At::Choice(399, GROWTH)),
    ("garden.right.growth", At::Choice(400, GROWTH)),
    ("garden.grown_at", At::Time(401)),
    ("concert.next", At::Number(406)),
    ("tic_tac_toe.won", At::Number(405)),
    ("snowman.stage", At::Number(418)),
    ("snowman.built_at", At::Time(419)),
    ("weather_report.times_seen", At::Number(250)),
    ("filming.place", At::Choice(407, &PLACES)),
    ("filming.scene", At::Number(408)),
    ("filming.scene_detail", At::Number(409)),
    ("filming.actors", At::Number(410)),
    ("filming.first_actor", At::Number(411)),
    ("filming.second_actor", At::Number(412)),
    ("filming.at", At::Time(413)),
    ("filming.weather", At::Choice(414, WEATHERS)),
    ("filming.time_of_day", At::Choice(415, TIMES_OF_DAY)),
    ("news.wooden_box_told_at", At::Time(416)),
    ("news.feature_told_at", At::Time(417)),
    ("eggzamination.ends_at", At::Time(169)),
    ("eggzamination.answers.1", At::Number(170)),
    ("eggzamination.answers.2", At::Number(171)),
    ("eggzamination.answers.3", At::Number(172)),
    ("eggzamination.answers.4", At::Number(173)),
    ("eggzamination.right_answer", At::Number(174)),
    ("eggzamination.chosen.answer", At::Number(175)),
    ("eggzamination.chosen.stake", At::Number(176)),
    ("eggzamination.egg", At::Number(177)),
    ("eggzamination.waiting_for_result", At::Yes(178)),
    ("eggzamination.began_at", At::Time(179)),
    ("eggzamination.seconds_left", At::Number(180)),
    ("eggzamination.result_told", At::Number(3233)),
    ("sheep_farm.counted", At::Number(181)),
    ("sheep_farm.began_at", At::Time(182)),
    ("sheep_farm.scenery", At::Number(183)),
    ("sheep_farm.count_to", At::Number(3232)),
    ("fortune_cookie.text", At::Number(184)),
    ("fortune_cookie.at", At::Time(185)),
    ("paint.title", At::Text(3189, 20)),
    ("paint.title_before", At::Text(3210, 20)),
    ("paint.painted_at", At::Time(3231)),
    ("paint.price", At::Number(3234)),
    ("paint.price_to_pay", At::Number(3235)),
    ("paint.poster", At::Number(3237)),
    ("statistics.seconds_watching_tv", At::Number(284)),
    ("statistics.seconds_playing_mini", At::Number(285)),
    ("statistics.visits.springleaf_field", At::Number(286)),
    ("statistics.visits.viridian_forest", At::Number(287)),
    ("statistics.visits.cobalt_coast", At::Number(288)),
    ("statistics.visits.mt_snowfall", At::Number(289)),
    ("statistics.visits.camp_site", At::Number(290)),
    ("statistics.times_tv_was_on", At::Number(291)),
    ("statistics.pictures_painted", At::Number(292)),
    ("statistics.things_taken", At::Number(293)),
    ("statistics.things_bought", At::Number(294)),
    ("mini.color", At::Choice(2468, &MINI_COLORS)),
];

/// Everything that has a name, in the order of the file.
pub fn fields() -> Vec<Field> {
    let mut all: Vec<Field> = Vec::new();
    let mut add = |path: String, at: At| all.push(Field { path, at });
    for &(path, at) in VARIABLES {
        add(path.into(), at);
    }
    for &(n, path) in SINGLE {
        add(path.into(), flag(n));
    }
    let channels = CHANNELS.iter().enumerate().skip(1);
    for (i, name) in channels.clone() {
        add(format!("tv.seconds_watched.{name}"), At::Number(252 + i));
    }
    // 1: it is to come, 2: it is announced, 3: it is there.
    for (i, name) in channels {
        add(format!("tv.program_state.{name}"), At::Number(356 + i));
    }
    for slot in 0..10 {
        let mut part = |name: &str, at| add(format!("deliveries.{}.{name}", slot + 1), at);
        part("on_its_way", At::Yes(190 + slot));
        part("thing", At::Choice(200 + slot, &ITEMS));
        part("price", At::Number(210 + slot));
        part("second_thing", At::Choice(220 + slot, &ITEMS));
        part("ordered_at", At::Time(230 + slot));
        part("at_once", At::Yes(240 + slot));
    }
    for (i, name) in WARES.iter().enumerate() {
        let at = At::Bit(BOUGHT + i / 32, i as u32 % 32);
        add(format!("shopping.bought.{name}"), at);
    }
    for (i, name) in MINI_GAMES.iter().enumerate() {
        add(format!("mini.cartridges.{name}"), flag(25 + i));
    }
    for (i, name) in MINI_GAMES.iter().enumerate() {
        add(format!("mini.played.{name}"), flag(35 + i));
    }
    for (i, name) in MINI_COLORS.iter().enumerate() {
        add(format!("mini.colors.{name}"), flag(580 + i));
    }
    for (i, name) in PADS.iter().enumerate() {
        add(format!("room.pad.{name}"), flag(585 + i));
    }
    for (i, name) in WALLPAPERS.iter().enumerate() {
        add(format!("room.wallpaper.{name}"), flag(595 + i));
    }
    for (i, name) in CARDS.iter().enumerate() {
        for (first, kind) in [
            (304, "single"),
            (194, "multi"),
            (84, "platinum"),
            (414, "new"),
        ] {
            add(format!("cards.{name}.{kind}"), flag(first + i));
        }
    }
    let things = ITEMS
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.is_empty());
    for (i, name) in things {
        let at = (THINGS + i / 16, i as u32 % 16 * 2);
        add(format!("things.{name}.owned"), At::Bit(at.0, at.1));
        add(format!("things.{name}.in_place"), At::Bit(at.0, at.1 + 1));
    }
    // The cartridges' memory: a head, a list of six saved games, then these, and the console's own.
    add("mini.memory.head".into(), At::Bytes(MINI, 0, 4));
    for i in 0..MINI_SAVES {
        let mut part = |name: &str, at| add(format!("mini.memory.saves.{}.{name}", i + 1), at);
        part("game", At::Letters(MINI, 4 + 18 * i));
        part("entry", At::Bytes(MINI, 8 + 18 * i, 14));
        part("data", At::Bytes(MINI, 130 + 1280 * i, 1280));
    }
    add(
        "mini.memory.behind_the_list".into(),
        At::Bytes(MINI, 112, 18),
    );
    let rest = 130 + 1280 * MINI_SAVES;
    add(
        "mini.memory.rest".into(),
        At::Bytes(MINI, rest, MINI_SIZE - rest),
    );
    add(
        "paint.card_pattern".into(),
        At::Bytes(PATTERN, 0, PATTERN_SIZE),
    );
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// No name and no bit twice.
    #[test]
    fn once_each() {
        let (mut names, mut places) = (HashSet::new(), HashSet::new());
        for f in fields() {
            assert!(names.insert(f.path.clone()), "{}", f.path);
            let mut place = |v: usize, bit: u32| assert!(places.insert((v, bit)), "{}", f.path);
            let mut whole = |v: usize| (0..32).for_each(|b| place(v, b));
            match f.at {
                At::Number(v) | At::Time(v) | At::Choice(v, _) | At::Yes(v) => whole(v),
                At::Text(v, most) => (v..=v + most).for_each(whole),
                At::Bit(v, bit) => place(v, bit),
                At::Bytes(..) | At::Letters(..) => {}
            }
        }
    }
}

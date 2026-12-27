//! Which stages are 3D ones, and which 3D mode each suits. An installed
//! stage tells by its def; one still in the catalogue only by its id, and
//! what it looks like from behind was measured on the models: the camera
//! of a Free Arena turned all the way round at three places of each.

use crate::game::Mode;

/// Closed all the way round: nothing is missing wherever the camera looks.
const ROUND: &[&str] = &[
    "bleachsokyokuhill",
    "bleachsrdesertpillars",
    "bleachsrkarakurarooftops",
    "bt3cityruinsnight",
    "bt3desertevening",
    "bt3destroyednamek",
    "bt3muscletower",
    "bt3plains",
    "bt3planetvegeta",
    "bt3rockyarea",
    "bt3sacredworldkai",
    "bt3satancity",
    "bt3timechamber",
    "dream",
    "mbskyhigh",
    "mkdalosttomb",
    "strangedimension",
    "trenobattlearena",
    "ubherostadium",
    "ultimeciacastlebridge",
];

/// Built to be seen from the front, with nothing behind the camera.
const FRONT: &[&str] = &[
    "abandondedtemple",
    "actionsinthelowerworld",
    "battleatthethreshold",
    "beforenightfalls",
    "clearskiesoverthecampsite",
    "crimsonchapel",
    "dapoolroom",
    "destinysentrance",
    "duskacurioustransition",
    "facethesurgingwaves",
    "gatheringofoldblood",
    "glowingmansion",
    "inescapablecityblindspot",
    "kofasclonelabnight",
    "kofasmukailair",
    "kofxivderelictchurch",
    "maabstage1",
    "maabstage3",
    "maabstage5",
    "maabstage6",
    "maabstage7",
    "maabstage8",
    "magiciansnightex",
    "middaycoincidence",
    "momentaryvisitor",
    "moonlitaltar",
    "mvc2abysstemple",
    "mvc2airship",
    "mvc2cavern",
    "mvc2circus",
    "mvc2clocktower",
    "mvc2desert",
    "mvc2industrial",
    "mvc2river",
    "mvc2swamp",
    "npbzstage1",
    "npbzstage10",
    "npbzstage3",
    "npbzstage5",
    "npbzstage6",
    "npbzstage7",
    "npbzstage8",
    "permafrost",
    "plazaatdawn",
    "prisontowerhall",
    "purgatory",
    "pxz2newyork",
    "pxzkoryujiestate",
    "rainymoon",
    "redsproutedmemories",
    "shadygarage",
    "shiningcolosseum",
    "sm64bowserinthedarkworld",
    "summersky",
    "thepromisedday",
    "thesubway",
    "tomorrowscollapse",
    "windmill",
    "windmillnight",
    "wondrousplayroom",
];

/// Not offered: too large to load, pictures there is no reader for, or a
/// tilted camera (`yshift`) that leaves the ground short.
const ODD: &[&str] = &[
    "abandonedsubway",
    "afatefulcrossroads",
    "afatefuldestination",
    "coolingroom",
    "greatcatsvillager",
    "maabstage4",
    "tatamideathmatch",
];

/// Round, but too small or bare for an Arena Brawl.
const SMALL: &[&str] = &["mbskyhigh", "ultimeciacastlebridge"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Round,
    Front,
    Odd,
}

fn key(id: &str) -> String {
    let id = id.chars().filter(char::is_ascii_alphanumeric);
    id.map(|c| c.to_ascii_lowercase()).collect()
}

/// What is known of the 3D stage `id` (`None`: a 2D one, or nobody's).
pub fn known(id: &str) -> Option<Shape> {
    let key = key(id);
    let has = |l: &[&str]| l.binary_search(&key.as_str()).is_ok();
    if has(ROUND) {
        Some(Shape::Round)
    } else if has(FRONT) {
        Some(Shape::Front)
    } else {
        has(ODD).then_some(Shape::Odd)
    }
}

/// Is stage `id` listed in `mode`? `solid` is whether its def has a model
/// (`None` when it is not here to be read).
pub fn listed(mode: Mode, id: &str, solid: Option<bool>) -> bool {
    let shape = known(id);
    if !solid.unwrap_or(shape.is_some()) {
        return !matches!(mode, Mode::Depth | Mode::Free | Mode::Brawl);
    }
    match mode {
        // (one nobody measured may be round)
        Mode::Free => matches!(shape, Some(Shape::Round) | None),
        Mode::Brawl => matches!(shape, Some(Shape::Round) | None) && !SMALL.contains(&&*key(id)),
        Mode::Depth => solid.is_some() || shape != Some(Shape::Odd),
        // its own `[Arena]` stages, whatever they are made of
        Mode::Arena => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_lists_its_own_stages() {
        for l in [ROUND, FRONT, ODD] {
            assert!(l.is_sorted());
        }
        let modes = |id: &str, solid| {
            [Mode::Versus, Mode::Online, Mode::Depth, Mode::Free].map(|m| listed(m, id, solid))
        };
        let brawl = |id: &str| listed(Mode::Brawl, id, None);
        assert!(brawl("BT3_Plains") && !brawl("mbskyhigh") && !brawl("WindMill"));
        assert!(!brawl("Namek") && listed(Mode::Brawl, "mine", Some(true)));
        assert_eq!(modes("Namek", None), [true, true, false, false]);
        assert_eq!(modes("BT3_RockyArea", None), [false, false, true, true]);
        assert_eq!(modes("MAAB_Stage_1", None), [false, false, true, false]);
        assert_eq!(
            modes("MAAB_Stage_1", Some(true)),
            [false, false, true, false]
        );
        assert_eq!(
            modes("Destiny_s_Entrance", None),
            [false, false, true, false]
        );
        assert_eq!(modes("MAAB_Stage_4", None), [false; 4]);
        // somebody's own
        assert_eq!(modes("mine", Some(true)), [false, false, true, true]);
        assert_eq!(modes("mine", Some(false)), [true, true, false, false]);
    }
}

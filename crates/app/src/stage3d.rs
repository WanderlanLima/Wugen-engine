//! The catalogue's 3D stages. This version of the game has nothing to draw
//! them with: they are left out of every list, and live in a folder of their
//! own ([`rugen_content::Library::stages3d_dir`]). One on this device tells
//! by its def ([`rugen_content::def_is_3d`]); the catalogue says which of its
//! own are (`model`), and these ids are those of before it did.

const IDS: &[&str] = &[
    "abandondedtemple",
    "abandonedsubway",
    "actionsinthelowerworld",
    "afatefulcrossroads",
    "afatefuldestination",
    "battleatthethreshold",
    "beforenightfalls",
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
    "clearskiesoverthecampsite",
    "coolingroom",
    "crimsonchapel",
    "dapoolroom",
    "destinysentrance",
    "dream",
    "duskacurioustransition",
    "facethesurgingwaves",
    "gatheringofoldblood",
    "glowingmansion",
    "greatcatsvillager",
    "inescapablecityblindspot",
    "kofasclonelabnight",
    "kofasmukailair",
    "kofxivderelictchurch",
    "maabstage1",
    "maabstage3",
    "maabstage4",
    "maabstage5",
    "maabstage6",
    "maabstage7",
    "maabstage8",
    "magiciansnightex",
    "mbskyhigh",
    "middaycoincidence",
    "mkdalosttomb",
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
    "strangedimension",
    "summersky",
    "tatamideathmatch",
    "thepromisedday",
    "thesubway",
    "tomorrowscollapse",
    "trenobattlearena",
    "ubherostadium",
    "ultimeciacastlebridge",
    "windmill",
    "windmillnight",
    "wondrousplayroom",
];

/// Is `id` one of the catalogue's 3D stages?
pub fn known(id: &str) -> bool {
    let id = id.chars().filter(char::is_ascii_alphanumeric);
    let key: String = id.map(|c| c.to_ascii_lowercase()).collect();
    IDS.binary_search(&key.as_str()).is_ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_catalogues_3d_stages_are_known_by_their_id() {
        assert!(super::IDS.is_sorted());
        assert!(super::known("BT3_DestroyedNamek") && super::known("strangedimension"));
        assert!(!super::known("Acropolis") && !super::known("training"));
    }
}

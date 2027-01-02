//! Compatibility regressions from the owner's play reports: MUGEN content
//! must work unchanged, so each fix is pinned here with a synthetic state on
//! KFM (always run when the reference tree is present) and, where the
//! report came from a community fighter, with that fighter
//! (`RUGEN_GOLDEN_CHARS=<dir with G6_Sasuke_Rinnegan/ Goku/>
//! cargo test -p rugen-sim compat -- --ignored`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::explod::{PosType, Space};
use crate::headless::{MatchSpec, build_world};
use crate::scale::FighterSize;
use crate::world::{Event, Movement, Stage, World};
use crate::{Buttons, CharData};

fn reference() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference/mugen-1.1b1")
}

fn kfm() -> Option<Arc<CharData>> {
    let p = reference().join("chars/kfm/kfm.def");
    p.exists()
        .then(|| CharData::load(&p).unwrap_or_else(|e| panic!("load kfm: {e}")))
}

/// KFM vs KFM with `size`, past the intro.
fn kfm_world(size: FighterSize) -> Option<World> {
    let d = kfm()?;
    let mut w = World::new(Stage::default(), 1);
    w.fighter_size = size;
    w.add_player(d.clone(), 0, 1);
    w.add_player(d, 1, 2);
    w.start_round();
    skip_intro(&mut w);
    Some(w)
}

fn skip_intro(w: &mut World) {
    let mut guard = 0;
    while w.round.round_state() != 2 && guard < 2000 {
        w.step(&[Buttons::default(), Buttons::default()]);
        guard += 1;
    }
}

fn run(w: &mut World, n: usize) {
    for _ in 0..n {
        w.step(&[Buttons::default(), Buttons::default()]);
    }
}

fn state_text(no: i32, body: &str) -> String {
    format!("[Statedef {no}]\ntype = S\nmovetype = I\nphysics = S\nanim = 0\nctrl = 0\n{body}\n")
}

/// Give P1 (data slot 0) extra states and put it in `no`.
fn with_state(w: &mut World, no: i32, body: &str) {
    let d = w.data[0]
        .with_states("compat", &state_text(no, body))
        .unwrap();
    w.data[0] = d;
    w.change_state(0, no, None, None);
}

fn explod_by_id(w: &World, id: i32) -> &crate::explod::Explod {
    w.explods
        .iter()
        .find(|e| !e.removed && e.id == id)
        .unwrap_or_else(|| panic!("explod {id} missing"))
}

/// Screen position (x from the centre, y from the top, stage units) of a
/// screen-space explod.
fn screen_pos(e: &crate::explod::Explod) -> [f32; 2] {
    assert!(e.on_screen(), "explod {} drawn in screen space", e.id);
    e.draw_pos()
}

/// Owner report 1 / 2 (Sasuke's Kirin clouds in the middle of the screen,
/// Goku's full-screen super backgrounds wrong): `postype = back / front /
/// left / right` explods live in screen space, measured from the top of the
/// screen, in the owner's localcoord and never zoomed by FIGHTER SIZE.
#[test]
fn screen_explods_are_laid_out_on_the_screen() {
    for size in [FighterSize::None, FighterSize::Normal, FighterSize::Chibi] {
        let Some(mut w) = kfm_world(size) else { return };
        with_state(
            &mut w,
            7100,
            "[State 7100, sky]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 1\n\
             postype = back\npos = 155,-10\nbindtime = -1\nremovetime = -1\n\n\
             [State 7100, left]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 2\n\
             postype = left\npos = 20,90\nremovetime = -1\n\n\
             [State 7100, right]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 3\n\
             postype = right\npos = -20,90\nremovetime = -1\n\n\
             [State 7100, screen p1]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 4\n\
             space = screen\npos = 0,0\nremovetime = -1\n\n\
             [State 7100, stage left]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 5\n\
             space = stage\npostype = left\npos = 0,0\nremovetime = -1\n\n\
             [State 7100, body]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 6\n\
             pos = 0,-50\nremovetime = -1\n",
        );
        run(&mut w, 3);
        // KFM is a 320 fighter on a 320 stage: one screen unit per local one
        let s = w.screen_scale(w.players[0].data);
        assert_eq!(s, 1.0);
        let half = w.stage.width / 2.0;
        // P1 faces right: back = the left edge
        let sky = explod_by_id(&w, 1);
        assert_eq!(sky.postype, PosType::Left);
        assert_eq!(screen_pos(sky), [-half + 155.0, -10.0], "{size:?}");
        assert_eq!(screen_pos(explod_by_id(&w, 2)), [-half + 20.0, 90.0]);
        let right = explod_by_id(&w, 3);
        assert_eq!(right.postype, PosType::Right);
        assert_eq!(screen_pos(right), [half - 20.0, 90.0]);
        // screen-space p1: the player's position read as a screen one, the
        // ground line below the top
        let ls = w.local_scale(0);
        let p = w.players[0].pos;
        let sp = screen_pos(explod_by_id(&w, 4));
        assert!((sp[0] - p[0] * ls).abs() < 1e-3);
        assert!((sp[1] - (w.stage.zoffset + p[1] * ls)).abs() < 1e-3);
        // an explicit stage space keeps left in the stage, at the edge
        let st = explod_by_id(&w, 5);
        assert_eq!(st.resolved_space(), Space::Stage);
        assert!((st.draw_pos()[0] - w.screen_left()).abs() < 1.0);
        // a normal explod still follows the fighter's zoom
        let body = explod_by_id(&w, 6);
        assert!(!body.on_screen());
        assert!((body.draw_pos()[1] - (p[1] - 50.0) * ls).abs() < 1e-3);
    }
}

/// `GameWidth` / `ScreenWidth` are in the fighter's own localcoord (Ikemen),
/// the units its screen-space explods use: 320 for KFM on any stage size.
#[test]
fn game_width_is_in_the_fighters_units() {
    let Some(d) = kfm() else { return };
    let stage = Stage {
        width: 1280.0,
        height: 720.0,
        zoffset: 600.0,
        ..Stage::default()
    };
    let mut w = World::new(stage, 1);
    w.add_player(d.clone(), 0, 1);
    w.add_player(d, 1, 2);
    w.start_round();
    let code = |t: &str| rugen_cns::compile(t).unwrap();
    let sw = w.debug_eval(0, &code("ScreenWidth")).to_f();
    let sh = w.debug_eval(0, &code("ScreenHeight")).to_f();
    assert_eq!((sw, sh), (320.0, 180.0));
    let gw = w.debug_eval(0, &code("GameWidth")).to_f();
    assert!((gw - 320.0 / w.cam_zoom).abs() < 1e-3, "{gw}");
}

// ------------------------------------------------- community fighters

fn golden_dir() -> Option<PathBuf> {
    std::env::var("RUGEN_GOLDEN_CHARS").ok().map(PathBuf::from)
}

/// Sasuke (P1) vs Goku with `size`, past the intro.
fn community(p1: &Path, p2: &Path, size: FighterSize) -> World {
    let root = reference();
    let stage = root.join("stages/kfm.def");
    let spec = MatchSpec {
        life: None,
        p1,
        p2,
        stage: Some(&stage),
        data_dir: &root.join("data"),
        motif: &root.join("data/system.def"),
        zoom: crate::headless::ONLINE_ZOOM,
        movement: Movement::default(),
        round_time: None,
        ai: [0, 0],
        fighter_size: size,
        seed: 7,
    };
    let mut w = build_world(&spec).expect("world");
    skip_intro(&mut w);
    w
}

/// Sasuke's Kirin (state 1300): the "Rain" helper's clouds (explod 1811,
/// `postype = back`, pos y -10) sit at the top of the screen, not on the
/// ground line in the middle of it, with FIGHTER SIZE none or normal.
#[test]
#[ignore]
fn sasuke_kirin_clouds_are_in_the_sky() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    for size in [FighterSize::None, FighterSize::Normal] {
        let mut w = community(&sasuke, &goku, size);
        w.players[0].power = w.players[0].power_max;
        w.change_state(0, 1300, None, None);
        let mut seen = false;
        for _ in 0..400 {
            run(&mut w, 1);
            for e in w
                .explods
                .iter()
                .filter(|e| !e.removed && e.anim.action == 1811)
            {
                let [_, y] = screen_pos(e);
                let s = w.screen_scale(w.players[e.owner].data);
                assert!((y - -10.0 * s).abs() < 1e-3, "clouds at y {y} ({size:?})");
                seen = true;
            }
        }
        assert!(seen, "Kirin made its clouds ({size:?})");
    }
}

/// Goku's Genkidama (state 3001): the portrait helper lays its cut-in out in
/// screen space at 320x240 positions (Blue Lights FX at 20,90 from the left
/// edge), unscaled by FIGHTER SIZE, which zooms Goku x1.3 at normal.
#[test]
#[ignore]
fn goku_super_cut_in_fills_the_screen() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    for size in [FighterSize::None, FighterSize::Normal] {
        let mut w = community(&goku, &sasuke, size);
        w.players[0].power = w.players[0].power_max;
        w.change_state(0, 3001, None, None);
        run(&mut w, 25);
        let s = w.screen_scale(w.players[0].data);
        let half = w.stage.width / 2.0;
        let lights = w
            .explods
            .iter()
            .find(|e| !e.removed && e.anim.action == 3090)
            .unwrap_or_else(|| panic!("Blue Lights FX ({size:?})"));
        let [x, y] = screen_pos(lights);
        assert!((x - (-half + 20.0 * s)).abs() < 1e-3, "x {x} ({size:?})");
        assert!((y - 90.0 * s).abs() < 1e-3, "y {y} ({size:?})");
        // the cut-in hides the stage and the bars
        use crate::player::assert;
        assert!(w.players.iter().any(|p| p.asserted(assert::NOBG)));
        assert!(w.players.iter().any(|p| p.asserted(assert::NOBARDISPLAY)));
    }
}

/// Owner report 3 (Susanoo's dark copy misaligned): a helper's omitted
/// `size.*` come from the helper that creates it (MUGEN docs, Ikemen
/// `newHelper`), not from the root's constants.
#[test]
fn helpers_inherit_their_parents_size() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    let text = format!(
        "{}{}{}",
        state_text(
            7200,
            "[State 7200, a]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7201\nid = 71\n\
             size.xscale = .6\nsize.yscale = .5\n"
        ),
        state_text(
            7201,
            "[State 7201, b]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7202\nid = 72\n"
        ),
        state_text(7202, "[State 7202, c]\ntype = Null\ntrigger1 = 1\n"),
    );
    let d = w.data[0].with_states("compat", &text).unwrap();
    w.data[0] = d;
    w.change_state(0, 7200, None, None);
    run(&mut w, 4);
    let by_id = |hid: i32| {
        w.players
            .iter()
            .find(|p| !p.removed && p.helper_index > 0 && p.helper_id == hid)
            .unwrap_or_else(|| panic!("helper {hid}"))
    };
    let (a, b) = (by_id(71), by_id(72));
    assert_eq!((a.size.xscale, a.size.yscale), (0.6, 0.5));
    assert_eq!((b.size.xscale, b.size.yscale), (0.6, 0.5));
}

/// A helper without `ownpal` shows its root's PalFX and ignores its own
/// PalFX controllers (Ikemen `getPalfx` / `palFX.Run`); with `ownpal = 1`
/// its PalFX is its own.
#[test]
fn helper_palfx_follows_ownpal() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    let text = format!(
        "{}{}",
        state_text(
            7300,
            "[State 7300, shared]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7301\nid = 81\n\n\
             [State 7300, own]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7301\nid = 82\n\
             ownpal = 1\n\n\
             [State 7300, root]\ntype = PalFX\ntrigger1 = time = 0\ntime = 100\nadd = 0,0,200\n"
        ),
        state_text(
            7301,
            "[State 7301, white]\ntype = PalFX\ntrigger1 = 1\ntime = 100\nadd = 255,255,255\n"
        ),
    );
    let d = w.data[0].with_states("compat", &text).unwrap();
    w.data[0] = d;
    w.change_state(0, 7300, None, None);
    run(&mut w, 3);
    let idx = |hid: i32| {
        w.players
            .iter()
            .position(|p| !p.removed && p.helper_index > 0 && p.helper_id == hid)
            .unwrap_or_else(|| panic!("helper {hid}"))
    };
    let (shared, own) = (idx(81), idx(82));
    assert!(
        !w.players[shared].palfx.active(),
        "its own PalFX did nothing"
    );
    assert_eq!(
        w.drawn_palfx(shared).add,
        [0, 0, 200],
        "drawn with the root's"
    );
    assert_eq!(w.drawn_palfx(own).add, [255, 255, 255]);
}

/// HitDef `palfx.*` tints the target on a hit (the white flash of a ki
/// blast or a super).
#[test]
fn hitdef_palfx_reaches_the_target() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    w.players[0].pos[0] = -20.0;
    w.players[1].pos[0] = 20.0;
    // KFM's light punch (anim 200) reaches with its Clsn1
    let text = "[Statedef 7400]\ntype = S\nmovetype = A\nphysics = S\nanim = 200\nctrl = 0\n\n\
        [State 7400, hit]\ntype = HitDef\ntrigger1 = time = 0\nattr = S, NA\ndamage = 10\n\
        animtype = light\nguardflag = MA\nhitflag = MAF\npausetime = 0,0\n\
        palfx.time = 20\npalfx.add = 255,255,255\npalfx.mul = 128,128,128\n";
    let d = w.data[0].with_states("compat", text).unwrap();
    w.data[0] = d;
    w.change_state(0, 7400, None, None);
    let mut hit = false;
    for _ in 0..12 {
        run(&mut w, 1);
        if w.players[1].palfx.active() {
            hit = true;
            break;
        }
    }
    assert!(hit, "P2 was hit and tinted");
    assert_eq!(w.players[1].palfx.add, [255, 255, 255]);
    assert_eq!(w.players[1].palfx.mul, [128, 128, 128]);
}

/// Explods follow their owner's PalFX unless `ownpal = 1`, which gives them
/// their own (`palfx.*`, Ikemen); fightfx sparks are always `ownpal`.
#[test]
fn explod_ownpal_and_palfx() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    with_state(
        &mut w,
        7500,
        "[State 7500, follows]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 1\nremovetime = -1\n\n\
         [State 7500, own]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 2\nremovetime = -1\n\
         ownpal = 1\npalfx.time = -1\npalfx.add = 50,60,70\n",
    );
    run(&mut w, 2);
    let a = explod_by_id(&w, 1);
    assert!(!a.ownpal);
    let b = explod_by_id(&w, 2);
    assert!(b.ownpal);
    assert!(b.palfx.active());
    assert_eq!(b.palfx.add, [50, 60, 70]);
}

/// Sasuke's Susanoo (awakening 552 -> helper 4050, `size.xscale = .6`)
/// creates its dark "Negro" copy (4460, no size) at the same scale, so the
/// two line up.
#[test]
#[ignore]
fn sasuke_susanoo_copies_line_up() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    let mut w = community(&sasuke, &goku, FighterSize::Normal);
    w.players[0].power = w.players[0].power_max;
    w.change_state(0, 552, None, None);
    let mut seen = false;
    for _ in 0..300 {
        run(&mut w, 1);
        let body = w.players.iter().find(|p| !p.removed && p.state_no == 4050);
        let shade = w.players.iter().find(|p| !p.removed && p.state_no == 4460);
        if let (Some(b), Some(s)) = (body, shade) {
            assert_eq!(s.size.xscale, b.size.xscale);
            assert_eq!(s.size.yscale, b.size.yscale);
            assert!((b.size.xscale - 0.6).abs() < 1e-6);
            assert_eq!(s.pos, b.pos, "bound to the body");
            seen = true;
        }
    }
    assert!(seen, "Susanoo and its shade appeared");
}

/// Goku's ki blast (state 400): the glow helper (410, additive, PalFX mul
/// 356) is created before the shade (411, subtractive): the renderer draws
/// the later one behind (see the app's draw order test).
#[test]
#[ignore]
fn goku_ki_blast_glow_and_shade() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    let mut w = community(&goku, &sasuke, FighterSize::Normal);
    w.change_state(0, 400, None, None);
    let mut seen = false;
    for _ in 0..120 {
        run(&mut w, 1);
        let glow = w
            .players
            .iter()
            .position(|p| !p.removed && p.state_no == 410);
        let shade = w
            .players
            .iter()
            .position(|p| !p.removed && p.state_no == 411);
        if let (Some(g), Some(s)) = (glow, shade) {
            use crate::explod::Trans;
            assert!(g < s, "glow queued before the shade");
            assert_eq!(w.players[g].trans, Trans::Add);
            assert_eq!(w.players[s].trans, Trans::Sub);
            assert_eq!(w.drawn_palfx(g).mul, [356; 3]);
            assert_eq!(w.drawn_palfx(s).mul, [0, 256, 512]);
            seen = true;
        }
    }
    assert!(seen, "the ki blast helpers appeared");
}

/// Owner report 7 (the ki blast's explosion dark): on the hit, state 415
/// makes an additive glow (420, sprpriority 4) and a subtractive shade
/// (421, sprpriority 0): the glow is drawn over the shade, and the target
/// takes the HitDef's palfx (add -200, the burnt look) that rugen ignored.
#[test]
#[ignore]
fn goku_ki_blast_explosion() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    let mut w = community(&goku, &sasuke, FighterSize::Normal);
    w.change_state(0, 400, None, None);
    let (mut seen, mut burnt) = (false, false);
    for _ in 0..120 {
        run(&mut w, 1);
        let glow = w
            .players
            .iter()
            .position(|p| !p.removed && p.state_no == 420);
        let shade = w
            .players
            .iter()
            .position(|p| !p.removed && p.state_no == 421);
        if let (Some(g), Some(s)) = (glow, shade) {
            use crate::explod::Trans;
            assert_eq!(w.players[g].trans, Trans::AddAlpha);
            assert_eq!(w.players[s].trans, Trans::Sub);
            assert!(w.players[g].spr_priority > w.players[s].spr_priority);
            seen = true;
        }
        burnt |= w.players[1].palfx.active() && w.players[1].palfx.add == [-200; 3];
    }
    assert!(seen, "the explosion helpers appeared");
    assert!(burnt, "the HitDef palfx reached Sasuke");
}

/// Owner report 6 (Goku's B air attack punching forever): a HitDef armed
/// by `animelem = 2` hits once. The animation steps in the tick whose hit
/// starts the hitpause (Ikemen `acttmp`), so the trigger does not hold
/// again when the pause ends.
#[test]
fn animelem_hitdef_hits_once_per_element() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    w.players[0].pos[0] = -20.0;
    w.players[1].pos[0] = 20.0;
    // KFM's light punch: elem 3 has the Clsn1, so the hit lands the tick it is armed
    let text = "[Statedef 7600]\ntype = S\nmovetype = A\nphysics = S\nanim = 200\nctrl = 0\n\n\
        [State 7600, hit]\ntype = HitDef\ntrigger1 = animelem = 3\nattr = S, NA\ndamage = 10\n\
        animtype = light\nguardflag = MA\nhitflag = MAF\npausetime = 4,4\nground.hittime = 30\n\n\
        [State 7600, end]\ntype = ChangeState\ntrigger1 = AnimTime = 0\nvalue = 0\nctrl = 1\n";
    let d = w.data[0].with_states("compat", text).unwrap();
    w.data[0] = d;
    w.change_state(0, 7600, None, None);
    let life = w.players[1].life;
    run(&mut w, 40);
    assert_eq!(
        life - w.players[1].life,
        10,
        "one hit, not one per hitpause"
    );
}

/// Goku's B chain (300 -> 310 -> 320 -> 330 -> air B 610): 610 arms its
/// HitDef on `animelem = 2 || 4 || 6` and ends at AnimTime = 0. It used to
/// re-hit after every hitpause and float upward for as long as P2 was there.
#[test]
#[ignore]
fn goku_air_b_ends() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    let mut w = community(&goku, &sasuke, FighterSize::Normal);
    // walk in, then tap B every 4 ticks
    let press = |b: bool| Buttons {
        b,
        ..Default::default()
    };
    let fwd = Buttons {
        r: true,
        ..Default::default()
    };
    for _ in 0..45 {
        w.step(&[fwd, Buttons::default()]);
    }
    let (mut in_610, mut longest, mut reached) = (0, 0, false);
    for t in 0..600 {
        w.step(&[press(t % 4 == 0 && t < 160), Buttons::default()]);
        if w.players[0].state_no == 610 {
            reached = true;
            in_610 += 1;
            longest = longest.max(in_610);
        } else {
            in_610 = 0;
        }
    }
    assert!(reached, "the chain reached the air B");
    assert!(longest < 120, "610 lasted {longest} ticks");
    assert_eq!(w.players[0].state_no, 0, "back to standing");
}

/// Owner report 5 (Goku doubled during attacks): Goku's "Honda FX"
/// helpers (state 25185) have no `anim` in their statedef, so they start in
/// anim 0, his stance, and ChangeAnim to an action Goku.air lacks (31160).
/// rugen kept anim 0 and each drew an additive copy of Goku; in MUGEN the
/// helper has no valid animation then and draws nothing (no boxes either).
#[test]
fn helper_without_an_animation_draws_nothing() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    let text = format!(
        "{}{}",
        state_text(
            7700,
            "[State 7700, fx]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7701\nid = 93\n\n\
             [State 7700, ok]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7702\nid = 94\n"
        ),
        "[Statedef 7701]\ntype = S\nmovetype = I\nphysics = S\nctrl = 0\n\n\
         [State 7701, a]\ntype = ChangeAnim\ntrigger1 = time = 0\nvalue = 31160\n\n\
         [Statedef 7702]\ntype = S\nmovetype = I\nphysics = S\nctrl = 0\n\n\
         [State 7702, a]\ntype = ChangeAnim\ntrigger1 = time = 0\nvalue = 200\n",
    );
    let d = w.data[0].with_states("compat", &text).unwrap();
    w.data[0] = d;
    w.change_state(0, 7700, None, None);
    run(&mut w, 3);
    let find = |hid: i32| {
        w.players
            .iter()
            .position(|p| !p.removed && p.helper_id == hid)
            .unwrap_or_else(|| panic!("helper {hid}"))
    };
    let (fx, ok) = (find(93), find(94));
    assert!(
        w.players[fx].anim_none,
        "missing action: still no animation"
    );
    assert!(crate::collision::clsn_world(&w, fx, 2).is_empty());
    assert!(!w.players[ok].anim_none, "a valid ChangeAnim gives one");
    assert_eq!(w.players[ok].anim.action, 200);
}

/// Owner report 8 (Kaioken's red screen): the aura helper (PalFX red,
/// `ownpal`) makes a full-screen flash explod with `ownpal = 1`. MUGEN:
/// such an explod is "not affected by subsequent" PalFX, so it keeps the
/// creator's effect as it was when made (red); it was drawn white.
#[test]
fn ownpal_explod_keeps_its_creators_palfx() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    with_state(
        &mut w,
        7800,
        "[State 7800, red]\ntype = PalFX\ntrigger1 = time = 0\ntime = -1\nadd = 7,-200,-200\ncolor = 0\n\n\
         [State 7800, flash]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 1\nownpal = 1\n\
         postype = left\nscale = 999,999\nremovetime = -1\n\n\
         [State 7800, later]\ntype = PalFX\ntrigger1 = time = 2\ntime = -1\nadd = 0,0,0\n",
    );
    run(&mut w, 5);
    let e = explod_by_id(&w, 1);
    assert!(e.palfx.active());
    assert_eq!(
        e.palfx.add,
        [7, -200, -200],
        "the creator's effect at creation"
    );
    assert_eq!(
        w.players[0].palfx.add,
        [0, 0, 0],
        "the player's own moved on"
    );
}

/// Owner report 9 (Genki Dama does nothing): driven by its real inputs
/// with Sasuke idle, both forms run to the hit. Genki Dama (z, power 2000):
/// 1600 -> 15001 and the "mini genkidama" helper 15005 -> 15007 -> 15008
/// that binds and hits Sasuke. Super Genkidama: y held charges state 3000
/// (helper 3050 adds .007 to its fvar(2) a tick, full at 6.95, about 1000
/// ticks, then helper 3054 exists) and y again starts 3001.
#[test]
#[ignore]
fn goku_genki_dama_runs() {
    let Some(dir) = golden_dir() else { return };
    let sasuke = dir.join("G6_Sasuke_Rinnegan/G6_Sasuke_Rinnegan.def");
    let goku = dir.join("Goku/Goku.def");
    let key = |z: bool, y: bool| Buttons {
        z,
        y,
        ..Default::default()
    };
    // Genki Dama
    let mut w = community(&goku, &sasuke, FighterSize::Normal);
    w.players[0].power = w.players[0].power_max;
    let life = w.players[1].life;
    let mut states = Vec::new();
    for t in 0..600 {
        w.step(&[key(t == 0, false), Buttons::default()]);
        for p in w.players.iter().filter(|p| !p.removed) {
            if !states.contains(&p.state_no) {
                states.push(p.state_no);
            }
        }
    }
    for s in [1600, 15001, 15005, 15007, 15008] {
        assert!(states.contains(&s), "state {s} reached: {states:?}");
    }
    assert!(w.players[1].life < life, "Sasuke was hit");
    // Super Genkidama: hold y, release, press y again
    let mut w = community(&goku, &sasuke, FighterSize::Normal);
    let mut super_started = false;
    for t in 0..1400 {
        w.players[0].power = w.players[0].power_max;
        w.step(&[key(false, t < 1100 || t == 1140), Buttons::default()]);
        super_started |= w.players[0].state_no == 3001;
    }
    assert!(super_started, "the charged Genkidama started (3001)");
}

/// Owner report 10 (fighters near the stage ends facing different ways):
/// rugen auto-turned only a root with ctrl in states 0 / 11 / 20. Ikemen
/// (MUGEN) also turns at the end of the landing (52) and, once the round
/// is decided, without ctrl, so a fighter left with its back to the other
/// after a crossover or a corner KO turns around.
#[test]
fn fighters_turn_after_the_round_is_decided() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    // P1 has crossed over P2 near the right edge and faces the wall
    w.players[0].pos[0] = 140.0;
    w.players[1].pos[0] = 100.0;
    w.players[0].set_facing(1.0);
    w.players[1].set_facing(1.0);
    w.players[1].life = 1;
    // a hit with no ctrl afterwards ends the round
    let text = "[Statedef 7900]\ntype = S\nmovetype = I\nphysics = S\nanim = 0\nctrl = 0\n\n\
        [State 7900, stand]\ntype = ChangeState\ntrigger1 = time = 5\nvalue = 0\nctrl = 0\n";
    let d = w.data[0].with_states("compat", text).unwrap();
    w.data[0] = d;
    w.change_state(0, 7900, None, Some(false));
    w.players[1].life = 0;
    for _ in 0..240 {
        run(&mut w, 1);
    }
    assert!(w.round.round_state() > 2, "round decided");
    let (a, b) = (&w.players[0], &w.players[1]);
    assert!(
        (a.facing > 0.0) == (b.pos[0] > a.pos[0]),
        "P1 faces P2: facing {} at {} vs {}",
        a.facing,
        a.pos[0],
        b.pos[0]
    );
}

/// Owner report (round 2): "knockback hits an invisible wall". A fighter
/// sent flying from near the middle of a zooming HD stage goes on until a
/// visible screen edge (the other fighter a full zoomed-out screen away) or
/// the stage's `rightbound` stops it, and the camera follows: the screen's
/// edges reach `boundright` + MUGEN 1.1's zoom room + half a zoomed-out
/// screen (Ikemen GO `Camera.maxRight`), not `boundright` + half a zoom-1
/// screen, which stopped the camera, and so the fighter, 900 units early on
/// the Forest of Dead Trees.
#[test]
fn knockback_goes_far_and_the_camera_follows() {
    let Some(d) = kfm() else { return };
    // the owner's Forest of Dead Trees with his zoom_out 0.6
    let stage = Stage {
        width: 1280.0,
        height: 720.0,
        zoffset: 650.0,
        bound_left: -860.0,
        bound_right: 760.0,
        left_bound: -2000.0,
        right_bound: 1800.0,
        screen_left: 60.0,
        screen_right: 60.0,
        tension: 100.0,
        p1_start_x: -500.0,
        p2_start_x: 500.0,
        zoom_out: 0.6,
        zoom_in: 0.85,
        ..Stage::default()
    };
    let mut w = World::new(stage, 1);
    w.add_player(d.clone(), 0, 1);
    w.add_player(d, 1, 2);
    w.start_round();
    skip_intro(&mut w);
    let s = w.local_scale(1);
    // both near the middle
    w.players[0].pos[0] = -40.0 / s;
    w.players[1].pos[0] = 40.0 / s;
    // P2 flies backwards (a custom get-hit state: VelSet every tick)
    let text = "[Statedef 7950]\ntype = A\nmovetype = H\nphysics = N\nanim = 5030\nctrl = 0\n\n\
        [State 7950, fly]\ntype = VelSet\ntrigger1 = 1\nx = -14\ny = 0\n";
    let k = w.players[1].data;
    let d2 = w.data[k].with_states("compat", text).unwrap();
    w.data[k] = d2;
    w.change_state(1, 7950, None, Some(false));
    let start = w.players[1].pos[0] * s;
    let mut last = start;
    for t in 0..200 {
        run(&mut w, 1);
        let x = w.players[1].pos[0] * s;
        // never off the visible screen
        assert!(
            x <= w.screen_right() - w.stage.screen_right + 0.5,
            "tick {t}: P2 at {x} past the screen edge {}",
            w.screen_right()
        );
        last = x;
    }
    assert!(
        last > 1340.0 + 100.0,
        "P2 went from {start} to {last}: past the old wall at 1340"
    );
    // the camera reached boundright and pulled back: the fighter stops at
    // the visible screen edge, never at an invisible wall
    assert_eq!(
        w.cam_x, w.stage.bound_right,
        "the camera followed to its bound"
    );
    let edge = w.screen_right() - w.stage.screen_right;
    assert!(
        (last - edge).abs() < 1.0,
        "P2 stopped at {last}, the screen edge is at {edge}"
    );
    assert!(w.cam_zoom < 0.7, "pulled back: zoom {}", w.cam_zoom);
}

/// Both fighters walk to one end of `stage` and stay there: the camera's
/// centre stops at `boundleft` / `boundright` and the leading fighter at
/// the screen's edge (MUGEN: the camera inside its bounds, players inside
/// the screen), not out past the stage's art.
fn walk_to_both_ends(stage: Stage) {
    let Some(d) = kfm() else { return };
    let mut w = World::new(stage, 1);
    w.add_player(d.clone(), 0, 1);
    w.add_player(d, 1, 2);
    w.start_round();
    skip_intro(&mut w);
    for dir in [1.0f32, -1.0] {
        let b = Buttons {
            r: dir > 0.0,
            l: dir < 0.0,
            ..Default::default()
        };
        for _ in 0..1500 {
            w.step(&[b, b]);
        }
        let s = w.local_scale(0);
        let xs = [w.players[0].pos[0] * s, w.players[1].pos[0] * s];
        let st = &w.stage;
        if dir > 0.0 {
            let lead = xs[0].max(xs[1]);
            assert_eq!(w.cam_x, st.bound_right, "camera at boundright");
            let edge = w.screen_right() - st.screen_right;
            assert!((lead - edge).abs() < 1.0, "right: {lead} vs edge {edge}");
            assert!(lead < st.right_bound, "the screen stops it first");
        } else {
            let lead = xs[0].min(xs[1]);
            assert_eq!(w.cam_x, st.bound_left, "camera at boundleft");
            let edge = w.screen_left() + st.screen_left;
            assert!((lead - edge).abs() < 1.0, "left: {lead} vs edge {edge}");
            assert!(lead > st.left_bound, "the screen stops it first");
        }
    }
}

/// Owner report (round 3): an SD stage (the bundled training room, 320x240,
/// bounds -600..600) keeps fighters on screen at its ends.
#[test]
fn sd_stage_ends_hold_the_fighters() {
    walk_to_both_ends(Stage {
        bound_left: -600.0,
        bound_right: 600.0,
        left_bound: -1400.0,
        right_bound: 1400.0,
        zoom_out: 0.3,
        zoom_in: 0.85,
        ..Stage::default()
    });
}

/// Owner report (round 3): HD community stages (1280x720, bounds
/// -860..760, rightbound 1800, zoomout 0.65 / the owner's 0.6) let
/// fighters walk past the end of the art; they now stop at the screen's
/// edge with the camera at its bound.
#[test]
fn hd_stage_ends_hold_the_fighters() {
    walk_to_both_ends(Stage {
        width: 1280.0,
        height: 720.0,
        zoffset: 650.0,
        bound_left: -860.0,
        bound_right: 760.0,
        left_bound: -2000.0,
        right_bound: 1800.0,
        screen_left: 60.0,
        screen_right: 60.0,
        tension: 100.0,
        p1_start_x: -500.0,
        p2_start_x: 500.0,
        zoom_out: 0.6,
        zoom_in: 0.85,
        ..Stage::default()
    });
}

/// `RemapPal` recolours the fighter, its helpers without `ownpal` and its
/// explods; an unknown palette changes nothing; `remappal =` puts an own
/// explod whole in one palette. None of it moves the simulation.
#[test]
fn remappal_changes_colours_only() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    let body = |dest: &str| {
        format!(
            "[State 7900, h]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7901\nid = 91\n\n\
             [State 7900, own]\ntype = Helper\ntrigger1 = time = 0\nstateno = 7901\nid = 92\n\
             ownpal = 1\nremappal = 1, 3\n\n\
             [State 7900, e]\ntype = Explod\ntrigger1 = time = 0\nanim = 0\nid = 1\n\
             removetime = -1\nownpal = 1\nremappal = 1, 2\n\n\
             [State 7900, r]\ntype = RemapPal\ntrigger1 = 1\nsource = 1, 1\ndest = 1, {dest}\n"
        )
    };
    let start = |w: &mut World, dest: &str| {
        let text = state_text(7900, &body(dest)) + &state_text(7901, "");
        let mut d = (*w.data[0].with_states("compat", &text).unwrap()).clone();
        let first = d.sff.palettes.len();
        for n in 1..=3u16 {
            d.sff.palettes.push(vec![[n as u8; 4]; 256]);
            d.sff
                .palette_keys
                .insert((1, n), first + usize::from(n) - 1);
        }
        w.data[0] = std::sync::Arc::new(d);
        w.change_state(0, 7900, None, None);
        first
    };
    let mut other = w.clone();
    let first = start(&mut w, "2 + random % 1");
    run(&mut w, 3);
    assert_eq!(w.drawn_palmap(0).get(first), first + 1, "1,1 drawn as 1,2");
    assert_eq!(w.drawn_palmap(0).get(first + 2), first + 2, "others alone");
    let helper = |w: &World, id: i32| {
        w.players
            .iter()
            .position(|p| !p.removed && p.helper_index > 0 && p.helper_id == id)
            .unwrap()
    };
    assert_eq!(w.drawn_palmap(helper(&w, 91)).get(first), first + 1);
    assert_eq!(w.drawn_palmap(helper(&w, 92)).get(0), first + 2);
    assert_eq!(explod_by_id(&w, 1).palmap.get(0), first + 1);

    // a palette it lacks: no change, and the same match either way
    start(&mut other, "77");
    run(&mut other, 3);
    assert_eq!(other.drawn_palmap(0).get(first), first);
    assert_eq!(other.checksum(), w.checksum());
}

/// Different fighters both start in their first colour; the same one picked
/// twice never wears one colour unless both asked for it.
#[test]
fn colours_tell_a_mirror_match_apart() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    for data in &mut w.data {
        let mut d = (**data).clone();
        for n in 1..=4u16 {
            d.sff.push_palette((1, n), vec![[n as u8; 4]; 256]);
        }
        *data = std::sync::Arc::new(d);
    }
    let mut wear = |a: u8, b: u8| {
        w.set_colours([[a, 0, 0, 0], [b, 0, 0, 0]]);
        [w.players[0].pal_no, w.players[1].pal_no]
    };
    assert_eq!(wear(0, 0), [1, 2]);
    assert_eq!(wear(2, 0), [2, 1]);
    assert_eq!(wear(0, 1), [2, 1]);
    assert_eq!(wear(3, 3), [3, 3], "both asked for it");
    assert_eq!(wear(99, 4), [1, 4], "a colour it lacks");
    let first = w.data[1].sff.palette_keys[&(1, 1)];
    let fourth = w.data[1].sff.palette_keys[&(1, 4)];
    assert_eq!(w.drawn_palmap(1).get(first), fourth);
    let mut d = (*w.data[1]).clone();
    d.name = "someone else".into();
    w.data[1] = std::sync::Arc::new(d);
    w.set_colours(Default::default());
    assert_eq!([w.players[0].pal_no, w.players[1].pal_no], [1, 1]);
}

/// An intro waiting for something that never comes (Juuzou's, under FIGHTER
/// SIZE) gives way to the fight instead of locking the match.
#[test]
fn stuck_intro_gives_way_to_the_fight() {
    let Some(d) = kfm() else { return };
    let body = "[State 190, i]\ntype = AssertSpecial\ntrigger1 = 1\nflag = Intro\n";
    // KFM's intro starts here (state 0 sends him to 191 before the round)
    let text = state_text(191, body);
    let stuck = d.with_states("compat", &text).expect("compiles");
    let mut w = World::new(Stage::default(), 1);
    w.add_player(stuck, 0, 1);
    w.add_player(d, 1, 2);
    w.start_round();
    w.change_state(0, 191, None, Some(false));
    run(&mut w, 25 * 60);
    assert_eq!(w.round.round_state(), 1, "still inside the limit");
    run(&mut w, 10 * 60);
    assert_eq!(w.round.round_state(), 2);
    assert!(w.players[0].ctrl && w.players[0].state_no != 191);
}

/// Owner report: "when the round changes there is no ROUND n and then FIGHT,
/// and they do not start centred". The camera stayed where the last round
/// ended, and FIGHT came half a second after ROUND 2.
#[test]
fn a_new_round_starts_centred_and_gives_its_name_time() {
    // (camera, ticks from ROUND 2 to FIGHT)
    let second = |ready: bool| {
        let mut w = kfm_world(FighterSize::None)?;
        w.combat.round_ready = ready;
        // the round ends by the right edge of the stage
        let edge = w.stage.bound_right + 100.0;
        w.players[0].pos[0] = edge - 60.0;
        w.players[1].pos[0] = edge;
        run(&mut w, 5);
        assert!(w.cam_x > 50.0, "{}", w.cam_x);
        w.players[1].life = 0;
        let mut guard = 0;
        while w.round.round_no == 1 && guard < 2000 {
            run(&mut w, 1);
            guard += 1;
        }
        assert_eq!(w.round.round_no, 2);
        let cam = w.cam_x;
        let mut ticks = 0;
        while !w.events.iter().any(|e| matches!(e, Event::Fight)) && ticks < 500 {
            run(&mut w, 1);
            ticks += 1;
        }
        Some((cam, ticks))
    };
    let (Some(new), Some(old)) = (second(true), second(false)) else {
        return;
    };
    assert_eq!(new.0, 0.0);
    assert!((70..=80).contains(&new.1), "{}", new.1);
    // online and older recordings: as they were
    assert!(old.0 > 1.0, "{}", old.0);
    assert!((25..=35).contains(&old.1), "{}", old.1);
}

/// Owner report (Akainu's ultimate passes the opponent by): it flies off
/// the screen with `ScreenBound`, waits for `BackEdgeBodyDist` to say it is
/// out, and comes back hitting. A camera that follows it takes the edge
/// along: without `movecamera` it must stay with the opponent.
#[test]
fn a_fighter_off_the_screen_does_not_take_the_camera() {
    let away = |movecamera: &str| {
        let mut w = kfm_world(FighterSize::None)?;
        (w.stage.bound_left, w.stage.bound_right) = (-400.0, 400.0);
        w.stage.zoom_out = 0.6;
        run(&mut w, 60);
        let still = w.cam_zoom;
        let body = format!(
            "[State 7200, out]\ntype = ScreenBound\ntrigger1 = 1\nvalue = 0\n{movecamera}\n\n\
             [State 7200, go]\ntype = PosAdd\ntrigger1 = 1\nx = -6\n"
        );
        with_state(&mut w, 7200, &body);
        run(&mut w, 40);
        Some((still - w.cam_zoom, w.players[0].pos[0] - w.screen_left()))
    };
    let Some((pulled, inside)) = away("") else {
        return;
    };
    assert!(pulled < 0.02, "it pulled the camera back: {pulled}");
    assert!(inside < -20.0, "still on screen: {inside}");
    let (pulled, inside) = away("movecamera = 1,1").unwrap_or_default();
    assert!(
        pulled > 0.02 && inside > -20.0,
        "not followed: {pulled} {inside}"
    );
}

/// Neferpitou, Kuwabara, Sanemi and Mitsuri: the move freezes the opponent
/// with a Pause and hits it in there. The hit landed (`movehit`), and was
/// forgotten: no damage and no reaction.
#[test]
fn a_hit_on_an_opponent_frozen_by_a_pause_counts() {
    for freeze in ["Pause", "SuperPause"] {
        let Some(mut w) = kfm_world(FighterSize::None) else {
            return;
        };
        w.players[1].pos[0] = w.players[0].pos[0] + 40.0;
        let life = w.players[1].life;
        let body = format!(
            "[State 7300, a]\ntype = ChangeAnim\ntrigger1 = time = 0\nvalue = 200\n\n\
             [State 7300, freeze]\ntype = {freeze}\ntrigger1 = time = 0\ntime = 30\nmovetime = 30\n\n\
             [State 7300, mt]\ntype = StateTypeSet\ntrigger1 = 1\nmovetype = A\n\n\
             [State 7300, hit]\ntype = HitDef\ntrigger1 = !movecontact\nattr = S, HA\n\
             damage = 100\nhitflag = MAF\npausetime = 2, 8\nground.velocity = -4\nground.hittime = 12\n"
        );
        with_state(&mut w, 7300, &body);
        run(&mut w, 60);
        assert_eq!(life - w.players[1].life, 100, "{freeze}");
    }
}

/// All Might, Gohan Beast: a ChangeAnim to an action the AIR lacks made the
/// fighter vanish, without boxes, until the end of the move. It keeps the
/// animation it had.
#[test]
fn a_missing_action_keeps_the_fighter_in_its_animation() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    with_state(
        &mut w,
        7400,
        "[State 7400, a]\ntype = ChangeAnim\ntrigger1 = time = 0\nvalue = 31160\n",
    );
    run(&mut w, 3);
    assert!(!w.players[0].anim_none);
    assert_eq!(w.players[0].anim.action, 0);
    assert!(!crate::collision::clsn_world(&w, 0, 2).is_empty());
}

/// Ushiwakamaru, Takizawa: the last blow of the move throws an opponent held
/// by a TargetBind of 999. It hung in the air until the time ran out.
#[test]
fn a_new_hit_ends_the_grab() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    w.players[1].pos[0] = w.players[0].pos[0] + 40.0;
    let hit = |n: i32, t: i32, vel: &str| {
        format!(
            "[State 7500, hit]\ntype = HitDef\ntrigger1 = time = {t}\nattr = S, HA\nid = {n}\n\
             damage = 10\nhitflag = MAFD\npausetime = 0, 6\nground.velocity = {vel}\n\
             ground.hittime = 12\nair.velocity = {vel}\nfall = {}\n\n",
            (n > 1) as i32
        )
    };
    let body = format!(
        "[State 7500, a]\ntype = ChangeAnim\ntrigger1 = 1\nvalue = 200\nelem = 3\n\n\
         [State 7500, mt]\ntype = StateTypeSet\ntrigger1 = 1\nmovetype = A\n\n\
         [State 7500, hold]\ntype = TargetBind\ntrigger1 = time = 5\ntime = 999\npos = 40, -20\n\n{}{}",
        hit(1, 1, "-1"),
        hit(2, 12, "-5,-3"),
    );
    with_state(&mut w, 7500, &body);
    run(&mut w, 10);
    assert!(w.players[1].bind.is_some_and(|b| b.grab), "held");
    let held = w.players[1].pos;
    run(&mut w, 30);
    assert!(w.players[1].bind.is_none(), "let go");
    assert_ne!(w.players[1].pos, held, "and thrown");
}

/// Shao Kahn's throw gives the opponent back in state 5090, which nobody
/// defines: it stood frozen until another hit.
#[test]
fn a_throw_into_a_missing_state_still_lets_go() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    w.players[1].move_type = rugen_cns::state::MoveType::H;
    w.self_state(1, 5999, None, Some(false));
    run(&mut w, 1);
    let no = w.players[1].state_no;
    assert!((5050..=5120).contains(&no), "it falls: {no}");
}

/// Minato's super 1: he grabs for one tick as he jumps. The opponent takes
/// his speed and rises with him; it kept its own and flew the other way,
/// out of reach of the blow.
#[test]
fn the_held_opponent_takes_the_speed_of_the_holder() {
    let Some(mut w) = kfm_world(FighterSize::None) else {
        return;
    };
    w.self_state(1, 5050, None, Some(false));
    w.players[1].pos[1] = -60.0;
    run(&mut w, 1);
    let id = w.players[1].id;
    w.players[0].targets = vec![id];
    w.players[1].vel = [4.0, 0.0];
    let mine = w.players[0].id;
    w.players[1].ghv.targeted_by.push((mine, 15));
    with_state(
        &mut w,
        7600,
        "[State 7600, go]\ntype = VelSet\ntrigger1 = 1\nx = 3\ny = -10\n\n\
         [State 7600, hold]\ntype = TargetBind\ntrigger1 = time = 0\npos = 90, -30\n",
    );
    w.step(&[Buttons::default(), Buttons::default()]);
    let (a, b) = (&w.players[0], &w.players[1]);
    assert_eq!(a.facing, -b.facing);
    // (the get-hit states slow it a little in the same tick)
    assert!((-3.0..-2.0).contains(&b.vel[0]), "{:?}", b.vel);
    assert!(b.vel[1] < -9.0, "{:?}", b.vel);
    assert!((b.pos[0] - a.pos[0] - 90.0).abs() < 0.01);
}

/// `zoffsetlink`: the floor is where the element with that id starts. And a
/// view wider than its author's stops where the picture does.
#[test]
fn a_stage_keeps_its_floor_and_its_ends() {
    let text = "[Camera]\nboundleft = -200\nboundright = 200\nzoomout = 0.8\n\
                [StageInfo]\nzoffset = -35\nzoffsetlink = 5\n\
                [BGdef]\n[BG sky]\ntype = normal\nstart = 0, 90\n\
                [BG swamp]\ntype = normal\nstart = 0, 260\nid = 5\n\
                [BG logs]\ntype = normal\nstart = 0, 10\nid = 5\n";
    let def = rugen_formats::def::Def::parse(text);
    let mut stage = Stage::from_def(&def);
    assert_eq!(stage.zoffset, 225.0);
    (stage.zoom_out, stage.zoom_in) = (0.6, 0.7);
    let mut w = World::new(stage, 1);
    assert_eq!(w.picture_ends(), Some((-400.0, 400.0)));
    let wide = crate::view::View {
        x: -200.0,
        y: 0.0,
        zoom: 0.7,
    };
    let held = w.held_view(wide);
    let left = held.x - 160.0 / held.zoom;
    assert!((left + 400.0).abs() < 0.01, "{held:?}");
    // a screen is all there is: no wider than that
    (w.stage.bound_left, w.stage.bound_right) = (0.0, 0.0);
    w.stage.sight = Some(1.0);
    let held = w.held_view(wide);
    assert_eq!((held.x, held.zoom), (0.0, 1.0));
    assert_eq!(w.zoom_out_limit(), 1.0);
}

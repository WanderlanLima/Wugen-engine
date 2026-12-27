//! `skills a.def|a.rgc ...`: the moves an arena's buttons do, by fighter.
fn main() {
    for p in std::env::args().skip(1) {
        let d = match rugen_sim::CharData::load(std::path::Path::new(&p)) {
            Ok(d) => d,
            Err(e) => {
                println!("{p}: {e}");
                continue;
            }
        };
        println!("== {}", d.name);
        for (k, s) in rugen_sim::skills::read(&d).iter().enumerate() {
            match s {
                Some(s) => println!("{k} {:24} {:5} power {}", s.command, s.state, s.power),
                None => println!("{k} -"),
            }
        }
        if std::env::var_os("ALL").is_some() {
            for c in d.states.get(&-1).iter().flat_map(|s| &s.ctrls) {
                println!(
                    "{:?} | all {:?} | {:?}",
                    c.op,
                    c.triggerall,
                    c.triggers.first()
                );
            }
        }
    }
}

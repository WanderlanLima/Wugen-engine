//! The `rugen` executable: the game is the `rugen_app` library
//! (`src/main.rs`), so that Android can load the same code from its activity.

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[path = "../glibc_compat.rs"]
mod glibc_compat;

fn main() -> anyhow::Result<()> {
    rugen_app::run(std::env::args().skip(1).collect())
}

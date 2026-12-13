//! Links the system's jemalloc when pkg-config finds one, so that the whole
//! process, GTK included, allocates with it rather than glibc's malloc, whose
//! per-thread arenas hold on to the memory of decoded pages once freed.
//! `BOOKWALL_JEMALLOC=0` keeps glibc's malloc.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(system_jemalloc)");
    println!("cargo::rerun-if-env-changed=BOOKWALL_JEMALLOC");
    if std::env::var("BOOKWALL_JEMALLOC").is_ok_and(|value| value == "0") {
        return;
    }
    if pkg_config::probe_library("jemalloc").is_ok() {
        println!("cargo::rustc-cfg=system_jemalloc");
    }
}

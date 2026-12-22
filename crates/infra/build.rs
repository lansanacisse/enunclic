fn main() {
    // Une nouvelle migration doit forcer la recompilation.
    println!("cargo:rerun-if-changed=../../migrations");
}

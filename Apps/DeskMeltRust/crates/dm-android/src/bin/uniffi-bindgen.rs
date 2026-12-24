//! Writes the Kotlin bindings: `cargo run --features bindgen --bin uniffi-bindgen -- generate --library <lib> ...`.

fn main() {
    uniffi::uniffi_bindgen_main()
}

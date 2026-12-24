//! What the browser takes from a provider's list of models, for a real answer:
//! `cargo run -p pw-core --example assistant_models <provider> < answer.json`

use std::io::Read;

fn main() {
    let provider = std::env::args().nth(1).unwrap_or_default();
    let mut answer = Vec::new();
    std::io::stdin().read_to_end(&mut answer).expect("stdin");
    let models = pw_core::assistant_models::read(&provider, &answer);
    println!("{}", serde_json::to_string(&models).expect("serializes"));
}

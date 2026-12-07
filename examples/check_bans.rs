//! Live smoke test for the ban lookup:
//!
//! ```text
//! cargo run --example check_bans -- <profile-id> [<profile-id>...]
//! ```
//!
//! Uses `STATSCC_API_KEY` if set.

use r6fixer::bans::statscc::{Client, DEFAULT_WORKERS, check_all};

fn main() {
    let ids: Vec<String> = std::env::args().skip(1).collect();
    if ids.is_empty() {
        eprintln!("usage: check_bans <profile-id> [<profile-id>...]");
        std::process::exit(2);
    }
    let client = Client::new(std::env::var("STATSCC_API_KEY").ok());
    let reports = check_all(&client, &ids, DEFAULT_WORKERS, &|_| {});
    for id in &ids {
        let report = &reports[id];
        println!("{id}  {:<24} {}", report.status.label(), report.username.as_deref().unwrap_or("-"));
        if let r6fixer::bans::BanStatus::Failed(why) = &report.status {
            println!("    {why}");
        }
    }
}

//! Power plan.

use super::run::run_default;
use crate::Log;

const ULTIMATE_PERFORMANCE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
const HIGH_PERFORMANCE: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

const TIMEOUT_SETTINGS: [(&str, &str); 6] = [
    ("monitor-timeout-ac", "0"),
    ("monitor-timeout-dc", "0"),
    ("standby-timeout-ac", "0"),
    ("standby-timeout-dc", "0"),
    ("hibernate-timeout-ac", "0"),
    ("hibernate-timeout-dc", "0"),
];

/// Activate Ultimate (falling back to High) Performance and disable sleep/hibernate timeouts.
pub fn set_high_performance(log: Log) -> String {
    let mut selected = false;
    for guid in [ULTIMATE_PERFORMANCE, HIGH_PERFORMANCE] {
        let (ok, output) = run_default("powercfg", &["/S", guid]);
        if ok {
            selected = true;
            break;
        }
        if !output.is_empty() {
            log(&output);
        }
    }

    let mut applied = 0;
    for (setting, value) in TIMEOUT_SETTINGS {
        let (ok, output) = run_default("powercfg", &["/X", setting, value]);
        applied += usize::from(ok);
        if !output.is_empty() {
            log(&output);
        }
    }

    if selected {
        format!("Power plan set and {applied}/{} timeout commands applied", TIMEOUT_SETTINGS.len())
    } else {
        "Could not set High/Ultimate Performance power plan".into()
    }
}

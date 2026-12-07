//! Network tuning: Cloudflare DNS, interface metrics and TCP stack settings.

use std::time::Duration;

use super::admin::is_admin;
use super::run::{powershell, run_default};
use crate::Log;

pub const CLOUDFLARE_DNS_IPV4: [&str; 2] = ["1.1.1.1", "1.0.0.1"];
pub const CLOUDFLARE_DNS_IPV6: [&str; 2] = ["2606:4700:4700::1111", "2606:4700:4700::1001"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NetworkMode {
    #[default]
    Latency,
    Throughput,
}

impl NetworkMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Latency => "Latency + Stability (Ping-First)",
            Self::Throughput => "Throughput + Downloads",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub alias: String,
    pub medium: String,
}

/// Physical Ethernet/Wi-Fi adapters that are up (virtual, VPN and Bluetooth ones excluded).
pub fn active_adapters() -> Vec<Adapter> {
    let script = "$adapters = Get-NetAdapter -IncludeHidden -ErrorAction SilentlyContinue | \
        Where-Object { $_.Status -eq 'Up' -and $_.HardwareInterface -eq $true -and \
        $_.InterfaceDescription -notmatch 'Hyper-V|VMware|VirtualBox|Loopback|Bluetooth|TAP|TUN|VPN|Npcap' }; \
        if (-not $adapters) { \
        $adapters = Get-NetAdapter -ErrorAction SilentlyContinue | \
        Where-Object { $_.Status -eq 'Up' -and ($_.Name -match 'Wi[- ]?Fi|Ethernet') } \
        }; \
        $adapters | ForEach-Object { \"$($_.Name)|$($_.NdisPhysicalMedium)\" }";
    let (ok, output) = powershell(script, Duration::from_secs(35));
    if !ok {
        return Vec::new();
    }
    parse_adapters(&output)
}

pub fn parse_adapters(output: &str) -> Vec<Adapter> {
    let mut adapters: Vec<Adapter> = Vec::new();
    for row in output.lines().map(str::trim).filter(|r| !r.is_empty()) {
        let lower = row.to_lowercase();
        if lower.starts_with("name") || lower.starts_with("----") {
            continue;
        }
        let (name, medium) = row.split_once('|').unwrap_or((row, "Unknown"));
        let (name, medium) = (name.trim(), medium.trim());
        if adapters.iter().any(|a| a.alias == name) {
            continue;
        }
        adapters.push(Adapter {
            alias: name.to_string(),
            medium: if medium.is_empty() { "Unknown".into() } else { medium.to_string() },
        });
    }
    adapters
}

/// Lower metric = preferred route. Wired beats Wi-Fi; throughput mode relaxes both.
pub fn adapter_metric(mode: NetworkMode, medium: &str, alias: &str) -> u32 {
    let signal = format!("{medium} {alias}").to_lowercase();
    let is_wifi = ["802_11", "wireless", "wi-fi", "wifi", "wlan"].iter().any(|m| signal.contains(m));
    match (mode, is_wifi) {
        (NetworkMode::Throughput, true) => 25,
        (NetworkMode::Throughput, false) => 15,
        (NetworkMode::Latency, true) => 20,
        (NetworkMode::Latency, false) => 10,
    }
}

/// The `netsh` commands applied system-wide, as argument lists.
pub fn global_commands(mode: NetworkMode) -> Vec<Vec<&'static str>> {
    let congestion = match mode {
        NetworkMode::Latency => "congestionprovider=ctcp",
        NetworkMode::Throughput => "congestionprovider=cubic",
    };
    vec![
        vec!["int", "tcp", "set", "heuristics", "disabled"],
        vec!["int", "tcp", "set", "global", "rss=enabled"],
        vec!["int", "tcp", "set", "global", "rsc=disabled"],
        vec!["int", "tcp", "set", "global", "timestamps=disabled"],
        vec!["int", "tcp", "set", "global", "nonsackrttresiliency=disabled"],
        vec!["int", "ip", "set", "global", "taskoffload=enabled"],
        vec!["int", "tcp", "set", "global", "autotuninglevel=normal"],
        vec!["int", "tcp", "set", "global", "ecncapability=enabled"],
        vec!["int", "tcp", "set", "supplemental", "internet", congestion],
    ]
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

fn dns_script(alias: &str) -> String {
    let [v4a, v4b] = CLOUDFLARE_DNS_IPV4;
    let [v6a, v6b] = CLOUDFLARE_DNS_IPV6;
    format!(
        "$ErrorActionPreference='Stop';$alias='{alias}';\
         $dnsCombined=@('{v4a}','{v4b}','{v6a}','{v6b}');$dnsIpv4=@('{v4a}','{v4b}');\
         try {{ Set-DnsClientServerAddress -InterfaceAlias $alias -ServerAddresses $dnsCombined -ErrorAction Stop }} \
         catch {{ Set-DnsClientServerAddress -InterfaceAlias $alias -ServerAddresses $dnsIpv4 -ErrorAction Stop }}",
        alias = ps_quote(alias),
    )
}

fn metric_script(alias: &str, metric: u32) -> String {
    format!(
        "$ErrorActionPreference='Stop';$alias='{alias}';$metric={metric};\
         Set-NetIPInterface -InterfaceAlias $alias -AddressFamily IPv4 -AutomaticMetric Disabled -InterfaceMetric $metric;\
         try {{ Set-NetIPInterface -InterfaceAlias $alias -AddressFamily IPv6 -AutomaticMetric Disabled -InterfaceMetric $metric -ErrorAction Stop }} catch {{ }};\
         try {{ Set-DnsClient -InterfaceAlias $alias -RegisterThisConnectionsAddress $true -UseSuffixWhenRegistering $false -ErrorAction Stop }} catch {{ }}",
        alias = ps_quote(alias),
    )
}

fn power_script(alias: &str) -> String {
    format!(
        "$alias='{alias}';\
         if (Get-Command Disable-NetAdapterPowerManagement -ErrorAction SilentlyContinue) {{ \
         try {{ Disable-NetAdapterPowerManagement -Name $alias -NoRestart -ErrorAction Stop }} catch {{ }} }}",
        alias = ps_quote(alias),
    )
}

/// Per-adapter tuning. Returns `(operations_succeeded, operations_attempted)`.
fn tune_adapters(adapters: &[Adapter], mode: NetworkMode, log: Log) -> (usize, usize) {
    let (mut success, mut total) = (0, 0);
    let mut step = |ok: bool, output: &str, failure: String| {
        total += 1;
        success += usize::from(ok);
        if !ok && !failure.is_empty() {
            log(&failure);
        }
        if !output.is_empty() {
            log(output);
        }
    };

    for adapter in adapters {
        let alias = &adapter.alias;
        let metric = adapter_metric(mode, &adapter.medium, alias);

        let (dns_ok, out) = powershell(&dns_script(alias), Duration::from_secs(35));
        step(dns_ok, &out, format!("DNS command failed on {alias}"));

        let (ok, out) = powershell(&metric_script(alias, metric), Duration::from_secs(40));
        step(ok, &out, format!("Metric/registration command failed on {alias}"));

        let (ok, out) = powershell(&power_script(alias), Duration::from_secs(35));
        step(ok, &out, format!("Power-management tuning failed on {alias}"));

        if dns_ok {
            log(&format!("{alias}: DNS {}/{}, metric {metric}", CLOUDFLARE_DNS_IPV4[0], CLOUDFLARE_DNS_IPV4[1]));
        }
    }

    let (flush_ok, flush_out) = run_default("ipconfig", &["/flushdns"]);
    if !flush_out.is_empty() {
        log(&flush_out);
    }
    if !flush_ok {
        log("DNS cache flush failed");
    }
    let (ok, out) = powershell("Clear-DnsClientCache", Duration::from_secs(20));
    step(ok, &out, String::new());

    (success, total)
}

pub fn apply(mode: NetworkMode, log: Log) -> String {
    if !is_admin() {
        return "Admin rights are required for network tweaks. Relaunch as Administrator.".into();
    }
    let adapters = active_adapters();
    if adapters.is_empty() {
        return "No active physical Ethernet/Wi-Fi adapters were detected".into();
    }
    let names: Vec<String> = adapters.iter().map(|a| format!("{} ({})", a.alias, a.medium)).collect();
    log(&format!("Active network adapters: {}", names.join(", ")));

    let commands = global_commands(mode);
    let mut applied = 0;
    for args in &commands {
        let (ok, output) = run_default("netsh", args);
        applied += usize::from(ok);
        if !ok {
            log(&format!("Command failed: netsh {}", args.join(" ")));
        }
        if !output.is_empty() {
            log(&output);
        }
    }

    let (adapter_ok, adapter_total) = tune_adapters(&adapters, mode, log);
    format!(
        "Applied {applied}/{} network commands for mode: {}; adapter tuning applied in {adapter_ok}/{adapter_total} operations",
        commands.len(),
        mode.label()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adapter_listing_and_dedupes() {
        let out =
            "Name|NdisPhysicalMedium\n-----\nEthernet|802.3\nWi-Fi|Native802_11\nEthernet|802.3\nOddOne\nBlank|\n";
        let adapters = parse_adapters(out);
        let aliases: Vec<_> = adapters.iter().map(|a| a.alias.as_str()).collect();
        assert_eq!(aliases, ["Ethernet", "Wi-Fi", "OddOne", "Blank"]);
        assert_eq!(adapters[2].medium, "Unknown");
        assert_eq!(adapters[3].medium, "Unknown");
    }

    #[test]
    fn metrics_prefer_wired_and_relax_for_throughput() {
        use NetworkMode::*;
        assert_eq!(adapter_metric(Latency, "802.3", "Ethernet"), 10);
        assert_eq!(adapter_metric(Latency, "Native802_11", "Wi-Fi"), 20);
        assert_eq!(adapter_metric(Throughput, "802.3", "Ethernet"), 15);
        assert_eq!(adapter_metric(Throughput, "Unknown", "WLAN 2"), 25);
    }

    #[test]
    fn modes_differ_only_in_the_congestion_provider() {
        let latency = global_commands(NetworkMode::Latency);
        let throughput = global_commands(NetworkMode::Throughput);
        assert_eq!(latency.len(), 9);
        let differing: Vec<_> = latency.iter().zip(&throughput).filter(|(a, b)| a != b).collect();
        assert_eq!(differing.len(), 1);
        assert_eq!(differing[0].0.last(), Some(&"congestionprovider=ctcp"));
        assert_eq!(differing[0].1.last(), Some(&"congestionprovider=cubic"));
    }

    #[test]
    fn adapter_names_are_quoted_for_powershell() {
        assert!(dns_script("Bob's NIC").contains("$alias='Bob''s NIC'"));
        assert!(metric_script("x", 20).contains("$metric=20"));
    }
}

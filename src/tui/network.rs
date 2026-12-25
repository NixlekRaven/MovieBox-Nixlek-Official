//! Lightweight network telemetry for the terminal UI.
//! Reads local interface counters and periodically resolves the public connection's ISP name.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct NetworkSnapshot {
    pub adapter: String,
    pub received_bytes_per_sec: u64,
    pub sent_bytes_per_sec: u64,
    pub latency_ms: Option<u128>,
    pub connected: bool,
    pub available: bool,
    pub checked: bool,
    pub isp_name: Option<String>,
}

#[derive(Debug, Default)]
pub struct NetworkMonitor {
    previous: Option<(u64, u64, Instant)>,
    isp_name: Option<String>,
    last_isp_check: Option<Instant>,
}

impl NetworkMonitor {
    async fn refresh_isp_name(&mut self) {
        const REFRESH_INTERVAL: Duration = Duration::from_secs(600);
        if self
            .last_isp_check
            .is_some_and(|last| last.elapsed() < REFRESH_INTERVAL)
        {
            return;
        }
        self.last_isp_check = Some(Instant::now());
        if let Some(name) = lookup_isp_name().await {
            self.isp_name = Some(name);
        }
    }

    pub async fn sample(&mut self) -> NetworkSnapshot {
        self.refresh_isp_name().await;
        let isp_name = self.isp_name.clone();
        let Some((adapter, received, sent)) = read_interface_counters().await else {
            // Do not turn a transient telemetry read failure into a fake zero
            // counter baseline; that would create a huge rate spike on recovery.
            self.previous = None;
            let latency_ms = probe_latency().await;
            return NetworkSnapshot {
                latency_ms,
                connected: latency_ms.is_some(),
                available: false,
                checked: true,
                isp_name,
                ..NetworkSnapshot::default()
            };
        };
        let now = Instant::now();
        let (rx_rate, tx_rate) = if let Some((old_rx, old_tx, old_at)) = self.previous {
            let elapsed = now.duration_since(old_at).as_secs_f64().max(0.001);
            (
                received.saturating_sub(old_rx) as f64 / elapsed,
                sent.saturating_sub(old_tx) as f64 / elapsed,
            )
        } else {
            (0.0, 0.0)
        };
        self.previous = Some((received, sent, now));
        let latency_ms = probe_latency().await;
        let available = !adapter.is_empty();
        NetworkSnapshot {
            adapter,
            received_bytes_per_sec: rx_rate.max(0.0) as u64,
            sent_bytes_per_sec: tx_rate.max(0.0) as u64,
            latency_ms,
            connected: latency_ms.is_some(),
            available,
            checked: true,
            isp_name,
        }
    }
}

async fn lookup_isp_name() -> Option<String> {
    let response = tokio::time::timeout(
        Duration::from_secs(4),
        reqwest::get("https://ipwho.is/"),
    )
    .await
    .ok()?
    .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = tokio::time::timeout(Duration::from_secs(4), response.bytes())
        .await
        .ok()?
        .ok()?;
    if body.len() > 64 * 1024 {
        return None;
    }
    parse_isp_name(&body)
}

fn parse_isp_name(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    if value.get("success").and_then(serde_json::Value::as_bool) == Some(false) {
        return None;
    }
    value
        .pointer("/connection/isp")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

#[cfg(target_os = "windows")]
async fn read_interface_counters() -> Option<(String, u64, u64)> {
    let script = "$a=Get-NetAdapter | Where-Object {$_.Status -eq 'Up'} | Select-Object -First 1; if ($null -ne $a) {$s=Get-NetAdapterStatistics -Name $a.Name; [pscustomobject]@{Name=$a.Name;Rx=[int64]$s.ReceivedBytes;Tx=[int64]$s.SentBytes} | ConvertTo-Json -Compress}";
    let output = tokio::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    Some((
        value.get("Name")?.as_str()?.to_string(),
        value.get("Rx")?.as_u64()?,
        value.get("Tx")?.as_u64()?,
    ))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
async fn read_interface_counters() -> Option<(String, u64, u64)> {
    let text = tokio::fs::read_to_string("/proc/net/dev").await.ok()?;
    let mut rx = 0_u64;
    let mut tx = 0_u64;
    let mut names = Vec::new();
    for line in text.lines().skip(2) {
        let (name, values) = line.split_once(':')?;
        let name = name.trim();
        if name == "lo" {
            continue;
        }
        let values: Vec<u64> = values
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if values.len() < 9 {
            continue;
        }
        rx = rx.saturating_add(values[0]);
        tx = tx.saturating_add(values[8]);
        names.push(name.to_string());
    }
    Some((names.join(", "), rx, tx))
}

#[cfg(target_os = "macos")]
async fn read_interface_counters() -> Option<(String, u64, u64)> {
    use tokio::process::Command;

    // Prefer the interface used by the default route (usually en0 or en1).
    let route = Command::new("route")
        .args(["-n", "get", "default"])
        .output()
        .await
        .ok()?;
    let route_text = String::from_utf8_lossy(&route.stdout);
    let preferred = route_text
        .lines()
        .find_map(|line| line.trim().strip_prefix("interface:").map(str::trim))
        .filter(|name| !name.is_empty())
        .map(str::to_owned);

    let interfaces = if let Some(name) = preferred {
        vec![name]
    } else {
        let output = Command::new("ifconfig").arg("-l").output().await.ok()?;
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .filter(|name| {
                !matches!(
                    *name,
                    "lo0" | "awdl0" | "llw0" | "bridge0" | "gif0" | "stf0"
                ) && !name.starts_with("utun")
                    && !name.starts_with("vmnet")
            })
            .map(str::to_owned)
            .collect()
    };

    for interface in interfaces {
        let output = Command::new("netstat")
            .args(["-ibn", "-I", &interface])
            .output()
            .await
            .ok()?;
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // netstat -ibn columns: Name Mtu Network Address Ipkts Ierrs
            // Ibytes Opkts Oerrs Obytes Coll. Use the first interface row.
            if fields.len() >= 10 && fields[0] == interface {
                let received = fields[6].parse::<u64>().ok()?;
                let sent = fields[9].parse::<u64>().ok()?;
                return Some((interface, received, sent));
            }
        }
    }
    None
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "macos"
)))]
async fn read_interface_counters() -> Option<(String, u64, u64)> {
    None
}

async fn probe_latency() -> Option<u128> {
    let started = Instant::now();
    let address: std::net::SocketAddr = "1.1.1.1:443".parse().ok()?;
    match tokio::time::timeout(
        Duration::from_millis(1200),
        tokio::net::TcpStream::connect(address),
    )
    .await
    {
        Ok(Ok(_stream)) => Some(started.elapsed().as_millis()),
        _ => None,
    }
}

pub fn format_rate(bytes_per_sec: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    // Promote values that would round to 1024 KB/s instead of displaying
    // the awkward boundary value "1024 KB/s".
    if bytes_per_sec >= MB || bytes_per_sec >= MB - KB / 2 {
        format!("{:.1} MB/s", bytes_per_sec as f64 / MB as f64)
    } else if bytes_per_sec >= KB {
        format!("{:.0} KB/s", bytes_per_sec as f64 / KB as f64)
    } else {
        format!("{bytes_per_sec} B/s")
    }
}

#[cfg(test)]
mod tests {
    use super::{format_rate, parse_isp_name};

    #[test]
    fn parses_isp_name_from_ip_lookup_response() {
        let body = br#"{"success":true,"connection":{"isp":"Example Fiber Ltd."}}"#;
        assert_eq!(
            parse_isp_name(body).as_deref(),
            Some("Example Fiber Ltd.")
        );
    }

    #[test]
    fn rejects_missing_or_failed_isp_lookup_responses() {
        assert_eq!(
            parse_isp_name(br#"{"success":false,"message":"rate limited"}"#),
            None
        );
        assert_eq!(parse_isp_name(br#"{"success":true}"#), None);
    }

    #[test]
    fn formats_network_rates_with_readable_units() {
        assert_eq!(format_rate(512), "512 B/s");
        assert_eq!(format_rate(1023), "1023 B/s");
        assert_eq!(format_rate(1024), "1 KB/s");
        assert_eq!(format_rate(2048), "2 KB/s");
        assert_eq!(format_rate(1_048_063), "1023 KB/s");
        assert_eq!(format_rate(1_048_064), "1.0 MB/s");
        assert_eq!(format_rate(1_572_864), "1.5 MB/s");
    }
}

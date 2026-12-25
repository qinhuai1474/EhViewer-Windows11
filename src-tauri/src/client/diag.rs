//! Network connectivity diagnostics - a root-cause tool for "无法连接" / the
//! classic `error sending request for url (https://e-hentai.org/popular)`.
//! Triggered from 设置 -> 网络诊断. It reports, step by step:
//!   - the currently configured proxy (a stale dead proxy is a common culprit),
//!   - system DNS vs DoH vs the bundled IP table (catches DNS poisoning),
//!   - TCP 443 reachability per candidate IP (catches routing/firewall blocks),
//!   - HTTP status and homepage content validation for each transport.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use serde::Serialize;

use super::{client::USER_AGENT, dns};

/// Hosts probed for DNS resolution.
const DNS_HOSTS: &[&str] = &["e-hentai.org", "exhentai.org", "ehgt.org"];
/// DoH endpoints probed explicitly (AliDNS primary + hostname fallback).
const DOH_ENDPOINTS: &[(&str, &str)] = &[
    ("DoH 阿里 223.5.5.5", "https://223.5.5.5/dns-query"),
    (
        "DoH 阿里 dns.alidns.com",
        "https://dns.alidns.com/dns-query",
    ),
];

#[derive(Debug, Clone, Serialize)]
pub struct DiagStep {
    pub label: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetDiag {
    /// True when the selected probe returned a recognizable gallery list.
    pub ok: bool,
    pub proxy: String,
    pub steps: Vec<DiagStep>,
}

fn fmt_ips(ips: &[IpAddr]) -> String {
    if ips.is_empty() {
        "（无）".to_string()
    } else {
        let joined = ips
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        format!("{joined}（{n} 个）", n = ips.len())
    }
}

pub async fn run() -> NetDiag {
    let proxy = super::client::proxy_url();
    let mut diag = NetDiag {
        ok: false,
        proxy: if proxy.is_some() {
            "已配置".into()
        } else {
            String::new()
        },
        steps: Vec::new(),
    };

    if super::cooldown::active().is_some() {
        diag.steps.push(probe_failure(
            "站点访问暂停",
            "等待倒计时结束，本次未发送探测请求",
        ));
        return diag;
    }

    match &proxy {
        Some(_) => diag.steps.push(DiagStep {
            label: "当前代理配置".into(),
            status: "已设置".into(),
            detail: "已隐藏代理地址和凭据".into(),
        }),
        None => diag.steps.push(DiagStep {
            label: "当前代理配置".into(),
            status: "未设置".into(),
            detail: "直连模式（未走代理）。".into(),
        }),
    }

    // 1. DNS: system vs DoH vs builtin
    for host in DNS_HOSTS {
        let recs = dns::system_hosts(host).await;
        let poisoned = recs.iter().any(|ip| dns::is_poisoned(ip));
        let status = if recs.is_empty() {
            "无解析结果"
        } else if poisoned {
            "疑似被 DNS 污染"
        } else {
            "有解析"
        };
        diag.steps.push(DiagStep {
            label: format!("系统 DNS：{host}"),
            status: status.into(),
            detail: if recs.is_empty() {
                "系统解析无记录；若系统 DNS 返回假 IP（被污染）会导致连接失败，需依赖 DoH。".into()
            } else {
                format!(
                    "{}。{}可对照下方 DoH 结果。",
                    fmt_ips(&recs),
                    if poisoned {
                        "命中疑似污染 IP。"
                    } else {
                        ""
                    }
                )
            },
        });
    }

    for &(label, ep) in DOH_ENDPOINTS {
        match dns::lookup_doh(ep, "e-hentai.org").await {
            Ok(v) if !v.is_empty() => diag.steps.push(DiagStep {
                label: label.into(),
                status: "可用".into(),
                detail: format!("解析到 e-hentai.org：{}", fmt_ips(&v)),
            }),
            Ok(_) => diag.steps.push(DiagStep {
                label: label.into(),
                status: "无结果".into(),
                detail: "DoH 可达但未返回记录。".into(),
            }),
            Err(e) => diag.steps.push(DiagStep {
                label: label.into(),
                status: "失败".into(),
                detail: format!("{e}"),
            }),
        }
    }

    let built = dns::builtin_hosts("e-hentai.org");
    diag.steps.push(DiagStep {
        label: "候选 IP（含内置与动态缓存）".into(),
        status: if built.is_empty() { "空" } else { "已载入" }.into(),
        detail: if built.is_empty() {
            "该主机不在内置表内。".into()
        } else {
            fmt_ips(&built)
        },
    });

    // 2. TCP 443 reachability to the union of all candidates for e-hentai.org
    let candidates = union_candidates("e-hentai.org").await;
    if candidates.is_empty() {
        diag.steps.push(DiagStep {
            label: "TCP 443 连通性".into(),
            status: "无候选".into(),
            detail: "各解析来源都没得出任何 IP。".into(),
        });
    } else {
        diag.steps.push(DiagStep {
            label: format!("TCP 443 连通性（{} 个候选 IP，5s 超时）", candidates.len()),
            status: "探测中".into(),
            detail: "逐个尝试建立到 443 端口的 TCP 连接。".into(),
        });
        for ip in &candidates {
            let (status, note) = tcp_probe(*ip).await;
            diag.steps.push(DiagStep {
                label: format!("TCP {ip}:443"),
                status: status,
                detail: note,
            });
        }
    }

    // 3. End-to-end HTTPS probe, with and without the proxy
    let direct = https_probe("https://e-hentai.org/", None).await;
    diag.steps.push(direct);
    if super::cooldown::active().is_some() {
        return diag;
    }
    let via = if let Some(p) = &proxy {
        let step = https_probe("https://e-hentai.org/", Some(p)).await;
        let ok = step.status == "页面正常";
        diag.steps.push(step);
        Some(ok)
    } else {
        None
    };
    if super::cooldown::active().is_some() {
        return diag;
    }
    let pinned = pinned_https_probe("e-hentai.org", "https://e-hentai.org/").await;
    diag.ok = via.unwrap_or(pinned.status == "页面正常");
    diag.steps.push(pinned);
    diag
}

/// Union of system + DoH (both endpoints) + builtin IPs for `host`, deduped.
async fn union_candidates(host: &str) -> Vec<IpAddr> {
    let mut out = Vec::new();
    out.extend(dns::system_hosts(host).await);
    for &(_, ep) in DOH_ENDPOINTS {
        if let Ok(v) = dns::lookup_doh(ep, host).await {
            out.extend(v);
        }
    }
    out.extend(dns::builtin_hosts(host));
    let mut seen = std::collections::HashSet::new();
    out.retain(|ip| !ip.is_unspecified() && seen.insert(*ip));
    out
}

async fn tcp_probe(ip: IpAddr) -> (String, String) {
    let addr = SocketAddr::new(ip, 443);
    match tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(_)) => ("可连".into(), "TCP 握手成功（该 IP 路由可达）。".into()),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => (
            "端口拒绝".into(),
            "对端主动拒绝（443 未开放或为假 IP）。".into(),
        ),
        Ok(Err(e)) => (
            "失败".into(),
            if e.raw_os_error() == Some(10051) {
                "网络不可达".into()
            } else {
                format!("TCP 连接失败（{:?}）", e.kind())
            },
        ),
        Err(_) => (
            "超时 / 被丢包".into(),
            "5s 未响应：路由不可达或防火墙丢弃了该 IP。".into(),
        ),
    }
}

fn probe_failure(label: &str, detail: &str) -> DiagStep {
    DiagStep {
        label: label.into(),
        status: "失败".into(),
        detail: detail.into(),
    }
}

fn assess(label: &str, code: u16, body: &str) -> DiagStep {
    use super::err::EhError;
    let prefix = format!("已连接 · HTTP {code}");
    if let Some(err) = EhError::status(code).or_else(|| EhError::classify(body)) {
        return probe_failure(label, &format!("{prefix} · {err}"));
    }
    if !super::parser::gallery_list::parse(body)
        .is_ok_and(|list| list.items.iter().any(|g| g.gid > 0 && !g.token.is_empty()))
    {
        return probe_failure(label, &format!("{prefix} · 未识别到画廊列表"));
    }
    DiagStep {
        label: label.into(),
        status: "页面正常".into(),
        detail: prefix,
    }
}

async fn inspect_home(builder: reqwest::ClientBuilder, url: &str, label: &str) -> DiagStep {
    let Ok(client) = builder.build() else {
        return probe_failure(label, "客户端初始化失败");
    };
    if super::cooldown::permit().await.is_err() {
        return probe_failure(label, "访问暂停中，已跳过");
    }
    let Ok(resp) = client.get(url).send().await else {
        return probe_failure(label, "HTTPS 请求失败，未收到响应");
    };
    let code = resp.status().as_u16();

    match resp.text().await {
        Ok(body) => {
            if let Some(error) = super::cooldown::ban(&body) {
                super::cooldown::observe(&error);
                return probe_failure(label, &format!("已连接 · HTTP {code} · {error}"));
            }
            assess(label, code, &body)
        }
        Err(_) => probe_failure(label, &format!("已连接 · HTTP {code} · 正文读取失败")),
    }
}

async fn https_probe(url: &str, proxy: Option<&str>) -> DiagStep {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .no_proxy();
    if let Some(p) = proxy {
        let Ok(px) = reqwest::Proxy::all(p) else {
            return probe_failure("HTTPS 代理", "代理配置无效");
        };
        builder = builder.proxy(px);
    }
    inspect_home(
        builder,
        url,
        if proxy.is_some() {
            "HTTPS 代理"
        } else {
            "HTTPS 直连"
        },
    )
    .await
}

async fn pinned_https_probe(host: &str, url: &str) -> DiagStep {
    let label = "HTTPS 固定 IPv4";
    let candidates = dns::resolve(host).await;
    let mut reachable: Vec<IpAddr> = Vec::new();
    for ip in candidates {
        if !ip.is_ipv4() {
            continue;
        }
        if tcp_ok(ip).await {
            reachable.push(ip);
            if reachable.len() >= 3 {
                break;
            }
        }
    }
    if reachable.is_empty() {
        return probe_failure(label, "无 TCP 可达的 IPv4 候选");
    }
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .no_proxy();
    let addresses: Vec<_> = reachable
        .into_iter()
        .map(|ip| SocketAddr::new(ip, 443))
        .collect();
    builder = builder.resolve_to_addrs(host, &addresses);
    inspect_home(builder, url, label).await
}

/// Quick TCP reachability check (2s) used to pick a working IPv4 for the
/// pinned HTTPS probe.
async fn tcp_ok(ip: IpAddr) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_secs(2),
            tokio::net::TcpStream::connect(SocketAddr::new(ip, 443)),
        )
        .await,
        Ok(Ok(_))
    )
}

#[cfg(test)]
mod response_tests {
    use super::*;
    #[test]
    fn http_alone_is_not_success() {
        let listing = r#"<table><tr><td class="glname"><a href="/g/123456/abcdef1234/">sample</a></td></tr></table>"#;
        assert_eq!(assess("test", 200, listing).status, "页面正常");
        for (code, body) in [
            (403, ""),
            (429, ""),
            (509, ""),
            (200, "<html>login</html>"),
            (200, "Just a moment..."),
            (200, "Your IP address has been temporarily banned"),
        ] {
            let step = assess("test", code, body);
            assert_eq!(step.status, "失败");
            assert!(step.detail.contains(&format!("HTTP {code}")));
            assert!(!step.detail.contains("login"));
        }
    }
}

//! Which addresses may be asked for something. An app says where its sign-in
//! is, and an app on the internet has no business naming a computer of the
//! user's own network there.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

/// The address the user gave for an app, if it can be one.
pub fn check_address(typed: &str) -> Result<Url, String> {
    let typed = typed.trim();
    let whole = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    let mut url = Url::parse(&whole)
        .map_err(|_| "That isn't a web address. It looks like https://example.com/mcp.")?;
    if !matches!(url.scheme(), "https" | "http") || url.host().is_none() {
        return Err("The app's address has to start with https://.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the name and password out of the address.".into());
    }
    if url.scheme() == "http" && !is_near(&url) {
        return Err(
            "The app's address has to start with https://, or others could read along.".into(),
        );
    }
    url.set_fragment(None);
    Ok(url)
}

/// Whether the app at `app` may have us go to `url`.
pub fn may_open(url: &Url, app: &Url) -> bool {
    match url.scheme() {
        "https" => is_near(app) || !is_near(url),
        "http" => is_near(app) && is_near(url),
        _ => false,
    }
}

/// Whether it's on this computer or the user's own network, by its name.
fn is_near(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => near_v4(ip),
        Some(Host::Ipv6(ip)) => near_v6(ip),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            const ENDS: [&str; 7] = [
                "localhost",
                "local",
                "lan",
                "internal",
                "home.arpa",
                "ts.net",
                "test",
            ];
            !name.contains('.') || ENDS.iter().any(|end| name.ends_with(&format!(".{end}")))
        }
        None => false,
    }
}

fn near_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        // Tailscale's, among others.
        || (a == 100 && (64..128).contains(&b))
}

fn near_v6(ip: Ipv6Addr) -> bool {
    if let IpAddr::V4(ip) = IpAddr::V6(ip).to_canonical() {
        return near_v4(ip);
    }
    ip.is_loopback() || ip.is_unspecified() || ip.is_unique_local() || ip.is_unicast_link_local()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_checked() {
        let ok = |typed: &str| check_address(typed).map(String::from);
        assert_eq!(
            ok(" shop.example.com/api/mcp ").unwrap(),
            "https://shop.example.com/api/mcp"
        );
        assert_eq!(
            ok("http://localhost:3000/mcp#x").unwrap(),
            "http://localhost:3000/mcp"
        );
        for bad in [
            "",
            "http://example.com/mcp",
            "ftp://example.com",
            "https://me:secret@example.com/mcp",
            "file:///etc/passwd",
        ] {
            assert!(ok(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_app_on_the_internet_names_no_one_near() {
        let url = |u: &str| Url::parse(u).unwrap();
        let far = url("https://app.example.com/mcp");
        let near = url("http://localhost:3000/mcp");
        for ok in [
            "https://login.example.com/authorize",
            "https://93.184.216.34/",
        ] {
            assert!(may_open(&url(ok), &far), "{ok}");
        }
        for bad in [
            "http://login.example.com/",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://10.0.0.5/",
            "https://169.254.169.254/latest",
            "https://100.100.100.100/",
            "https://[::1]/",
            "https://[::ffff:127.0.0.1]/",
            "https://[fd7a:115c:a1e0::1]/",
            "https://router/",
            "https://nas.local/",
            "https://box.tail1.ts.net/",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(!may_open(&url(bad), &far), "{bad}");
        }
        assert!(may_open(&url("http://127.0.0.1:3001/token"), &near));
        assert!(may_open(&url("https://login.example.com/"), &near));
        assert!(!may_open(&url("http://login.example.com/"), &near));
    }
}
